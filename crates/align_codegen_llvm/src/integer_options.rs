//! Preserve the scalar identity of already computed integer payloads (Plan292).
//! Other consumers keep the normal, fully completed tagged value.
use super::*;

impl<'c, 'a> FnGen<'c, 'a> {
    pub(super) fn integer_arithmetic_operand(
        &self,
        op: &Operand,
        ty: Ty,
    ) -> Result<IntValue<'c>, CodegenError> {
        if self.checked_operand_ty(op)? != ty {
            return Err(self.err("integer arithmetic operand type mismatch"));
        }
        match self.operand(op)? {
            BasicValueEnum::IntValue(value) if value.get_type() == int_type(self.ctx, ty) => {
                Ok(value)
            }
            _ => Err(self.err("integer arithmetic operand has the wrong representation")),
        }
    }

    pub(super) fn string_predicate_operand(
        &self,
        op: &Operand,
    ) -> Result<StructValue<'c>, CodegenError> {
        // checked_borrowed_place_ty validates the retype but returns the underlying
        // storage type. An owned string projected from a borrowed record still
        // supplies a str here. Its bytes() projection must not qualify.
        let storage = self.checked_operand_ty(op)?;
        let is_str = match op {
            Operand::BorrowedPlace(place) => {
                place.ty == Ty::Str && matches!(storage, Ty::Str | Ty::String)
            }
            Operand::Const(_) => false,
            _ => storage == Ty::Str,
        };
        if !is_str {
            return Err(self.err("string predicate requires str operands"));
        }
        match self.operand_by_value(op)? {
            BasicValueEnum::StructValue(view) if view.get_type() == slice_struct_type(self.ctx) => {
                Ok(view)
            }
            _ => Err(self.err("string predicate operand has the wrong representation")),
        }
    }

    // A nullable or oversized needle could normalize to an empty slice. Prove
    // both the storage and the width of a nonempty str_global before using ULT.
    fn nonempty_literal(&self, ptr: PointerValue<'c>, len: IntValue<'c>) -> bool {
        let Some(n) = len.get_sign_extended_constant().filter(|&n| n > 0) else {
            return false;
        };
        match self.target_data.get_pointer_byte_size(None) {
            8 => {}
            4 if i32::try_from(n).is_ok() => {}
            _ => return false,
        }
        let Ok(name) = ptr.get_name().to_str() else {
            return false;
        };
        if name.is_empty() || !ptr.is_const() {
            return false;
        }
        self.module.get_global(name).is_some_and(|g| {
            g.as_pointer_value() == ptr
                && g.get_linkage() == Linkage::Private
                && g.is_constant()
                && matches!(g.get_initializer(), Some(BasicValueEnum::ArrayValue(bytes))
                    if bytes.get_type().get_element_type() == self.ctx.i8_type().into()
                    && i64::from(bytes.get_type().len()) == n)
        })
    }

    pub(super) fn search_option(
        &mut self,
        id: ValueId,
        ty: Ty,
        key: RuntimeKey,
        parts: [BasicValueEnum<'c>; 4],
    ) -> Result<BasicValueEnum<'c>, CodegenError> {
        let payload = Scalar::Int(IntTy {
            bits: 64,
            signed: true,
        });
        if ty != Ty::Option(payload) {
            return Err(self.err("string search requires an Option<i64> result"));
        }
        let [
            _,
            BasicValueEnum::IntValue(hlen),
            BasicValueEnum::PointerValue(needle),
            BasicValueEnum::IntValue(nlen),
        ] = parts
        else {
            return Err(self.err("string search has invalid view operands"));
        };
        let i64t = self.ctx.i64_type();
        if let Some(search) = self.searches.get(&id) {
            let (text, start, list) = (search.text.clone(), search.start.clone(), self.search_lists[search.list]);
            let found = self.search_ahead(&text, &start, list)?;
            return self.place_option(id, key, found, (hlen, needle, nlen));
        }
        let call = self
            .builder
            .build_call(self.runtime(key), &parts.map(Into::into), "strfind")
            .map_err(|e| self.err(e))?;
        let Some(BasicValueEnum::IntValue(idx)) = call.try_as_basic_value().basic() else {
            return Err(self.err("string search must return a byte index"));
        };
        // All exits from these runtime functions return a defined integer.
        call.add_attribute(
            inkwell::attributes::AttributeLoc::Return,
            self.ctx.create_enum_attribute(enum_kind_id("noundef"), 0),
        );
        // rfind with an empty needle returns the original length, even for
        // a malformed negative length at the raw runtime boundary.
        if key != RuntimeKey::StrRfind
            || nlen.get_sign_extended_constant().is_some_and(|n| n > 0)
            || hlen.get_sign_extended_constant().is_some_and(|n| n >= 0)
        {
            let range = self.ctx.metadata_node(&[
                i64t.const_all_ones().into(),
                i64t.const_int(1u64 << 63, false).into(),
            ]);
            idx.as_instruction_value()
                .ok_or_else(|| self.err("missing string search call"))?
                .set_metadata(range, self.ctx.get_kind_id("range"))
                .map_err(|_| self.err("set search result range"))?;
        }
        self.place_option(id, key, idx, (hlen, needle, nlen))
    }

    /// The option of a place which a search gave, or -1.
    fn place_option(
        &mut self,
        id: ValueId,
        key: RuntimeKey,
        idx: IntValue<'c>,
        (hlen, needle, nlen): (IntValue<'c>, PointerValue<'c>, IntValue<'c>),
    ) -> Result<BasicValueEnum<'c>, CodegenError> {
        // A hit starts strictly inside this same haystack when it consumes
        // at least one byte. The -1 sentinel is unsigned MAX and never passes.
        // Empty needles can match the end. Keep the sign test in that case.
        // A length kept live across the call can require another saved register.
        // Keep the cheaper sentinel test if no index check could consume the fact.
        let has_checks = *self.has_index_checks.get_or_insert_with(|| {
            self.f.blocks.iter().any(|block| {
                block.stmts.iter().any(|stmt| {
                    matches!(
                        stmt,
                        Stmt::Let(
                            _,
                            Rvalue::Call(
                                DirectCall::Runtime(RuntimeKey::BoundsFail | RuntimeKey::RangeFail),
                                _
                            )
                        )
                    )
                })
            })
        });
        let (predicate, limit) = if has_checks
            && (key == RuntimeKey::StrFindAny || self.nonempty_literal(needle, nlen))
        {
            (IntPredicate::ULT, hlen)
        } else {
            (IntPredicate::SGE, idx.get_type().const_zero())
        };
        let found = self
            .builder
            .build_int_compare(predicate, idx, limit, "found")
            .map_err(|e| self.err(e))?;
        let option =
            self.conditional_option_with(found, Scalar::Int(IntTy { bits: 64, signed: true }), "str.find.result", |_| Ok(idx.into()))?;
        self.integer_options.insert(id, (option, idx));
        Ok(option)
    }
}
