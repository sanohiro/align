use super::*;

fn index_drop_plan(
    cache: &mut HashMap<Ty, DropPlan>,
    root_ty: Ty,
    root: &DropPlan,
    structs: &[StructDef],
    tuples: &[hir::TupleDef],
    enums: &[EnumDef],
    tagged: &[hir::TaggedType],
) {
    let mut work = vec![(root_ty, root)];
    while let Some((ty, plan)) = work.pop() {
        if cache.insert(ty, plan.clone()).is_some() {
            continue;
        }
        match (ty, plan) {
            (Ty::Tagged(id), _) => {
                let Some(expanded) = tagged.get(id as usize).map(|entry| match *entry {
                    hir::TaggedType::Option(payload) => Ty::Option(payload),
                    hir::TaggedType::Result(ok, err) => Ty::Result(ok, err),
                }) else {
                    continue;
                };
                work.push((expanded, plan));
            }
            (Ty::Struct(id), DropPlan::Struct { fields, .. }) => {
                let Some(definition) = structs.get(id as usize) else {
                    continue;
                };
                for (index, child) in fields.iter().rev() {
                    if let Some(field) = definition.fields.get(*index as usize) {
                        work.push((field.ty, child.as_ref()));
                    }
                }
            }
            (Ty::Tuple(id), DropPlan::Tuple { elements, .. }) => {
                if let Some(definition) = tuples.get(id as usize) {
                    for (&element, child) in definition.elems.iter().zip(elements).rev() {
                        work.push((scalar_to_ty(element), child.as_ref()));
                    }
                }
            }
            (Ty::StructArray(id, _), DropPlan::FixedArray { element, .. }) => {
                work.push((Ty::Struct(id), element.as_ref()));
            }
            (Ty::Array(scalar, _), DropPlan::FixedArray { element, .. }) => {
                work.push((scalar_to_ty(scalar), element.as_ref()));
            }
            (Ty::Option(payload), DropPlan::Option(child)) => {
                work.push((scalar_to_ty(payload), child.as_ref()));
            }
            (Ty::Result(ok, err), DropPlan::Result { ok: ok_plan, err: err_plan }) => {
                work.push((scalar_to_ty(err), err_plan.as_ref()));
                work.push((scalar_to_ty(ok), ok_plan.as_ref()));
            }
            (Ty::Enum(id), DropPlan::Enum { variants, .. }) => {
                let Some(definition) = enums.get(id as usize) else {
                    continue;
                };
                for (variant, plans) in definition.variants.iter().zip(variants).rev() {
                    for (payload, child) in variant.payload.iter().zip(plans).rev() {
                        work.push((scalar_to_ty(*payload), child.as_ref()));
                    }
                }
            }
            _ => {}
        }
    }
}

fn cached_plan_needs_drop(
    cache: &mut HashMap<Ty, DropPlan>,
    ty: Ty,
    structs: &[StructDef],
    tuples: &[hir::TupleDef],
    enums: &[EnumDef],
    tagged: &[hir::TaggedType],
) -> bool {
    if !cache.contains_key(&ty) {
        let plan = drop_plan(ty, structs, tuples, enums, tagged);
        index_drop_plan(cache, ty, &plan, structs, tuples, enums, tagged);
    }
    cache.get(&ty).is_none_or(DropPlan::needs_drop)
}

impl<'c, 'a> FnGen<'c, 'a> {
    /// Emit recursive cleanup with compiler-owned frames instead of the process stack.
    ///
    /// The worklist preserves declaration/payload order. Branch frames also retain the exact
    /// continuation block so a nested Option/Result/enum finishes before its following sibling.
    pub(super) fn emit_drop_at_iterative(
        &self,
        base: inkwell::values::PointerValue<'c>,
        ty: Ty,
    ) -> Result<(), CodegenError> {
        self.emit_drop_at_iterative_in(self.func, base, ty)
    }

    /// The target-selectable form used to define a private struct destructor while an ordinary
    /// function body is being emitted. Cleanup itself remains one iterative CFG inside `function`;
    /// it never calls another generated struct helper, so runtime stack depth does not follow the
    /// nominal type depth.
    pub(super) fn emit_drop_at_iterative_in(
        &self,
        function: FunctionValue<'c>,
        base: inkwell::values::PointerValue<'c>,
        ty: Ty,
    ) -> Result<(), CodegenError> {
        enum Work<'c> {
            Drop {
                base: inkwell::values::PointerValue<'c>,
                ty: Ty,
            },
            Struct {
                base: inkwell::values::PointerValue<'c>,
                id: u32,
                next: usize,
            },
            Tuple {
                base: inkwell::values::PointerValue<'c>,
                id: u32,
                next: usize,
            },
            FixedArray {
                base: inkwell::values::PointerValue<'c>,
                element: Ty,
                len: u32,
                next: u32,
            },
            UnionFields {
                base: inkwell::values::PointerValue<'c>,
                aggregate: StructType<'c>,
                fields: Vec<(PhysicalPayload<'c>, Ty)>,
                next: usize,
            },
            BranchUnion {
                block: BasicBlock<'c>,
                base: inkwell::values::PointerValue<'c>,
                aggregate: StructType<'c>,
                fields: Vec<(PhysicalPayload<'c>, Ty)>,
                cont: BasicBlock<'c>,
            },
            EndBranch(BasicBlock<'c>),
            Position(BasicBlock<'c>),
            FinishDeepArray {
                head: BasicBlock<'c>,
                done: BasicBlock<'c>,
                ptr: inkwell::values::PointerValue<'c>,
                phi: inkwell::values::PhiValue<'c>,
                index: inkwell::values::IntValue<'c>,
            },
        }

        let mut drop_plans = HashMap::default();
        let _ = cached_plan_needs_drop(
            &mut drop_plans,
            ty,
            self.structs,
            self.tuples,
            self.enums,
            self.tagged_defs,
        );
        let mut work = vec![Work::Drop { base, ty }];
        while let Some(item) = work.pop() {
            match item {
                Work::Drop { base, ty } => match ty {
                    Ty::Tuple(id) => work.push(Work::Tuple { base, id, next: 0 }),
                    Ty::Option(payload) => {
                        let option_ty = option_struct_type(
                            self.ctx,
                            payload,
                            self.struct_types,
                            self.enum_types,
                            self.tagged_types,
                        );
                        let tag_ptr = self
                            .builder
                            .build_struct_gep(option_ty, base, 0, "dropopttagp")
                            .map_err(|error| self.err(error))?;
                        let tag = self
                            .builder
                            .build_load(self.ctx.i8_type(), tag_ptr, "dropopttag")
                            .map_err(|error| self.err(error))?
                            .into_int_value();
                        let some = self.ctx.append_basic_block(function, "drop.opt.some");
                        let cont = self.ctx.append_basic_block(function, "drop.opt.cont");
                        let is_some = self
                            .builder
                            .build_int_compare(
                                IntPredicate::EQ,
                                tag,
                                self.ctx.i8_type().const_int(1, false),
                                "dropoptissome",
                            )
                            .map_err(|error| self.err(error))?;
                        self.builder
                            .build_conditional_branch(is_some, some, cont)
                            .map_err(|error| self.err(error))?;
                        work.push(Work::Position(cont));
                        let shape = self.option_union_shape(payload)?;
                        work.push(Work::BranchUnion {
                            block: some,
                            base,
                            aggregate: option_ty,
                            fields: vec![(shape.payload(1, 0)?, scalar_to_ty(payload))],
                            cont,
                        });
                    }
                    Ty::Result(ok, err) => {
                        let result_ty = result_struct_type(
                            self.ctx,
                            ok,
                            err,
                            self.struct_types,
                            self.enum_types,
                            self.tagged_types,
                        );
                        let tag_ptr = self
                            .builder
                            .build_struct_gep(result_ty, base, 0, "droprestagp")
                            .map_err(|error| self.err(error))?;
                        let tag = self
                            .builder
                            .build_load(self.ctx.i8_type(), tag_ptr, "droprestag")
                            .map_err(|error| self.err(error))?
                            .into_int_value();
                        let cont = self.ctx.append_basic_block(function, "drop.result.cont");
                        let shape = self.result_union_shape(ok, err)?;
                        let candidates = [
                            (0u64, shape.payload(0, 0)?, scalar_to_ty(ok), "drop.result.ok"),
                            (1u64, shape.payload(1, 0)?, scalar_to_ty(err), "drop.result.err"),
                        ];
                        let branches = candidates
                            .into_iter()
                            .filter(|(_, _, ty, _)| {
                                cached_plan_needs_drop(
                                    &mut drop_plans,
                                    *ty,
                                    self.structs,
                                    self.tuples,
                                    self.enums,
                                    self.tagged_defs,
                                )
                            })
                            .map(|(tag, field, ty, name)| {
                                (tag, field, ty, self.ctx.append_basic_block(function, name))
                            })
                            .collect::<Vec<_>>();
                        let cases = branches
                            .iter()
                            .map(|(tag, _, _, block)| {
                                (self.ctx.i8_type().const_int(*tag, false), *block)
                            })
                            .collect::<Vec<_>>();
                        self.builder
                            .build_switch(tag, cont, &cases)
                            .map_err(|error| self.err(error))?;
                        work.push(Work::Position(cont));
                        for (_, field, ty, block) in branches.into_iter().rev() {
                            work.push(Work::BranchUnion {
                                block,
                                base,
                                aggregate: result_ty,
                                fields: vec![(field, ty)],
                                cont,
                            });
                        }
                    }
                    Ty::Tagged(id) => {
                        let tagged = self.tagged_defs.get(id as usize).ok_or_else(|| {
                            self.err(format!("nested tagged type id {id} is missing"))
                        })?;
                        let ty = match *tagged {
                            hir::TaggedType::Option(payload) => Ty::Option(payload),
                            hir::TaggedType::Result(ok, err) => Ty::Result(ok, err),
                        };
                        work.push(Work::Drop { base, ty });
                    }
                    Ty::Struct(id) => work.push(Work::Struct { base, id, next: 0 }),
                    Ty::Enum(id) => {
                        let enum_ty = *self
                            .enum_types
                            .get(id as usize)
                            .ok_or_else(|| self.err(format!("enum type id {id} is missing")))?;
                        let definition = self.enums.get(id as usize).ok_or_else(|| {
                            self.err(format!("enum definition id {id} is missing"))
                        })?;
                        let shape = self.enum_union_shape(id)?;
                        if definition.variants.len() != shape.variants.len()
                            || definition
                                .variants
                                .iter()
                                .zip(&shape.variants)
                                .any(|(variant, physical)| variant.payload.len() != physical.len())
                        {
                            return Err(self.err("enum Drop payload map arity mismatch"));
                        }
                        let owned = definition
                            .variants
                            .iter()
                            .zip(&shape.variants)
                            .enumerate()
                            .filter_map(|(variant_index, (variant, physical))| {
                                let fields = variant
                                    .payload
                                    .iter()
                                    .zip(physical)
                                    .filter_map(|(scalar, physical)| {
                                        let ty = scalar_to_ty(*scalar);
                                        cached_plan_needs_drop(
                                            &mut drop_plans,
                                            ty,
                                            self.structs,
                                            self.tuples,
                                            self.enums,
                                            self.tagged_defs,
                                        )
                                            .then_some((*physical, ty))
                                    })
                                    .collect::<Vec<_>>();
                                (!fields.is_empty()).then_some((variant_index as u64, fields))
                            })
                            .collect::<Vec<_>>();
                        if owned.is_empty() {
                            continue;
                        }
                        let tag_ptr = self
                            .builder
                            .build_struct_gep(enum_ty, base, 0, "droptag")
                            .map_err(|error| self.err(error))?;
                        let tag = self
                            .builder
                            .build_load(self.ctx.i32_type(), tag_ptr, "droptagv")
                            .map_err(|error| self.err(error))?
                            .into_int_value();
                        let cont = self.ctx.append_basic_block(function, "drop.enum.cont");
                        // Variants which own the same types at the same places share one block.
                        let mut branches: Vec<(Vec<(PhysicalPayload<'c>, Ty)>, BasicBlock<'c>)> = Vec::new();
                        let mut cases = Vec::with_capacity(owned.len());
                        for (tag, fields) in owned {
                            let block = match branches.iter().find(|(shared, _)| *shared == fields) {
                                Some((_, block)) => *block,
                                None => {
                                    let block = self.ctx.append_basic_block(function, "drop.enum.v");
                                    branches.push((fields, block));
                                    block
                                }
                            };
                            cases.push((self.ctx.i32_type().const_int(tag, false), block));
                        }
                        self.builder
                            .build_switch(tag, cont, &cases)
                            .map_err(|error| self.err(error))?;
                        work.push(Work::Position(cont));
                        for (fields, block) in branches.into_iter().rev() {
                            work.push(Work::BranchUnion {
                                block,
                                base,
                                aggregate: enum_ty,
                                fields,
                                cont,
                            });
                        }
                    }
                    Ty::DynStructArray(id, _)
                        if struct_is_move(id, self.structs, self.tuples, self.enums, self.tagged_defs) =>
                    {
                        let aggregate = self
                            .builder
                            .build_load(slice_struct_type(self.ctx), base, "dropdeeparrv")
                            .map_err(|error| self.err(error))?
                            .into_struct_value();
                        let ptr = self
                            .builder
                            .build_extract_value(aggregate, 0, "dropdeeparrptr")
                            .map_err(|error| self.err(error))?
                            .into_pointer_value();
                        let len = self
                            .builder
                            .build_extract_value(aggregate, 1, "dropdeeparrlen")
                            .map_err(|error| self.err(error))?
                            .into_int_value();
                        let element_ty = *self
                            .struct_types
                            .get(id as usize)
                            .ok_or_else(|| self.err(format!("struct type id {id} is missing")))?;
                        let i64_type = self.ctx.i64_type();
                        let head = self.ctx.append_basic_block(function, "dropdeep.head");
                        let body = self.ctx.append_basic_block(function, "dropdeep.body");
                        let done = self.ctx.append_basic_block(function, "dropdeep.done");
                        let predecessor = self
                            .builder
                            .get_insert_block()
                            .ok_or_else(|| self.err("no insert block"))?;
                        self.builder
                            .build_unconditional_branch(head)
                            .map_err(|error| self.err(error))?;
                        self.builder.position_at_end(head);
                        let phi = self
                            .builder
                            .build_phi(i64_type, "dropdeep.i")
                            .map_err(|error| self.err(error))?;
                        phi.add_incoming(&[(&i64_type.const_zero(), predecessor)]);
                        let index = phi.as_basic_value().into_int_value();
                        let condition = self
                            .builder
                            .build_int_compare(IntPredicate::ULT, index, len, "dropdeep.cmp")
                            .map_err(|error| self.err(error))?;
                        self.builder
                            .build_conditional_branch(condition, body, done)
                            .map_err(|error| self.err(error))?;
                        self.builder.position_at_end(body);
                        let element_ptr = unsafe {
                            self.builder
                                .build_in_bounds_gep(element_ty, ptr, &[index], "dropdeep.ep")
                                .map_err(|error| self.err(error))?
                        };
                        work.push(Work::FinishDeepArray {
                            head,
                            done,
                            ptr,
                            phi,
                            index,
                        });
                        work.push(Work::Drop {
                            base: element_ptr,
                            ty: Ty::Struct(id),
                        });
                    }
                    Ty::DynArray(Scalar::String) => {
                        let aggregate = self
                            .builder
                            .build_load(slice_struct_type(self.ctx), base, "dropstrarr")
                            .map_err(|error| self.err(error))?
                            .into_struct_value();
                        let ptr = self
                            .builder
                            .build_extract_value(aggregate, 0, "dropstrarrptr")
                            .map_err(|error| self.err(error))?;
                        let len = self
                            .builder
                            .build_extract_value(aggregate, 1, "dropstrarrlen")
                            .map_err(|error| self.err(error))?;
                        self.builder
                            .build_call(
                                self.runtime(RuntimeKey::FreeStringArray),
                                &[ptr.into(), len.into()],
                                "",
                            )
                            .map_err(|error| self.err(error))?;
                    }
                    Ty::DynResponseArray => {
                        let aggregate = self
                            .builder
                            .build_load(slice_struct_type(self.ctx), base, "droprsparr")
                            .map_err(|error| self.err(error))?
                            .into_struct_value();
                        let ptr = self
                            .builder
                            .build_extract_value(aggregate, 0, "droprsparrptr")
                            .map_err(|error| self.err(error))?;
                        let len = self
                            .builder
                            .build_extract_value(aggregate, 1, "droprsparrlen")
                            .map_err(|error| self.err(error))?;
                        self.builder
                            .build_call(
                                self.runtime(RuntimeKey::FreeResponseArray),
                                &[ptr.into(), len.into()],
                                "",
                            )
                            .map_err(|error| self.err(error))?;
                    }
                    Ty::StructArray(id, len)
                        if struct_is_move(id, self.structs, self.tuples, self.enums, self.tagged_defs) =>
                    {
                        work.push(Work::FixedArray {
                            base,
                            element: Ty::Struct(id),
                            len,
                            next: 0,
                        });
                    }
                    Ty::Array(element, len) => {
                        work.push(Work::FixedArray {
                            base,
                            element: scalar_to_ty(element),
                            len,
                            next: 0,
                        });
                    }
                    ty if let Some(free_key) = handle_free_key(ty) => {
                        let ptr = self
                            .builder
                            .build_load(
                                self.ctx.ptr_type(AddressSpace::default()),
                                base,
                                "drophandlev",
                            )
                            .map_err(|error| self.err(error))?;
                        self.builder
                            .build_call(self.runtime(free_key), &[ptr.into()], "")
                            .map_err(|error| self.err(error))?;
                    }
                    Ty::Resource(id) => {
                        let resource = self.program.resources.get(id as usize).ok_or_else(|| {
                            self.err(format!("resource type id {id} is missing"))
                        })?;
                        let drop_thunk = self.module.get_function(&resource.drop_thunk).ok_or_else(|| {
                            self.err(format!("resource drop thunk '{}' is missing", resource.drop_thunk))
                        })?;
                        let pointer = self
                            .builder
                            .build_load(
                                self.ctx.ptr_type(AddressSpace::default()),
                                base,
                                "dropresource",
                            )
                            .map_err(|error| self.err(error))?;
                        self.builder
                            .build_call(drop_thunk, &[pointer.into()], "")
                            .map_err(|error| self.err(error))?;
                    }
                    Ty::String
                    | Ty::DynArray(_)
                    | Ty::DynStructArray(..)
                    | Ty::DynSliceArray(_)
                    | Ty::DynVecArray(..)
                    | Ty::DynMaskArray(..)
                    | Ty::DynFixedArray(..)
                    | Ty::DynFixedStructArray(..) => {
                        let aggregate = self
                            .builder
                            .build_load(slice_struct_type(self.ctx), base, "dropslicev")
                            .map_err(|error| self.err(error))?
                            .into_struct_value();
                        let ptr = self
                            .builder
                            .build_extract_value(aggregate, 0, "dropsliceptr")
                            .map_err(|error| self.err(error))?;
                        self.builder
                            .build_call(self.runtime(RuntimeKey::Free), &[ptr.into()], "")
                            .map_err(|error| self.err(error))?;
                    }
                    _ => {}
                },
                Work::Struct { base, id, next } => {
                    let definition = self
                        .structs
                        .get(id as usize)
                        .ok_or_else(|| self.err(format!("struct definition id {id} is missing")))?;
                    let Some(field) = definition.fields.get(next) else {
                        continue;
                    };
                    work.push(Work::Struct {
                        base,
                        id,
                        next: next + 1,
                    });
                    let ty = field.ty;
                    if !cached_plan_needs_drop(
                        &mut drop_plans,
                        ty,
                        self.structs,
                        self.tuples,
                        self.enums,
                        self.tagged_defs,
                    )
                    {
                        continue;
                    }
                    let aggregate = *self
                        .struct_types
                        .get(id as usize)
                        .ok_or_else(|| self.err(format!("struct type id {id} is missing")))?;
                    let physical = self.pfield(id, next as u32);
                    let field_ptr = self
                        .builder
                        .build_struct_gep(aggregate, base, physical, "dropfield")
                        .map_err(|error| self.err(error))?;
                    work.push(Work::Drop {
                        base: field_ptr,
                        ty,
                    });
                }
                Work::Tuple { base, id, next } => {
                    let definition = self
                        .tuples
                        .get(id as usize)
                        .ok_or_else(|| self.err(format!("tuple definition id {id} is missing")))?;
                    let Some(&element) = definition.elems.get(next) else {
                        continue;
                    };
                    work.push(Work::Tuple {
                        base,
                        id,
                        next: next + 1,
                    });
                    let ty = scalar_to_ty(element);
                    if !cached_plan_needs_drop(
                        &mut drop_plans,
                        ty,
                        self.structs,
                        self.tuples,
                        self.enums,
                        self.tagged_defs,
                    ) {
                        continue;
                    }
                    let aggregate = self
                        .tuple_types
                        .get(id as usize)
                        .copied()
                        .ok_or_else(|| self.err(format!("tuple type id {id} is missing")))?;
                    let index = u32::try_from(next).map_err(|error| self.err(error))?;
                    let pointer = self
                        .builder
                        .build_struct_gep(aggregate, base, index, "droptuple")
                        .map_err(|error| self.err(error))?;
                    work.push(Work::Drop { base: pointer, ty });
                }
                Work::FixedArray {
                    base,
                    element,
                    len,
                    next,
                } => {
                    if next >= len {
                        continue;
                    }
                    let element_ty = self.llvm_type(element);
                    let array_ty = element_ty.array_type(len);
                    let zero = self.ctx.i64_type().const_zero();
                    let index = self.ctx.i64_type().const_int(next as u64, false);
                    let element_ptr = unsafe {
                        self.builder
                            .build_in_bounds_gep(array_ty, base, &[zero, index], "dropnestel")
                            .map_err(|error| self.err(error))?
                    };
                    work.push(Work::FixedArray {
                        base,
                        element,
                        len,
                        next: next + 1,
                    });
                    work.push(Work::Drop {
                        base: element_ptr,
                        ty: element,
                    });
                }
                Work::UnionFields {
                    base,
                    aggregate,
                    fields,
                    next,
                } => {
                    let Some(&(field, ty)) = fields.get(next) else {
                        continue;
                    };
                    work.push(Work::UnionFields {
                        base,
                        aggregate,
                        fields,
                        next: next + 1,
                    });
                    // A record containing [Move; 0] remains semantically Move, but its
                    // validated physical union payload can have no storage or owned leaves.
                    if matches!(field, PhysicalPayload::OmittedZero { .. }) {
                        continue;
                    }
                    let field_ptr = self
                        .union_payload_ptr(aggregate, base, field, "droppayload")?
                        .ok_or_else(|| self.err("droppable tagged payload has no storage"))?;
                    work.push(Work::Drop { base: field_ptr, ty });
                }
                Work::BranchUnion {
                    block,
                    base,
                    aggregate,
                    fields,
                    cont,
                } => {
                    self.builder.position_at_end(block);
                    work.push(Work::EndBranch(cont));
                    work.push(Work::UnionFields {
                        base,
                        aggregate,
                        fields,
                        next: 0,
                    });
                }
                Work::EndBranch(cont) => {
                    self.builder
                        .build_unconditional_branch(cont)
                        .map_err(|error| self.err(error))?;
                }
                Work::Position(block) => self.builder.position_at_end(block),
                Work::FinishDeepArray {
                    head,
                    done,
                    ptr,
                    phi,
                    index,
                } => {
                    let after = self
                        .builder
                        .get_insert_block()
                        .ok_or_else(|| self.err("no insert block"))?;
                    let next = self
                        .builder
                        .build_int_add(
                            index,
                            self.ctx.i64_type().const_int(1, false),
                            "dropdeep.inext",
                        )
                        .map_err(|error| self.err(error))?;
                    phi.add_incoming(&[(&next, after)]);
                    self.builder
                        .build_unconditional_branch(head)
                        .map_err(|error| self.err(error))?;
                    self.builder.position_at_end(done);
                    self.builder
                        .build_call(self.runtime(RuntimeKey::Free), &[ptr.into()], "")
                        .map_err(|error| self.err(error))?;
                }
            }
        }
        Ok(())
    }
}
