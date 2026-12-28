//! Textual output of MIR (`alignc emit-mir`, `docs/impl/04-mir.md` §8).
//! Used to inspect the CFG and confirm lowering / optimizations (predictability).

use crate::{
    ty_name, Block, Const, Function, Operand, ParMapStageKind, ParallelSource, Program, Rvalue,
    Stmt, Term,
};
use align_ast::{BinOp, UnOp};
use align_sema::hir;
use std::fmt::Write;

pub fn program_to_string(p: &Program) -> String {
    let mut out = String::new();
    for f in &p.fns {
        fn_to_string(&mut out, f);
        out.push('\n');
    }
    out
}

/// A deterministic structural rendering of every MIR field that can affect object emission.
///
/// [`program_to_string`] is intentionally a human-facing function-body view: it omits type tables,
/// declarations, linkage, slot alignment, and other backend inputs. That makes it useful for
/// `emit-mir`, but unsound as the complete object-cache fingerprint. This rendering instead uses
/// the derived structural `Debug` form of [`Program`], so adding a codegen-relevant field to the
/// MIR automatically adds it to the fingerprint input rather than requiring another
/// hand-maintained printer arm. Located current-plan observations are diagnostic side data and are
/// explicitly erased before rendering.
///
/// Stability is required only within one compiler build: cache keys separately include the compiler
/// build id and frontend schema version. MIR contains no unordered maps, pointers, or process-local
/// ids, so this form is deterministic across processes for one build. Located MIR deliberately
/// includes `stmt_lines`, because debug locations are codegen input; normal cached builds lower
/// unlocated MIR and therefore keep comment/whitespace-only edits invisible.
pub fn codegen_input_to_string(p: &Program) -> String {
    if p.plan_records.is_empty()
        && p.plan_certification.is_uncertified()
        && !p.plan_catalog_malformed
    {
        return format!("{p:?}");
    }
    let mut codegen_input = p.clone();
    codegen_input.plan_records.clear();
    codegen_input.plan_certification.clear();
    codegen_input.plan_catalog_malformed = false;
    format!("{codegen_input:?}")
}

/// The same stable, location-free text [`program_to_string`] prints for one function, without
/// needing to wrap it in a [`Program`] (and so without cloning it into one) — types are printed by
/// id, never resolved through the program's type tables, so a single [`Function`] prints identically
/// in or out of a program. Used by callers that hash or display one function at a time (e.g. the
/// per-unit `impl_hash` split).
pub fn function_to_string(f: &Function) -> String {
    let mut out = String::new();
    fn_to_string(&mut out, f);
    out
}

fn fn_to_string(out: &mut String, f: &Function) {
    let params: Vec<String> = f
        .params
        .iter()
        .zip(&f.param_modes)
        .map(|(s, mode)| format!("{mode:?} _{s}: {}", ty_name(f.slots[*s as usize])))
        .collect();
    let _ = writeln!(
        out,
        "fn {}({}) -> {} borrow={:?} region={:?} cleanup={:?} {{",
        f.name,
        params.join(", "),
        ty_name(f.ret),
        f.return_borrow,
        f.return_region,
        f.return_cleanup
    );
    for b in &f.blocks {
        block_to_string(out, b);
    }
    let _ = writeln!(out, "}}");
}

/// One block's MIR text. `loop_facts` compares a slow copy against the body it was derived from
/// with it, so a rewrite that moved or deleted anything inside the original loop fails re-derivation.
pub(crate) fn block_text(b: &Block) -> String {
    let mut out = String::new();
    block_to_string(&mut out, b);
    out
}

fn block_to_string(out: &mut String, b: &Block) {
    let _ = writeln!(out, "  bb{}:", b.id);
    for s in &b.stmts {
        match s {
            Stmt::Let(v, rv) => {
                let _ = writeln!(out, "    %{v} = {}", rvalue_str(rv));
            }
            Stmt::Store(slot, op) => {
                let _ = writeln!(out, "    _{slot} <- {}", operand_str(op));
            }
            Stmt::StoreField(slot, path, op) => {
                let path = path.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(".");
                let _ = writeln!(out, "    _{slot}.{path} <- {}", operand_str(op));
            }
            Stmt::StoreIndex(slot, idx, val) => {
                let _ = writeln!(out, "    _{slot}[{}] <- {}", operand_str(idx), operand_str(val));
            }
            Stmt::StoreConstArray { slot, elems, elem } => {
                // Keep the human-readable view value-exact. Cache identity uses the complete
                // structural Program, independently of this printer.
                let _ = writeln!(
                    out,
                    "    _{slot} <- const_array[{}] : {} = {}",
                    elems.len(),
                    ty_name(*elem),
                    const_elems_str(elems)
                );
            }
            Stmt::StoreElemField(slot, idx, path, val) => {
                let _ = writeln!(out, "    _{slot}[{}]{} <- {}", operand_str(idx), path_str(path), operand_str(val));
            }
            Stmt::PtrStore(ptr, idx, val) => {
                let _ = writeln!(out, "    {}[{}] <- {}", operand_str(ptr), operand_str(idx), operand_str(val));
            }
            Stmt::PtrStoreNoalias { ptr, index, value, scope } => {
                let _ = writeln!(out, "    {}[{}] <- {}  !alias.scope(out#{scope})", operand_str(ptr), operand_str(index), operand_str(value));
            }
            Stmt::VecStore { slice, index, value, n, .. } => {
                let _ = writeln!(out, "    {}[{}..+{n}] <- {}", operand_str(slice), operand_str(index), operand_str(value));
            }
            Stmt::StoreColumn { base, len, index, field, struct_id, value } => {
                let _ = writeln!(
                    out,
                    "    soa#{struct_id}({}, len={}).col{field}[{}] <- {}",
                    operand_str(base),
                    operand_str(len),
                    operand_str(index),
                    operand_str(value)
                );
            }
            Stmt::StoreElemFieldPtr { base, index, path, struct_id, value } => {
                let _ = writeln!(
                    out,
                    "    aos#{struct_id}({})[{}]{} <- {}",
                    operand_str(base),
                    operand_str(index),
                    path_str(path),
                    operand_str(value)
                );
            }
            Stmt::DropFlagInit(slot) => {
                let _ = writeln!(out, "    drop_init _{slot}");
            }
            Stmt::DropFlagMoveOut { slot, flag } => {
                let _ = writeln!(out, "    drop_move_out _{slot} flag _{flag}");
            }
            Stmt::NullTupleField(slot, idx) => {
                let _ = writeln!(out, "    null _{slot}.{idx}");
            }
            Stmt::NullStructField(slot, idx) => {
                let _ = writeln!(out, "    null _{slot}.{idx}");
            }
            Stmt::NullElemField(slot, index, path) => {
                let _ = writeln!(
                    out,
                    "    null_elem _{slot}[{}]{}",
                    operand_str(index),
                    path_str(path)
                );
            }
            Stmt::Drop(slot) => {
                let _ = writeln!(out, "    drop _{slot}");
            }
            Stmt::DropField(slot, path) => {
                let _ = writeln!(out, "    drop_field _{slot}{}", path_str(path));
            }
            Stmt::DropElem(slot, idx, sid) => {
                let _ = writeln!(out, "    drop_elem _{slot}[{}] (struct#{sid})", operand_str(idx));
            }
            Stmt::DropElemField(slot, idx, path) => {
                let _ = writeln!(out, "    drop_elem_field _{slot}[{}]{}", operand_str(idx), path_str(path));
            }
            Stmt::BorrowedElementReservation { token, root } => {
                let _ = writeln!(out, "    borrow_reserve #{token} _{root}");
            }
            Stmt::DropValue(op) => {
                let _ = writeln!(out, "    drop_value {}", operand_str(op));
            }
            Stmt::ArrayTruncate { root, path, new_len } => {
                let _ = writeln!(
                    out,
                    "    array_truncate _{root}{} {}",
                    path_str(path),
                    operand_str(new_len)
                );
            }
            Stmt::ArenaEnd(op) => {
                let _ = writeln!(out, "    arena_end {}", operand_str(op));
            }
            Stmt::RawFree(op) => {
                let _ = writeln!(out, "    raw_free {}", operand_str(op));
            }
            Stmt::ColumnBatchFinish { payload, struct_id } => {
                let _ = writeln!(
                    out,
                    "    column_batch_finish {} (struct#{struct_id})",
                    operand_str(payload)
                );
            }
            Stmt::ColumnBatchDrop { payload, struct_id } => {
                let _ = writeln!(
                    out,
                    "    column_batch_drop {} (struct#{struct_id})",
                    operand_str(payload)
                );
            }
            Stmt::RawStore { ptr, offset, value } => {
                let _ = writeln!(out, "    raw_store {}[{}] <- {}", operand_str(ptr), operand_str(offset), operand_str(value));
            }
            Stmt::TgWait(op) => {
                let _ = writeln!(out, "    tg_wait {}", operand_str(op));
            }
            Stmt::TgEnd(op) => {
                let _ = writeln!(out, "    tg_end {}", operand_str(op));
            }
        }
    }
    match &b.term {
        Term::Goto(t) => {
            let _ = writeln!(out, "    goto bb{t}");
        }
        Term::Branch(c, t, e) => {
            let _ = writeln!(out, "    branch {} ? bb{t} : bb{e}", operand_str(c));
        }
        Term::StrMatch { scrutinee, cases, otherwise } => {
            let rendered = cases
                .iter()
                .map(|(value, target)| format!("{value:?} => bb{target}"))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(out, "    str_match {} [{rendered}] else bb{otherwise}", operand_str(scrutinee));
        }
        Term::Return(Some(op)) => {
            let _ = writeln!(out, "    return {}", operand_str(op));
        }
        Term::Return(None) => {
            let _ = writeln!(out, "    return");
        }
        Term::ReturnWithCleanup(returned) => {
            let (value, cleanup) = returned.as_ref();
            let _ = writeln!(
                out,
                "    return_with_cleanup {}, {}",
                operand_str(value),
                operand_str(cleanup)
            );
        }
        Term::Unreachable => {
            let _ = writeln!(out, "    unreachable");
        }
    }
}

fn rvalue_str(rv: &Rvalue) -> String {
    match rv {
        Rvalue::Use(op) => operand_str(op),
        Rvalue::Load(slot) => format!("load _{slot}"),
        Rvalue::Un(op, a) => format!("{}{}", unop_str(*op), operand_str(a)),
        Rvalue::Cast { operand, from, to } => {
            format!("{} as {} (from {})", operand_str(operand), ty_name(*to), ty_name(*from))
        }
        Rvalue::Bin(op, a, b) => {
            format!("{} {} {}", operand_str(a), binop_str(*op), operand_str(b))
        }
        Rvalue::FloatBin { op, a, b, mode } => format!(
            "float[{}]({} {} {})",
            mode.bits,
            operand_str(a),
            binop_str(*op),
            operand_str(b)
        ),
        Rvalue::FloatFma { ty, a, b, c, mode } => format!(
            "float[{}].fma({}, {}, {}) : {}",
            mode.bits,
            operand_str(a),
            operand_str(b),
            operand_str(c),
            ty_name(*ty)
        ),
        Rvalue::IntArith {
            op,
            mode,
            int_ty,
            a,
            b,
        } => {
            let m = match mode {
                align_sema::ArithMode::Saturating => "saturating",
                align_sema::ArithMode::Checked => "checked",
            };
            format!("{m}({} {} {} : {})", operand_str(a), binop_str(*op), operand_str(b), ty_name(*int_ty))
        }
        Rvalue::MathOp { fn_, ty, operands } => {
            let f = fn_.source_name();
            let a: Vec<String> = operands.iter().map(operand_str).collect();
            format!("{f}({}) : {}", a.join(", "), ty_name(*ty))
        }
        Rvalue::Call(target, args) => {
            let a: Vec<String> = args.iter().map(operand_str).collect();
            match target {
                crate::DirectCall::Program(name) => {
                    format!("call program {name}({})", a.join(", "))
                }
                crate::DirectCall::Runtime(key) => {
                    format!("call runtime {}({})", key.logical_name(), a.join(", "))
                }
            }
        }
        Rvalue::SqliteCallbackDescriptor(descriptor) => format!(
            "sqlite_callback(target={}, effect={:?}, family={})",
            descriptor.target, descriptor.effect, descriptor.family_version
        ),
        Rvalue::CallWithCleanup(call) => {
            let crate::DirectCallWithCleanup { target, args, cleanup } = call.as_ref();
            let a: Vec<String> = args.iter().map(operand_str).collect();
            format!("call_with_cleanup program {target}({}) -> %{cleanup}", a.join(", "))
        }
        Rvalue::FnAddr { target, signature } => {
            format!("fn_addr {target} signature={signature:?}")
        }
        Rvalue::Closure {
            lifted,
            captures,
            signature,
            ..
        } => {
            let c: Vec<String> = captures.iter().map(operand_str).collect();
            format!("closure {lifted} [{}] signature={signature:?}", c.join(", "))
        }
        Rvalue::CallIndirect {
            callee,
            args,
            signature,
            ..
        } => {
            let a: Vec<String> = args.iter().map(operand_str).collect();
            format!(
                "call_indirect {}({}) signature={signature:?}",
                operand_str(callee),
                a.join(", ")
            )
        }
        Rvalue::CallIndirectWithCleanup(call) => {
            let crate::IndirectCallWithCleanup {
                callee,
                args,
                signature,
                cleanup,
                ..
            } = call.as_ref();
            let a: Vec<String> = args.iter().map(operand_str).collect();
            format!(
                "call_indirect_with_cleanup {}({}) signature={signature:?} -> %{cleanup}",
                operand_str(callee),
                a.join(", ")
            )
        }
        Rvalue::RawCall {
            callee,
            args,
            signature,
            ..
        } => {
            let a: Vec<String> = args.iter().map(operand_str).collect();
            format!(
                "raw_call {}({}) signature={signature:?}",
                operand_str(callee),
                a.join(", ")
            )
        }
        Rvalue::Field(slot, path) => format!("_{slot}.{}", path.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(".")),
        Rvalue::Select { cond, a, b } => format!("select({}, {}, {})", operand_str(cond), operand_str(a), operand_str(b)),
        Rvalue::SoaColumn { base, struct_id, field } => format!("soa_col(_{base}: struct#{struct_id}, .{field})"),
        Rvalue::OptionSome(op) => format!("Some({})", operand_str(op)),
        Rvalue::OptionNone => "None".to_string(),
        Rvalue::OptionIsSome(op) => format!("is_some({})", operand_str(op)),
        Rvalue::OptionUnwrap(op) => format!("unwrap({})", operand_str(op)),
        Rvalue::ResultOk(op) => format!("Ok({})", operand_str(op)),
        Rvalue::ResultErr(op) => format!("Err({})", operand_str(op)),
        Rvalue::ResultIsOk(op) => format!("is_ok({})", operand_str(op)),
        Rvalue::ResultUnwrapOk(op) => format!("unwrap_ok({})", operand_str(op)),
        Rvalue::ResultUnwrapErr(op) => format!("unwrap_err({})", operand_str(op)),
        Rvalue::MakeEnum { enum_id, variant, payload } => {
            let ps: Vec<String> = payload.iter().map(operand_str).collect();
            format!("enum#{enum_id}.{variant}({})", ps.join(", "))
        }
        Rvalue::EnumTagEq { enum_id, scrutinee, variant } => {
            format!("tag_eq(enum#{enum_id}, {}, {variant})", operand_str(scrutinee))
        }
        Rvalue::EnumPayload { enum_id, variant, slot, operand } => {
            format!("enum_payload(enum#{enum_id}.{variant}[{slot}], {})", operand_str(operand))
        }
        Rvalue::ArenaBegin => "arena_begin".to_string(),
        Rvalue::TgBegin => "tg_begin".to_string(),
        Rvalue::SpawnTask { lifted, captures, fallible, .. } => {
            format!("spawn_task{} {}({})", if *fallible { " fallible" } else { "" }, lifted,
                captures.iter().map(operand_str).collect::<Vec<_>>().join(", "))
        }
        Rvalue::TgWaitResult { tg, fallible } => {
            format!("tg_wait{} {}", if *fallible { " fallible" } else { "" }, operand_str(tg))
        }
        Rvalue::HeapAlloc(h, init) => format!("heap_alloc({}, {})", operand_str(h), operand_str(init)),
        Rvalue::RawTryAlloc { size, error_enum } => format!("raw_try_alloc({}, Error#{error_enum})", operand_str(size)),
        Rvalue::RawAlloc(size) => format!("raw_alloc({})", operand_str(size)),
        Rvalue::ColumnBatchCreate { max_rows, struct_id } => format!(
            "column_batch_create({}, struct#{struct_id})",
            operand_str(max_rows)
        ),
        Rvalue::ColumnBatchAppend { payload, inputs, struct_id } => format!(
            "column_batch_append({}, {} fields, struct#{struct_id})",
            operand_str(payload),
            inputs.len()
        ),
        Rvalue::ColumnBatchRow { payload, index, struct_id, .. } => format!(
            "column_batch_row({}, {}, struct#{struct_id})",
            operand_str(payload),
            operand_str(index)
        ),
        Rvalue::ColumnBatchSoa { payload, struct_id, .. } => format!(
            "column_batch_soa({}, struct#{struct_id})",
            operand_str(payload)
        ),
        Rvalue::RawNull => "raw_null()".to_string(),
        Rvalue::RawLoad { ptr, offset, .. } => format!("raw_load({}[{}])", operand_str(ptr), operand_str(offset)),
        Rvalue::RawPointerLoad { ptr, offset } => {
            format!("raw_pointer_load({}[{}])", operand_str(ptr), operand_str(offset))
        }
        Rvalue::StaticDescriptorView { ptr, offset } => {
            format!("static_descriptor_view({}[{}])", operand_str(ptr), offset)
        }
        Rvalue::RawOffset { ptr, offset } => format!("raw_offset({}, {})", operand_str(ptr), operand_str(offset)),
        Rvalue::RawIsNull(pointer) => format!("raw_is_null({})", operand_str(pointer)),
        Rvalue::TaskTake(op) => format!("task_take({})", operand_str(op)),
        Rvalue::BoxGet(op) => format!("box_get({})", operand_str(op)),
        Rvalue::BoxClone(h, src) => format!("box_clone({}, {})", operand_str(h), operand_str(src)),
        Rvalue::Index(slot, idx) => format!("_{slot}[{}]", operand_str(idx)),
        Rvalue::IndexField(slot, idx, path) => {
            let fields = path.iter().map(|f| f.to_string()).collect::<Vec<_>>().join(".");
            format!("_{slot}[{}].{fields}", operand_str(idx))
        }
        Rvalue::MakeVec { elems, elem, n } => {
            let parts: Vec<String> = elems.iter().map(operand_str).collect();
            format!("vec{n}<{}>[{}]", ty_name(*elem), parts.join(", "))
        }
        Rvalue::VecExtract { vec, lane, .. } => format!("{}[{lane}]", operand_str(vec)),
        Rvalue::VecInsert { vec, value, lane } => format!("insert({}, [{lane}] <- {})", operand_str(vec), operand_str(value)),
        Rvalue::VecSumWhere { vec, mask, .. } => format!("sum_where({}, {})", operand_str(vec), operand_str(mask)),
        Rvalue::VecDot { a, b, .. } => format!("dot({}, {})", operand_str(a), operand_str(b)),
        Rvalue::VecMinMax { vec, max, .. } => format!("{}({})", if *max { "vmax" } else { "vmin" }, operand_str(vec)),
        Rvalue::VecSum { vec, .. } => format!("vsum({})", operand_str(vec)),
        Rvalue::MaskAny { mask, .. } => format!("mask_any({})", operand_str(mask)),
        Rvalue::VecLoad { slice, index, n, .. } => format!("{}[{}..+{n}]", operand_str(slice), operand_str(index)),
        Rvalue::IndexFieldPtr { base, index, path, struct_id } => {
            format!("{}[{}].{} (struct#{struct_id})", operand_str(base), operand_str(index), path.iter().map(u32::to_string).collect::<Vec<_>>().join("."))
        }
        Rvalue::IndexColumn { base, index, field, struct_id } => {
            format!("{}.col{field}[{}] (soa struct#{struct_id})", operand_str(base), operand_str(index))
        }
        Rvalue::SoaGather { base, index, struct_id } => {
            format!("soa_gather({}[{}] : struct#{struct_id})", operand_str(base), operand_str(index))
        }
        Rvalue::IndexPtr { base, index, struct_id } => {
            format!("{}[{}] (struct#{struct_id})", operand_str(base), operand_str(index))
        }
        Rvalue::MakeTuple { tuple_id, elems } => {
            let parts: Vec<String> = elems.iter().map(operand_str).collect();
            format!("tuple#{tuple_id}({})", parts.join(", "))
        }
        Rvalue::TupleIndex { tuple, index } => format!("{}.{index}", operand_str(tuple)),
        Rvalue::MakeSlice(slot, n) => format!("slice(_{slot}, {n})"),
        Rvalue::MakeFieldSlice(slot, path, n) => format!(
            "slice(_{slot}.{}, {n})",
            path.iter().map(u32::to_string).collect::<Vec<_>>().join(".")
        ),
        Rvalue::ArenaAlloc { handle, count, elem } => {
            format!("arena_alloc({}, {} x {})", operand_str(handle), operand_str(count), crate::ty_name(*elem))
        }
        Rvalue::HeapAllocBuf { count, elem } => {
            format!("heap_alloc({} x {})", operand_str(count), crate::ty_name(*elem))
        }
        Rvalue::SoaAlloc { handle, len, struct_id } => {
            format!("soa_alloc({}, {} rows x struct#{struct_id})", operand_str(handle), operand_str(len))
        }
        Rvalue::MakeDynArray { ptr, len } => {
            format!("array({}, {})", operand_str(ptr), operand_str(len))
        }
        Rvalue::GroupAgg { keys, vals, out_keys, out_vals, op } => {
            format!(
                "group_{:?}(keys={}, vals={} -> {}, {})",
                op,
                operand_str(keys),
                operand_str(vals),
                operand_str(out_keys),
                operand_str(out_vals)
            )
        }
        Rvalue::GroupAggStrCols { keys, vals, out_keys, out_vals, op } => {
            format!(
                "group_{:?}_str_cols(keys={}, vals={} -> {}, {})",
                op,
                operand_str(keys),
                operand_str(vals),
                operand_str(out_keys),
                operand_str(out_vals)
            )
        }
        Rvalue::GroupAggStr { base, struct_id, key_field, value_field, op, out_keys, out_vals } => {
            let val = value_field.map(|v| format!(".val{v}")).unwrap_or_default();
            format!(
                "group_{op:?}_str(base=slot{base} struct#{struct_id}.key{key_field}{val} -> {}, {})",
                operand_str(out_keys),
                operand_str(out_vals)
            )
        }
        Rvalue::GroupAggMultiCols { base, struct_id, key_field, aggs } => {
            let specs: Vec<_> = aggs.iter().map(|(op, field)| format!("{op:?}/{field:?}")).collect();
            format!("group_multi_cols(slot{base} struct#{struct_id}.key{key_field} [{}])", specs.join(", "))
        }
        Rvalue::GroupAggMultiStr { base, struct_id, key_field, aggs, out_keys, out_vals } => {
            let specs: Vec<String> = aggs
                .iter()
                .map(|(op, vf)| format!("{op:?}{}", vf.map(|v| format!("(.val{v})")).unwrap_or_default()))
                .collect();
            let outs: Vec<String> = out_vals.iter().map(operand_str).collect();
            format!(
                "group_multi_str(base=slot{base} struct#{struct_id}.key{key_field} [{}] -> keys={}, vals=[{}])",
                specs.join(", "),
                operand_str(out_keys),
                outs.join(", ")
            )
        }
        Rvalue::DictEncode { base, struct_id, key_field, out_ids, out_dict } => {
            format!(
                "dict_encode(base=slot{base} struct#{struct_id}.key{key_field} -> ids={}, dict={})",
                operand_str(out_ids),
                operand_str(out_dict)
            )
        }
        Rvalue::MakeDictEncoded { source, ids, dict } => {
            format!("dict_encoded{{source={}, ids={}, dict={}}}", operand_str(source), operand_str(ids), operand_str(dict))
        }
        Rvalue::DictField { base, idx } => format!("dict_field(slot{base}.{idx})"),
        Rvalue::GatherColumnI64 { source, struct_id, field, out } => {
            format!("gather_i64({} struct#{struct_id}.field{field} -> {})", operand_str(source), operand_str(out))
        }
        Rvalue::DictLookup { ids, n, dict, out } => {
            format!("dict_lookup(ids={}, n={}, dict={} -> {})", operand_str(ids), operand_str(n), operand_str(dict), operand_str(out))
        }
        Rvalue::Chunks { src, n, elem } => {
            format!("chunks({}, {} x {})", operand_str(src), operand_str(n), crate::ty_name(*elem))
        }
        Rvalue::ParMapParallel { src, func, stages, captures, elem_in, elem_out, work_weight, .. } => {
            let caps = stages
                .iter()
                .flat_map(|stage| stage.captures.iter())
                .chain(captures.iter())
                .map(operand_str)
                .collect::<Vec<_>>()
                .join(", ");
            let chain = if stages.is_empty() {
                func.as_str().to_owned()
            } else {
                let prefix = stages
                    .iter()
                    .map(|stage| match stage.kind {
                        ParMapStageKind::Map => stage
                            .func
                            .as_ref()
                            .map(|target| target.as_str().to_owned())
                            .unwrap_or_else(|| "<missing-map>".to_string()),
                        ParMapStageKind::Filter => format!(
                            "where {}",
                            stage
                                .func
                                .as_ref()
                                .map(|target| target.as_str())
                                .unwrap_or("<missing-filter>")
                        ),
                        ParMapStageKind::FilterStrContains => "where str.contains".to_string(),
                        ParMapStageKind::Project { field } => format!("field#{field}"),
                        ParMapStageKind::FilterField { field } => format!("where field#{field}"),
                    })
                    .collect::<Vec<_>>()
                    .join(" -> ");
                format!("{prefix} -> {func}")
            };
            if caps.is_empty() {
                format!("par_map[{chain}]({}: {} -> {}; work={work_weight})", parallel_source_str(src), crate::ty_name(*elem_in), crate::ty_name(*elem_out))
            } else {
                format!("par_map[{chain}]({}: {} -> {}; work={work_weight}; captures=[{}])", parallel_source_str(src), crate::ty_name(*elem_in), crate::ty_name(*elem_out), caps)
            }
        }
        Rvalue::ParMapReduce { src, func, captures, elem_in, elem_out, work_weight, .. } => {
            let caps = captures.iter().map(operand_str).collect::<Vec<_>>().join(", ");
            if caps.is_empty() {
                format!("par_map_reduce[{}]({}: {} -> {}; work={work_weight})", func, parallel_source_str(src), crate::ty_name(*elem_in), crate::ty_name(*elem_out))
            } else {
                format!("par_map_reduce[{}]({}: {} -> {}; work={work_weight}; captures=[{}])", func, parallel_source_str(src), crate::ty_name(*elem_in), crate::ty_name(*elem_out), caps)
            }
        }
        Rvalue::SliceLen(op) => format!("slice_len({})", operand_str(op)),
        Rvalue::IndexedFieldView(op) => format!("indexed_field_view({})", operand_str(op)),
        Rvalue::SlicePtr(op) => format!("slice_ptr({})", operand_str(op)),
        Rvalue::SliceIndex(s, idx) => format!("{}[{}]", operand_str(s), operand_str(idx)),
        Rvalue::SliceIndexNoalias { slice, index, scope } => format!("{}[{}] !alias.scope(in#{scope})", operand_str(slice), operand_str(index)),
        Rvalue::SubSlice { base, start, len, elem } => {
            format!("subslice({}, +{}, len={} : {})", operand_str(base), operand_str(start), operand_str(len), ty_name(*elem))
        }
        Rvalue::StrLit(s) => format!("{s:?}"),
        Rvalue::ConstArray { elems, elem } => {
            // Keep the human-readable view value-exact, as for Stmt::StoreConstArray.
            format!("const_array[{}] : {} = {}", elems.len(), ty_name(*elem), const_elems_str(elems))
        }
        Rvalue::StaticData(data) => format!(
            "static_data(size={}, align={}, relocs={})",
            data.bytes.len(),
            data.align,
            data.relocations.len()
        ),
        Rvalue::StrClone(op) => format!("str_clone({})", operand_str(op)),
        Rvalue::CloneIn { value, handle } => {
            format!("clone_in({}, {})", operand_str(value), operand_str(handle))
        }
        Rvalue::StrParseI64 { input, out } => format!("str_parse_i64({}, _{})", operand_str(input), out),
        Rvalue::StrPredicate { kind, haystack, needle } => {
            let name = match kind {
                align_sema::hir::StrPredKind::Contains => "str_contains",
                align_sema::hir::StrPredKind::StartsWith => "str_starts_with",
                align_sema::hir::StrPredKind::EndsWith => "str_ends_with",
                align_sema::hir::StrPredKind::Find => "str_find",
                align_sema::hir::StrPredKind::Rfind => "str_rfind",
                align_sema::hir::StrPredKind::FindAny => "str_find_any",
                align_sema::hir::StrPredKind::EqIgnoreCase => "str_eq_ignore_case",
            };
            format!("{name}({}, {})", operand_str(haystack), operand_str(needle))
        }
        Rvalue::StrFinderNew { needle } => format!("str_finder_new({})", operand_str(needle)),
        Rvalue::StrFinderFind { plan, haystack } => {
            format!("str_finder_find({}, {})", operand_str(plan), operand_str(haystack))
        }
        Rvalue::StrTrim { kind, recv } => {
            let name = match kind {
                align_sema::hir::StrTrimKind::Both => "str_trim",
                align_sema::hir::StrTrimKind::Start => "str_trim_start",
                align_sema::hir::StrTrimKind::End => "str_trim_end",
            };
            format!("{name}({})", operand_str(recv))
        }
        Rvalue::BuilderNew { capacity } => format!("builder_new(cap={})", operand_str(capacity)),
        Rvalue::BuilderWriteStr(b, s) => format!("builder_write({}, {})", operand_str(b), operand_str(s)),
        Rvalue::BuilderWriteInt(b, n) => format!("builder_write_int({}, {})", operand_str(b), operand_str(n)),
        Rvalue::BuilderWriteBool(b, v) => format!("builder_write_bool({}, {})", operand_str(b), operand_str(v)),
        Rvalue::BuilderWriteChar(b, c) => format!("builder_write_char({}, {})", operand_str(b), operand_str(c)),
        Rvalue::BuilderWriteFloat(b, x) => format!("builder_write_float({}, {})", operand_str(b), operand_str(x)),
        Rvalue::BuilderWritePair(b, s1, s2) => format!("builder_write_pair({}, {}, {})", operand_str(b), operand_str(s1), operand_str(s2)),
        Rvalue::BuilderWriteStrIntStr(b, s1, n, s2) => format!(
            "builder_write_str_int_str({}, {}, {}, {})",
            operand_str(b),
            operand_str(s1),
            operand_str(n),
            operand_str(s2)
        ),
        Rvalue::BuilderToString(op) => format!("builder_to_string({})", operand_str(op)),
        Rvalue::TemplateHtmlNew { resource } => format!("template_html_new(resource={resource})"),
        Rvalue::TemplateHtmlWrite {
            resource,
            output,
            value,
        } => format!(
            "template_html_write(resource={resource}, {}, {})",
            operand_str(output),
            operand_str(value)
        ),
        Rvalue::TemplateHtmlRaw {
            resource,
            output,
            value,
        } => format!(
            "template_html_raw(resource={resource}, {}, {})",
            operand_str(output),
            operand_str(value)
        ),
        Rvalue::TemplateHtmlToString { resource, output } => format!(
            "template_html_to_string(resource={resource}, {})",
            operand_str(output)
        ),
        Rvalue::Template(pieces, _arena) => {
            let ps: Vec<String> = pieces
                .iter()
                .map(|p| match p {
                    crate::TemplatePiece::Static(s) => format!("{s:?}"),
                    crate::TemplatePiece::IntHole(o) => format!("int({})", operand_str(o)),
                    crate::TemplatePiece::StrHole(o) => format!("str({})", operand_str(o)),
                    crate::TemplatePiece::BoolHole(o) => format!("bool({})", operand_str(o)),
                    crate::TemplatePiece::CharHole(o) => format!("char({})", operand_str(o)),
                    crate::TemplatePiece::FloatHole(o) => format!("float({})", operand_str(o)),
                    crate::TemplatePiece::JsonStrHole(o) => format!("json_str({})", operand_str(o)),
                    crate::TemplatePiece::JsonDoc(o) => format!("json_doc({})", operand_str(o)),
                    crate::TemplatePiece::OwnedJsonRecords { value, plan } => {
                        format!(
                            "owned_json_records_v4(root=struct#{}, graph={:?}, {})",
                            plan.root,
                            plan.records,
                            operand_str(value)
                        )
                    }
                    crate::TemplatePiece::OptionField { opt, name } => format!("opt_field({name:?}, {})", operand_str(opt)),
                    crate::TemplatePiece::OptionStructField { opt, name, struct_id } => {
                        format!("opt_struct_field({name:?}, struct#{struct_id}, {})", operand_str(opt))
                    }
                    crate::TemplatePiece::PopComma => "pop_comma".to_string(),
                    crate::TemplatePiece::StructArrayField { array, struct_id } => format!("struct_array_field(struct#{struct_id}, {})", operand_str(array)),
                    crate::TemplatePiece::ScalarArrayField { array, elem } => format!("scalar_array_field({}, {})", crate::ty_name(align_sema::scalar_to_ty(*elem)), operand_str(array)),
                    crate::TemplatePiece::UnionValue { value, enum_id } => {
                        format!("union_value(enum#{enum_id}, {})", operand_str(value))
                    }
                })
                .collect();
            format!("template[{}]", ps.join(", "))
        }
        Rvalue::JsonEncode {
            pieces,
            max_bytes,
            options,
            out,
        } => format!(
            "json.encode({} pieces, max={}, options={}, -> _{out})",
            pieces.len(),
            max_bytes.as_ref().map(operand_str).unwrap_or_else(|| "unbounded".to_string()),
            options.as_ref().map(operand_str).unwrap_or_else(|| "default".to_string())
        ),
        Rvalue::JsonDecode { struct_id, input, out, .. } => {
            format!("json_decode(struct#{struct_id}, {}, -> _{out})", operand_str(input))
        }
        Rvalue::JsonOwnedDecode { root_kind, plan, input, out, arena } => {
            format!(
                "json_owned_decode_v4({root_kind:?} struct#{}, graph={:?}, {}, -> _{out}, arena={arena:?})",
                plan.root,
                plan.records,
                operand_str(input)
            )
        }
        Rvalue::JsonDecodeArray { elem, input, out, arena } => {
            let arena = arena.as_ref().map(|a| format!(", arena={}", operand_str(a))).unwrap_or_default();
            format!("json_decode_array({} x {}, -> _{out}{arena})", operand_str(input), crate::ty_name(*elem))
        }
        Rvalue::JsonDecodeScalar { scalar, input, out } => {
            format!("json_decode_scalar({} : {}, -> _{out})", operand_str(input), crate::ty_name(*scalar))
        }
        Rvalue::JsonDecodeStructArray { struct_id, input, out, .. } => {
            format!("json_decode_struct_array(struct#{struct_id}, {}, -> _{out})", operand_str(input))
        }
        Rvalue::JsonDecodeSoa { struct_id, input, out, arena } => {
            format!("json_decode_soa(struct#{struct_id}, {}, arena={}, -> _{out})", operand_str(input), operand_str(arena))
        }
        Rvalue::CsvDecode {
            struct_id,
            options_struct_id: _,
            input,
            arena,
            options,
            out,
        } => format!(
            "csv_decode(struct#{struct_id}, {}, arena={}, options={}, -> _{out})",
            operand_str(input),
            operand_str(arena),
            operand_str(options)
        ),
        Rvalue::JsonDecodeUnion { enum_id, input, out, .. } => {
            format!("json_decode_union(enum#{enum_id}, {}, -> _{out})", operand_str(input))
        }
        Rvalue::JsonDoc { input, arena, out } => {
            format!("json_doc({}, arena={}, -> _{out})", operand_str(input), operand_str(arena))
        }
        Rvalue::JsonDocKind { doc } => format!("json_doc_kind({})", operand_str(doc)),
        Rvalue::JsonDocGet { doc, key, out } => format!("json_doc_get({}, {}, -> _{out})", operand_str(doc), operand_str(key)),
        Rvalue::JsonDocAt { doc, index, out } => format!("json_doc_at({}, {}, -> _{out})", operand_str(doc), operand_str(index)),
        Rvalue::JsonDocAsStr { doc, out } => format!("json_doc_as_str({}, -> _{out})", operand_str(doc)),
        Rvalue::JsonDocAsScalar { scalar, doc, out } => {
            format!("json_doc_as_scalar({} : {}, -> _{out})", operand_str(doc), crate::ty_name(*scalar))
        }
        Rvalue::JsonDocLen { doc } => format!("json_doc_len({})", operand_str(doc)),
        Rvalue::JsonDocKey { doc, index, out } => format!("json_doc_key({}, {}, -> _{out})", operand_str(doc), operand_str(index)),
        Rvalue::JsonDocCollect { kind, doc, arena, out } => format!("json_doc_collect({kind:?}, {}, arena={}, -> _{out})", operand_str(doc), operand_str(arena)),
        Rvalue::JsonScanNew { input } => format!("json_scan_new({})", operand_str(input)),
        Rvalue::JsonScanNext { scanner, struct_id, cursor, row } => {
            format!("json_scan_next({}, struct#{struct_id}, cursor=_{cursor}, -> row _{row})", operand_str(scanner))
        }
        Rvalue::FsReadFile { path, out } => {
            format!("fs_read_file({}, -> _{out})", operand_str(path))
        }
        Rvalue::FsCreatePrivateTempDir { prefix, out } => {
            format!("fs_create_private_temp_dir({}, -> _{out})", operand_str(prefix))
        }
        Rvalue::ReaderOpen { path, regular_only, out } => format!("{}({}, -> _{out})", if *regular_only { "fs_open_regular" } else { "fs_open" }, operand_str(path)),
        Rvalue::ReaderOpenBeneath {
            root,
            relative,
            out,
        } => {
            format!(
                "fs_open_beneath({}, {}, -> _{out})",
                operand_str(root),
                operand_str(relative)
            )
        }
        Rvalue::ReaderOpenBeneathSingleLink {
            root,
            relative,
            out,
        } => {
            format!(
                "fs_open_beneath_single_link({}, {}, -> _{out})",
                operand_str(root),
                operand_str(relative)
            )
        }
        Rvalue::WriterCreate { path, out } => format!("fs_create({}, -> _{out})", operand_str(path)),
        Rvalue::WriterCreateExclusive { path, out } => format!("fs_create_exclusive({}, -> _{out})", operand_str(path)),
        Rvalue::WriterCreateExclusiveBeneath {
            root,
            relative,
            out,
        } => {
            format!(
                "fs_create_exclusive_beneath({}, {}, -> _{out})",
                operand_str(root),
                operand_str(relative)
            )
        }
        Rvalue::ReaderStdin => "io_reader_stdin()".to_string(),
        Rvalue::WriterStd { fd, buffered } => format!("io_writer_std(fd={fd}, buffered={buffered})"),
        Rvalue::ReaderRead(r, buf) => format!("io_read({}, {})", operand_str(r), operand_str(buf)),
        Rvalue::ReaderBuffered(r) => format!("io_buffered({})", operand_str(r)),
        Rvalue::ReaderReadLine(r, buf) => format!("io_read_line({}, {})", operand_str(r), operand_str(buf)),
        Rvalue::BytesAsStr { bytes, out } => format!("bytes_as_str({}, -> _{out})", operand_str(bytes)),
        Rvalue::CompressStream { kind, decompress, reader, writer, numeric, dictionary } => {
            let action = if *decompress { "decompress" } else { "compress" };
            let dict = dictionary.as_ref().map(|d| format!(", {}", operand_str(d))).unwrap_or_default();
            format!("{action}_{kind:?}_to({}, {}, {}{dict})", operand_str(reader), operand_str(writer), operand_str(numeric))
        }
        Rvalue::IoCopy(r, w) => format!("io_copy({}, {})", operand_str(r), operand_str(w)),
        Rvalue::WriterWrite(w, s) => format!("io_write({}, {})", operand_str(w), operand_str(s)),
        Rvalue::WriterWriteBuilder(w, b) => format!("io_write_builder({}, {})", operand_str(w), operand_str(b)),
        Rvalue::WriterSync(w) => format!("io_sync({})", operand_str(w)),
        Rvalue::WriterFlush(w) => format!("io_flush({})", operand_str(w)),
        Rvalue::LogNew(w, level) => format!("log_new({}, {})", operand_str(w), operand_str(level)),
        Rvalue::LogEnabled(logger, level) => format!("log_enabled({}, {})", operand_str(logger), operand_str(level)),
        Rvalue::LogLine(logger, level, message) => format!("log_line({}, {}, {})", operand_str(logger), operand_str(level), operand_str(message)),
        Rvalue::LogLineBuilder(logger, level, message) => format!("log_line_builder({}, {}, {})", operand_str(logger), operand_str(level), operand_str(message)),
        Rvalue::LogFlush(logger) => format!("log_flush({})", operand_str(logger)),
        Rvalue::XmlParse {
            input,
            error_enum,
            cleanup,
        } => {
            format!(
                "xml_parse({}, error_enum={}, cleanup=%{})",
                operand_str(input), error_enum, cleanup
            )
        }
        Rvalue::XmlNext { reader, event_enum } => {
            format!("xml_next({}, event_enum={})", operand_str(reader), event_enum)
        }
        Rvalue::XmlName { reader } => format!("xml_name({})", operand_str(reader)),
        Rvalue::XmlAttributeCount(reader) => {
            format!("xml_attribute_count({})", operand_str(reader))
        }
        Rvalue::XmlAttributeName { reader, index } => format!(
            "xml_attribute_name({}, {})",
            operand_str(reader),
            operand_str(index)
        ),
        Rvalue::XmlAttributeValue { reader, index } => format!(
            "xml_attribute_value({}, {})",
            operand_str(reader),
            operand_str(index)
        ),
        Rvalue::XmlText { reader } => format!("xml_text({})", operand_str(reader)),
        Rvalue::CodecOpen { input, error_enum } => {
            format!("codec_open({}, Error#{error_enum})", operand_str(input))
        }
        Rvalue::CodecBatchRows(batch) => format!("codec_batch_rows({})", operand_str(batch)),
        Rvalue::CodecBatchColumns(batch) => {
            format!("codec_batch_columns({})", operand_str(batch))
        }
        Rvalue::CodecBatchName(batch, index) => format!(
            "codec_batch_name({}, {})",
            operand_str(batch),
            operand_str(index)
        ),
        Rvalue::CodecBatchKind(batch, index) => format!(
            "codec_batch_kind({}, {})",
            operand_str(batch),
            operand_str(index)
        ),
        Rvalue::CodecBatchFind(batch, name) => format!(
            "codec_batch_find({}, {})",
            operand_str(batch),
            operand_str(name)
        ),
        Rvalue::CodecBatchColumn { batch, index, kind } => format!(
            "codec_batch_column_{kind:?}({}, {})",
            operand_str(batch),
            operand_str(index)
        ),
        Rvalue::CodecColumnLen(column) => {
            format!("codec_column_len({})", operand_str(column))
        }
        Rvalue::CodecColumnAt { column, index, kind } => format!(
            "codec_column_at_{kind:?}({}, {})",
            operand_str(column),
            operand_str(index)
        ),
        Rvalue::CodecEncoderNew { rows, out } => {
            format!("codec_encoder_new({}, -> _{out})", operand_str(rows))
        }
        Rvalue::CodecEncoderPut {
            encoder,
            name,
            values,
            kind,
        } => format!(
            "codec_encoder_put_{kind:?}({}, {}, {})",
            operand_str(encoder),
            operand_str(name),
            operand_str(values)
        ),
        Rvalue::CodecEncoderFinish(encoder) => {
            format!("codec_encoder_finish({})", operand_str(encoder))
        }
        Rvalue::FrameInnerJoin {
            left,
            right,
            max_pairs,
            kind,
            out,
        } => format!(
            "frame_inner_join_{kind:?}({}, {}, {}, -> _{out})",
            operand_str(left),
            operand_str(right),
            operand_str(max_pairs),
        ),
        Rvalue::FileCreateRw { path, out } => format!("fs_create_rw({}, -> _{out})", operand_str(path)),
        Rvalue::FileOpenRw { path, out } => format!("fs_open_rw({}, -> _{out})", operand_str(path)),
        Rvalue::FileOpenRo { path, out, regular_only } => format!("{}({}, -> _{out})", if *regular_only { "fs_open_ro_regular" } else { "fs_open_ro" }, operand_str(path)),
        Rvalue::FileCreateRwExclusive { path, out } => format!("fs_create_rw_exclusive({}, -> _{out})", operand_str(path)),
        Rvalue::FilePread { file, buffer, offset } => format!("file_pread({}, {}, {})", operand_str(file), operand_str(buffer), operand_str(offset)),
        Rvalue::FilePreadInto { file, buffer, destination_offset, length, offset } => format!("file_pread_into({}, {}, {}, {}, {})", operand_str(file), operand_str(buffer), operand_str(destination_offset), operand_str(length), operand_str(offset)),
        Rvalue::FileReadAt { file, offset, destination } => format!("file_read_at({}, {}, {})", operand_str(file), operand_str(offset), operand_str(destination)),
        Rvalue::FilePwrite { file, data, offset } => format!("file_pwrite({}, {}, {})", operand_str(file), operand_str(data), operand_str(offset)),
        Rvalue::FileSync(file) => format!("file_sync({})", operand_str(file)),
        Rvalue::FileLen { file } => format!("file_len({})", operand_str(file)),
        Rvalue::BufferNew { capacity, fill, alignment, pages } => match fill {
            Some(value) => format!("buffer_filled({}, {}, {}, {})", operand_str(capacity), operand_str(value), operand_str(alignment), operand_str(pages)),
            None => format!("buffer_new({}, {}, {})", operand_str(capacity), operand_str(alignment), operand_str(pages)),
        },
        Rvalue::BufferTryNew { capacity, fill, alignment, pages, out } => match fill {
            Some(value) => format!("buffer_try_filled({}, {}, {}, {}, -> _{out})", operand_str(capacity), operand_str(value), operand_str(alignment), operand_str(pages)),
            None => format!("buffer_try_new({}, {}, {}, -> _{out})", operand_str(capacity), operand_str(alignment), operand_str(pages)),
        },
        Rvalue::BuilderBytes(owner) => format!("builder_bytes({})", operand_str(owner)),
        Rvalue::BufferBytes(buf) => format!("buffer_bytes({})", operand_str(buf)),
        Rvalue::BufferLen(buf) => format!("buffer_len({})", operand_str(buf)),
        Rvalue::BufferCapacity(buf) => format!("buffer_capacity({})", operand_str(buf)),
        Rvalue::BuilderLen(owner) => format!("builder_len({})", operand_str(owner)),
        Rvalue::ArrayBuilderRead { builder, index, elem } => format!("array_builder_read<{}>({}, {})", ty_name(*elem), operand_str(builder), operand_str(index)),
        Rvalue::ArrayBuilderLen(owner) => format!("array_builder_len({})", operand_str(owner)),
        Rvalue::BytesView { bytes, elem } => {
            format!("bytes_view_le<{elem:?}>({})", operand_str(bytes))
        }
        Rvalue::Bitset { op, operands } => format!("bitset.{op:?}({})", operands.iter().map(operand_str).collect::<Vec<_>>().join(", ")),
        Rvalue::SliceAsBytes { slice, elem } => {
            format!("slice_as_bytes<{elem:?}>({})", operand_str(slice))
        }
        Rvalue::BytesRead { bytes, offset, be, .. } => {
            format!("bytes_read{}({}, {})", if *be { "_be" } else { "_le" }, operand_str(bytes), operand_str(offset))
        }
        Rvalue::BytesSet { bytes, offset, value, be, .. } => {
            format!("bytes_set{}({}, {}, {})", if *be { "_be" } else { "_le" }, operand_str(bytes), operand_str(offset), operand_str(value))
        }
        Rvalue::BytesFill { bytes, value, be, .. } => {
            format!("bytes_fill{}({}, {})", if *be { "_be" } else { "_le" }, operand_str(bytes), operand_str(value))
        }
        Rvalue::BytesCopyFrom { dst, src } => {
            format!("bytes_copy_from({}, {})", operand_str(dst), operand_str(src))
        }
        Rvalue::BufferPut { buffer, value, be, .. } => {
            format!("buffer_put{}({}, {})", if *be { "_be" } else { "_le" }, operand_str(buffer), operand_str(value))
        }
        Rvalue::BufferAppend { buffer, data } => format!("buffer_append({}, {})", operand_str(buffer), operand_str(data)),
        Rvalue::BufferAppendFilled { buffer, length, value } => format!(
            "buffer_append_filled({}, {}, {})",
            operand_str(buffer), operand_str(length), operand_str(value)
        ),
        Rvalue::ArrayBuilderNew { elem, region, capacity } => format!(
            "array_builder_new(elem={elem:?}, region={}, capacity={})",
            region.as_ref().map_or_else(|| "heap".to_string(), operand_str), operand_str(capacity)
        ),
        Rvalue::ArrayBuilderPush { builder, value, .. } => format!("array_builder_push({}, {})", operand_str(builder), operand_str(value)),
        Rvalue::ArrayBuilderPushStr { builder, value } => format!("array_builder_push_str({}, {})", operand_str(builder), operand_str(value)),
        Rvalue::ArrayBuilderAppend { builder, data } => format!("array_builder_append({}, {})", operand_str(builder), operand_str(data)),
        Rvalue::ArrayBuilderBuild { builder } => format!("array_builder_build({})", operand_str(builder)),
        Rvalue::FsWriteFile { path, data } => format!("fs_write_file({}, {})", operand_str(path), operand_str(data)),
        Rvalue::FsWriteFileBuilder { path, builder } => format!("fs_write_file_builder({}, {})", operand_str(path), operand_str(builder)),
        Rvalue::FsExists { path } => format!("fs_exists({})", operand_str(path)),
        Rvalue::FsRemove { path } => format!("fs_remove({})", operand_str(path)),
        Rvalue::ProcessLive { kind, args, out } => format!("process_live({kind:?}, {args:?}, {out:?})"),
        Rvalue::FsTree { kind, args, output } => format!("fs_tree({kind:?}, {args:?}, {output:?})"),
        Rvalue::FsCreateDir { path } => format!("fs_create_dir({path:?})"),
        Rvalue::FsIsDir { path, out } => format!("fs_is_dir({path:?}, {out:?})"),
        Rvalue::FsRemoveEmptyDir { path } => {
            format!("fs_remove_empty_dir({})", operand_str(path))
        }
        Rvalue::RenameNoReplace { source, destination } => {
            format!("fs_rename_no_replace({}, {})", operand_str(source), operand_str(destination))
        }
        Rvalue::FsReadDir { path, out } => format!("fs_read_dir({}, -> _{out})", operand_str(path)),
        Rvalue::DnsResolve { host, out } => format!("dns_resolve({}, -> _{out})", operand_str(host)),
        Rvalue::TcpConnect { host, port, timeout_ns, out } => {
            format!("tcp_connect({}, {}, timeout={}, -> _{out})", operand_str(host), operand_str(port), operand_str(timeout_ns))
        }
        Rvalue::ConnReader(c) => format!("conn_reader({})", operand_str(c)),
        Rvalue::ConnWriter(c) => format!("conn_writer({})", operand_str(c)),
        Rvalue::TcpReadTimeout { conn, ns } => format!("tcp_read_timeout({}, {})", operand_str(conn), operand_str(ns)),
        Rvalue::TcpWriteTimeout { conn, ns } => format!("tcp_write_timeout({}, {})", operand_str(conn), operand_str(ns)),
        Rvalue::TcpListen { host, port, out } => format!("tcp_listen({}, {}, -> _{out})", operand_str(host), operand_str(port)),
        Rvalue::UnixSocket { op, input, out } => format!("unix_{op:?}({}, -> _{out})", operand_str(input)),
        Rvalue::TcpAccept { listener, out } => format!("tcp_accept({}, -> _{out})", operand_str(listener)),
        Rvalue::UdpBind { host, port, out } => format!("udp_bind({}, {}, -> _{out})", operand_str(host), operand_str(port)),
        Rvalue::UdpSendTo { sock, data, host, port } => format!("udp_send_to({}, {}, {}, {})", operand_str(sock), operand_str(data), operand_str(host), operand_str(port)),
        Rvalue::SocketObserve { socket, buffer, out } => match buffer {
            Some(buf) => format!("udp_recv_datagram({}, {}, -> _{out})", operand_str(socket), operand_str(buf)),
            None => format!("socket_local_addr({}, -> _{out})", operand_str(socket)),
        },
        Rvalue::ProcessSpawn { cmd, args, out } => format!("process_spawn({}, {}, -> _{out})", operand_str(cmd), operand_str(args)),
        Rvalue::ChildWait { child, out } => format!("child_wait({}, out s{out})", operand_str(child)),
        Rvalue::ChildKill { child, sig } => format!("child_kill({}, {})", operand_str(child), operand_str(sig)),
        Rvalue::ProcessExec { cmd, args } => format!("process_exec({}, {})", operand_str(cmd), operand_str(args)),
        Rvalue::Command { cmd, args } => format!("command({}, {})", operand_str(cmd), operand_str(args)),
        Rvalue::CommandCwd { command, dir } => format!("command_cwd({}, {})", operand_str(command), operand_str(dir)),
        Rvalue::CommandTimeout { command, ns } => format!("command_timeout({}, {})", operand_str(command), operand_str(ns)),
        Rvalue::CommandMaxCapture { command, limit } => format!("command_max_capture({}, {})", operand_str(command), operand_str(limit)),
        Rvalue::CommandEnv { command, name, value } => format!("command_env({}, {}, {})", operand_str(command), operand_str(name), operand_str(value)),
        Rvalue::CommandEnvClear { command } => format!("command_env_clear({})", operand_str(command)),
        Rvalue::CommandRun { command, out } => format!("command_run({}, -> _{out})", operand_str(command)),
        Rvalue::CommandRunBytes { command, out } => format!("command_run_bytes({}, -> _{out})", operand_str(command)),

        Rvalue::RunOutputView { out, err } => {
            format!("run_output_{}({})", if *err { "stderr" } else { "stdout" }, operand_str(out))
        }

        Rvalue::RunBytesView { out, err } => {
            format!("run_bytes_{}({})", if *err { "stderr" } else { "stdout" }, operand_str(out))
        }
        Rvalue::FsReadFileView { path, arena, out } => {
            format!("fs_read_file_view({}, {}, -> _{out})", operand_str(path), operand_str(arena))
        }
        Rvalue::FsReadBytesView { path, arena, out } => {
            format!("fs_read_bytes_view({}, {}, -> _{out})", operand_str(path), operand_str(arena))
        }
        Rvalue::MakeError { enum_id, tag, code } => {
            format!("make_error(enum#{enum_id}, tag={}, code={})", operand_str(tag), operand_str(code))
        }
        Rvalue::StrSplit { source, separator } => format!("str_split({}, {})", operand_str(source), operand_str(separator)),
        Rvalue::PathJoin { a, b } => format!("path_join({}, {})", operand_str(a), operand_str(b)),
        Rvalue::PathComponent { kind, path } => format!("path_{kind:?}({})", operand_str(path)),
        Rvalue::PathNormalize { path } => format!("path_normalize({})", operand_str(path)),
        Rvalue::EnvGet { name, out } => format!("env_get({}, -> _{out})", operand_str(name)),
        Rvalue::EnvSet { name, value } => format!("env_set({}, {})", operand_str(name), operand_str(value)),
        Rvalue::TimeFormat { kind, ns, out } => format!("time_format({kind:?}, {}, s{out})", operand_str(ns)),
        Rvalue::UnicodeNfc { input, out } => format!("unicode_nfc({}, s{out})", operand_str(input)),
        Rvalue::TimeParse { kind, input, out } => format!("time_parse({kind:?}, {}, s{out})", operand_str(input)),
        Rvalue::TimeNow => "time_now()".to_string(),
        Rvalue::OsMemory { available, out } => format!("os_memory(available={available}, {out:?})"),
        Rvalue::OsIdentity { out } => format!("os_identity({out:?})"),
        Rvalue::OsHost { out } => format!("os_host({out:?})"),
        Rvalue::ProcessCpuCount => "process_cpu_count()".to_string(),
        Rvalue::TimeInstant => "time_instant()".to_string(),
        Rvalue::TimeSleep { ns } => format!("time_sleep({})", operand_str(ns)),
        Rvalue::EncodingEncode { kind, data } => format!("encode_{kind:?}({})", operand_str(data)),
        Rvalue::EncodingDecode { kind, input, out } => format!("decode_{kind:?}({}, -> _{out})", operand_str(input)),
        Rvalue::CompressCompress { kind, data, level, dictionary, out } => {
            let suffix = dictionary.as_ref().map(|d| format!(", {}", operand_str(d))).unwrap_or_default();
            format!("compress_{kind:?}({}, {}{suffix}, -> _{out})", operand_str(data), operand_str(level))
        }
        Rvalue::CompressDecompress { kind, data, max_bytes, dictionary, out } => {
            let suffix = dictionary.as_ref().map(|d| format!(", {}", operand_str(d))).unwrap_or_default();
            format!("decompress_{kind:?}({}, {}{suffix}, -> _{out})", operand_str(data), operand_str(max_bytes))
        }
        Rvalue::Utf8Valid { data } => format!("utf8_valid({})", operand_str(data)),
        Rvalue::CryptoCtEqual { a, b } => format!("crypto_ct_equal({}, {})", operand_str(a), operand_str(b)),
        Rvalue::CryptoRandom { out } => format!("crypto_random({})", operand_str(out)),
        Rvalue::CryptoDigestNew => "crypto_digest_new()".to_string(),
        Rvalue::CryptoDigestUpdate { digest, data } => format!("crypto_digest_update({}, {})", operand_str(digest), operand_str(data)),
        Rvalue::CryptoDigestFinish(digest) => format!("crypto_digest_finish({})", operand_str(digest)),
        Rvalue::CryptoHash { algo, data } => {
            let name = match algo {
                align_sema::hir::HashAlgo::Sha256 => "sha256",
                align_sema::hir::HashAlgo::Sha512 => "sha512",
                align_sema::hir::HashAlgo::Blake3 => "blake3",
                align_sema::hir::HashAlgo::Sha1 => "sha1",
            };
            format!("crypto_{name}({})", operand_str(data))
        }
        Rvalue::CryptoHmac { key, data } => {
            format!("crypto_hmac_sha256({}, {})", operand_str(key), operand_str(data))
        }
        Rvalue::CryptoHkdf { salt, ikm, info, len, out } => format!(
            "crypto_hkdf_sha256({}, {}, {}, {}, -> _{out})",
            operand_str(salt),
            operand_str(ikm),
            operand_str(info),
            operand_str(len)
        ),
        Rvalue::CryptoAead { cipher, dir, key, nonce, input, aad, out } => {
            use align_sema::hir::{AeadCipher, AeadDir};
            let name = match (cipher, dir) {
                (AeadCipher::Aes256Gcm, AeadDir::Seal) => "aes_gcm_seal",
                (AeadCipher::Aes256Gcm, AeadDir::Open) => "aes_gcm_open",
                (AeadCipher::ChaCha20Poly1305, AeadDir::Seal) => "chacha20_poly1305_seal",
                (AeadCipher::ChaCha20Poly1305, AeadDir::Open) => "chacha20_poly1305_open",
            };
            format!(
                "crypto_{name}({}, {}, {}, {}, -> _{out})",
                operand_str(key),
                operand_str(nonce),
                operand_str(input),
                operand_str(aad)
            )
        }
        Rvalue::CryptoArgon2(a) => format!(
            "crypto_argon2id({}, {}, m={}, t={}, p={}, len={}, -> _{})",
            operand_str(&a.password),
            operand_str(&a.salt),
            operand_str(&a.m_cost),
            operand_str(&a.t_cost),
            operand_str(&a.parallelism),
            operand_str(&a.len),
            a.out
        ),
        Rvalue::CryptoPrivateKeyFromPem { algorithm, pem, out } =>
            format!("crypto_{algorithm:?}_private_key_from_pem({}, -> _{out})", operand_str(pem)),
        Rvalue::CryptoPublicKeyFromPem { algorithm, pem, out } =>
            format!("crypto_{algorithm:?}_public_key_from_pem({}, -> _{out})", operand_str(pem)),
        Rvalue::CryptoPublicKeyFromJwk(a) => format!(
            "crypto_{:?}_public_key_from_jwk({}, {}, -> _{})",
            a.algorithm,
            operand_str(&a.first),
            a.second.as_ref().map_or("<absent>".to_string(), operand_str),
            a.out
        ),
        Rvalue::CryptoSign { algorithm, key, message, out } => format!(
            "crypto_{algorithm:?}_sign({}, {}, -> _{out})",
            operand_str(key),
            operand_str(message)
        ),
        Rvalue::CryptoVerify(a) => format!(
            "crypto_{:?}_verify({}, {}, {}, -> _{})",
            a.algorithm,
            operand_str(&a.key),
            operand_str(&a.message),
            operand_str(&a.signature),
            a.out
        ),
        Rvalue::RandSeed { seed: Some(s), out } => format!("rng_seed_with({}, -> _{out})", operand_str(s)),
        Rvalue::RandSeed { seed: None, out } => format!("rng_seed_os(-> _{out})"),
        Rvalue::RandNext { rng } => format!("rng_next(_{rng})"),
        Rvalue::RandRange { rng, lo, hi } => format!("rng_range(_{rng}, {}, {})", operand_str(lo), operand_str(hi)),
        Rvalue::RandShuffle { rng, xs, .. } => format!("rng_shuffle(_{rng}, {})", operand_str(xs)),
        Rvalue::RandSample { rng, xs, k, .. } => format!("rng_sample(_{rng}, {}, {})", operand_str(xs), operand_str(k)),
        Rvalue::RegexCompile { pattern, out } => format!("regex_compile({}, -> _{out})", operand_str(pattern)),
        Rvalue::RegexIsMatch { regex, text } => {
            format!("regex_is_match({}, {})", operand_str(regex), operand_str(text))
        }
        Rvalue::RegexFind { regex, text, start, out } => format!(
            "regex_find({}, {}, {}, -> _{out})",
            operand_str(regex),
            operand_str(text),
            operand_str(start)
        ),
        Rvalue::RegexFindAll { regex, text, out } => {
            format!("regex_find_all({}, {}, -> _{out})", operand_str(regex), operand_str(text))
        }
        Rvalue::RegexSplit { regex, text, out } => {
            format!("regex_split({}, {}, -> _{out})", operand_str(regex), operand_str(text))
        }
        Rvalue::RegexReplace { regex, text, repl, all } => format!(
            "regex_replace{}({}, {}, {})",
            if *all { "_all" } else { "" },
            operand_str(regex),
            operand_str(text),
            operand_str(repl)
        ),
        Rvalue::RegexCaptures { regex, text, out } => {
            format!("regex_captures({}, {}, -> _{out})", operand_str(regex), operand_str(text))
        }
        Rvalue::RegexGroupCount { regex } => format!("regex_group_count({})", operand_str(regex)),
        Rvalue::RegexGroupIndex { regex, name } => {
            format!("regex_group_index({}, {})", operand_str(regex), operand_str(name))
        }
        Rvalue::CapturesGroup { caps, index, out } => {
            format!("captures_group({}, {}, -> _{out})", operand_str(caps), operand_str(index))
        }
        Rvalue::CliCommand { name } => format!("cli_command({})", operand_str(name)),
        Rvalue::CliFlag { cmd, kind, name, default } => match default {
            Some(d) => format!("cli_flag_{kind:?}({}, {}, {})", operand_str(cmd), operand_str(name), operand_str(d)),
            None => format!("cli_flag_{kind:?}({}, {})", operand_str(cmd), operand_str(name)),
        },
        Rvalue::CliParse { cmd, args, out } => format!("cli_parse({}, {}, -> _{out})", operand_str(cmd), operand_str(args)),
        Rvalue::CliGetBool { parsed, name } => format!("cli_get_bool({}, {})", operand_str(parsed), operand_str(name)),
        Rvalue::CliGetI64 { parsed, name } => format!("cli_get_i64({}, {})", operand_str(parsed), operand_str(name)),
        Rvalue::CliGetF64 { parsed, name } => format!("cli_get_f64({}, {})", operand_str(parsed), operand_str(name)),
        Rvalue::CliOccurrences { parsed, name } => format!("cli_occurrences({}, {})", operand_str(parsed), operand_str(name)),
        Rvalue::CliGetStr { parsed, name } => format!("cli_get_str({}, {})", operand_str(parsed), operand_str(name)),
        Rvalue::CliUsage { cmd } => format!("cli_usage({})", operand_str(cmd)),
        Rvalue::HttpRequest { method, url } => format!(
            "http_request({}, {})",
            operand_str(method),
            operand_str(url)
        ),
        Rvalue::HttpHeader { req, name, value } => format!(
            "http_header({}, {}, {})",
            operand_str(req),
            operand_str(name),
            operand_str(value)
        ),
        Rvalue::HttpBody { req, data } => {
            format!("http_body({}, {})", operand_str(req), operand_str(data))
        }
        Rvalue::HttpRequestTimeout { req, ns } => format!(
            "http_request_timeout({}, {})",
            operand_str(req),
            operand_str(ns)
        ),
        Rvalue::HttpRequestMaxResponseBodyBytes { req, limit } => {
            format!(
                "http_request_max_response_body_bytes({}, {})",
                operand_str(req),
                operand_str(limit)
            )
        }
        Rvalue::HttpClientTimeout { client, ns } => format!(
            "http_client_timeout({}, {})",
            operand_str(client),
            operand_str(ns)
        ),
        Rvalue::HttpClientMaxResponseBodyBytes { client, limit } => {
            format!(
                "http_client_max_response_body_bytes({}, {})",
                operand_str(client),
                operand_str(limit)
            )
        }
        Rvalue::HttpParse { data, out } => format!("http_parse({}, -> _{out})", operand_str(data)),
        Rvalue::HttpRespStatus { resp } => format!("http_resp_status({})", operand_str(resp)),
        Rvalue::HttpRespHeader { resp, name, out } => format!("http_resp_header({}, {}, -> _{out})", operand_str(resp), operand_str(name)),
        Rvalue::HttpRespBody { resp } => format!("http_resp_body({})", operand_str(resp)),
        Rvalue::HttpClient => "http_client()".to_string(),
        Rvalue::HttpClientGet { client, url, out } => format!("http_client_get({}, {}, -> _{out})", operand_str(client), operand_str(url)),
        Rvalue::HttpClientPost { client, url, body, out } => {
            format!("http_client_post({}, {}, {}, -> _{out})", operand_str(client), operand_str(url), operand_str(body))
        }
        Rvalue::HttpClientRequest { client, req, out, op } => {
            let name = match op {
                hir::HttpRequestOp::Request => "http_client_request",
                hir::HttpRequestOp::RequestHttp2 => "http_client_request_http2",
                hir::HttpRequestOp::OpenHttp2 => "http2_open",
                hir::HttpRequestOp::SubmitHttp2 => "http2_submit",
            };
            format!("{name}({}, {}, -> _{out})", operand_str(client), operand_str(req))
        }
        Rvalue::HttpClientRequestStream { client, req, out } => format!("http_client_request_stream({}, {}, -> _{out})", operand_str(client), operand_str(req)),
        Rvalue::HttpReadStreamStatus { stream, info } => {
            let name = match info {
                hir::HttpStreamInfo::Status => "http_read_stream_status",
                hir::HttpStreamInfo::Http2Status => "http2_status",
                hir::HttpStreamInfo::Http2Ended => "http2_ended",
            };
            format!("{name}({})", operand_str(stream))
        }
        Rvalue::HttpReadStreamHeader { stream, name, out, http2 } => {
            let op = if *http2 { "http2_header" } else { "http_read_stream_header" };
            format!("{op}({}, {}, -> _{out})", operand_str(stream), operand_str(name))
        }
        Rvalue::HttpReadStreamRead { stream, buffer, out, http2 } => {
            let op = if *http2 { "http2_next" } else { "http_read_stream_read" };
            format!("{op}({}, {}, -> _{out})", operand_str(stream), operand_str(buffer))
        }
        Rvalue::HttpReadStreamSse { stream } => {
            format!("http_read_stream_sse({})", operand_str(stream))
        }
        Rvalue::HttpSseStreamLastEventId { stream } => {
            format!("http_sse_stream_last_event_id({})", operand_str(stream))
        }
        Rvalue::HttpSseStreamRetryMs { stream } => {
            format!("http_sse_stream_retry_ms({})", operand_str(stream))
        }
        Rvalue::HttpSseStreamNext {
            stream,
            buffer,
            present,
            retry_present,
            retry_ms,
            event,
            data,
            last_event_id,
        } => format!(
            "http_sse_stream_next({}, {}, -> _{present}, _{retry_present}, _{retry_ms}, _{event}, _{data}, _{last_event_id})",
            operand_str(stream),
            operand_str(buffer),
        ),
        Rvalue::HttpTlsClient { views, resume, out } => format!("http_tls_client({}, {} -> _{out})", views.iter().map(operand_str).collect::<Vec<_>>().join(", "), operand_str(resume)),
        Rvalue::HttpGetMany { client, urls, max_concurrency, out } => format!(
            "http_get_many({}, {}, {}, -> _{out})",
            operand_str(client),
            operand_str(urls),
            operand_str(max_concurrency)
        ),
        Rvalue::HttpServe { host, port, out, shared } => format!(
            "{}({}, {}, -> _{out})",
            if *shared { "http_serve_shared" } else { "http_serve" },
            operand_str(host),
            operand_str(port)
        ),
        Rvalue::HttpAccept { server, out } => format!("http_accept({}, -> _{out})", operand_str(server)),
        Rvalue::HttpServerMaxRequestBodyBytes { server, limit } => format!("http_server_max_request_body_bytes({}, {})", operand_str(server), operand_str(limit)),
        Rvalue::HttpCtxMethod { ctx } => format!("http_ctx_method({})", operand_str(ctx)),
        Rvalue::HttpCtxPath { ctx } => format!("http_ctx_path({})", operand_str(ctx)),
        Rvalue::HttpCtxHeader { ctx, name, out } => format!("http_ctx_header({}, {}, -> _{out})", operand_str(ctx), operand_str(name)),
        Rvalue::HttpHeadersCount { headers, name } => format!("http_headers_count({}, {})", operand_str(headers), operand_str(name)),
        Rvalue::HttpHeadersTokensValid { headers, name } => format!("http_headers_tokens_valid({}, {})", operand_str(headers), operand_str(name)),
        Rvalue::HttpHeadersContainsToken { headers, name, token, exact } => format!(
            "http_headers_{}({}, {}, {})",
            if *exact { "contains_token_exact" } else { "contains_token" },
            operand_str(headers),
            operand_str(name),
            operand_str(token),
        ),
        Rvalue::HttpCtxPeerEof { ctx, out } => format!("http_ctx_peer_eof({}, @{})", operand_str(ctx), out),
        Rvalue::HttpCtxUpgradeReady { ctx } => format!("http_ctx_upgrade_ready({})", operand_str(ctx)),
        Rvalue::HttpCtxBody { ctx } => format!("http_ctx_body({})", operand_str(ctx)),
        Rvalue::HttpResponseBuilder { status } => format!("http_response({})", operand_str(status)),
        Rvalue::HttpRbHeader { rb, name, value } => format!("http_rb_header({}, {}, {})", operand_str(rb), operand_str(name), operand_str(value)),
        Rvalue::HttpRbBody { rb, data } => format!("http_rb_body({}, {})", operand_str(rb), operand_str(data)),
        Rvalue::HttpRespondTimeoutNs { ctx, rb, timeout_ns } => format!("http_respond_timeout_ns({}, {}, {})", operand_str(ctx), operand_str(rb), operand_str(timeout_ns)),
        Rvalue::HttpRespond { ctx, rb } => format!("http_respond({}, {})", operand_str(ctx), operand_str(rb)),
        Rvalue::HttpRespondStream { ctx, rb, out } => format!("http_respond_stream({}, {}, -> _{out})", operand_str(ctx), operand_str(rb)),
        Rvalue::HttpRespondUpgrade { ctx, rb, out } => format!("http_respond_upgrade({}, {}, -> _{out})", operand_str(ctx), operand_str(rb)),
        Rvalue::HttpUpgradeReadExact { upgrade, out, count } => format!("http_upgrade_read_exact({}, {}, {})", operand_str(upgrade), operand_str(out), operand_str(count)),
        Rvalue::HttpUpgradeWrite { upgrade, data } => format!("http_upgrade_write({}, {})", operand_str(upgrade), operand_str(data)),
        Rvalue::HttpUpgradeDeadline { upgrade, timeout_ns } => format!("http_upgrade_deadline({}, {})", operand_str(upgrade), operand_str(timeout_ns)),
        Rvalue::HttpStreamWriteTimeoutNs { stream, timeout_ns } => format!("http_stream_write_timeout_ns({}, {})", operand_str(stream), operand_str(timeout_ns)),
        Rvalue::HttpServerAcceptTimeoutNs { server, timeout_ns } => format!("http_server_accept_timeout_ns({}, {})", operand_str(server), operand_str(timeout_ns)),
        Rvalue::HttpUpgradeShutdown { upgrade } => format!("http_upgrade_shutdown({})", operand_str(upgrade)),
        Rvalue::HttpStreamSend { stream, chunk, event } => {
            let f = if *event { "http_stream_send_event" } else { "http_stream_send" };
            format!("{f}({}, {})", operand_str(stream), operand_str(chunk))
        }
        Rvalue::HttpStreamFinish { stream } => format!("http_stream_finish({})", operand_str(stream)),
        Rvalue::HttpStreamReject { stream, rb } => format!("http_stream_reject({}, {})", operand_str(stream), operand_str(rb)),
        Rvalue::ResourceFromRaw { raw, resource, parent, abort_on_null } => format!(
            "resource_from_raw({}, resource#{resource}, parent={}, abort_on_null={abort_on_null})",
            operand_str(raw),
            parent.as_ref().map_or_else(|| "none".to_string(), operand_str)
        ),
        Rvalue::ResourceBorrow { owner, resource } => {
            format!("resource_borrow({}, resource#{resource})", operand_str(owner))
        }
        Rvalue::ResourceRaw { reference, resource } => {
            format!("resource_raw({}, resource#{resource})", operand_str(reference))
        }
        Rvalue::ResourceIntoRaw { owner, resource } => {
            format!("resource_into_raw({}, resource#{resource})", operand_str(owner))
        }
        Rvalue::ResourceViewFromRaw {
            owner,
            ptr,
            len,
            resource,
            view,
            allow_null_if_empty,
            check_nonnegative_len,
            check_alignment,
            check_utf8,
        } => format!(
            "resource_view_from_raw({}, {}, {}, resource#{resource}, {view:?}, empty_null={allow_null_if_empty}, nonnegative={check_nonnegative_len}, align={check_alignment}, utf8={check_utf8})",
            operand_str(owner),
            operand_str(ptr),
            operand_str(len),
        ),
    }
}

/// A field path (`[0, 2]`) rendered as a dotted suffix (`.0.2`) for a place display.
fn path_str(path: &[u32]) -> String {
    path.iter().map(|i| format!(".{i}")).collect::<String>()
}

/// Constant-array elements rendered value-exactly so the human-readable MIR does not hide a
/// semantic difference. The codegen cache hashes the complete structural [`Program`] instead.
/// Floats use `{:?}` (shortest round-trip, distinguishes 1.0 from 1.5 and -0.0 from 0.0).
fn const_elems_str(elems: &[crate::ConstElem]) -> String {
    let parts: Vec<String> = elems
        .iter()
        .map(|e| match e {
            crate::ConstElem::Int(v) => v.to_string(),
            crate::ConstElem::Float(v) => format!("{v:?}"),
            crate::ConstElem::Char(c) => format!("c{c}"),
            crate::ConstElem::Bool(b) => b.to_string(),
            crate::ConstElem::Str(s) => format!("{s:?}"),
        })
        .collect();
    format!("[{}]", parts.join(", "))
}

fn parallel_source_str(source: &ParallelSource) -> String {
    match source {
        ParallelSource::Materialized(source) => operand_str(source),
        ParallelSource::VirtualChunks { base, width, elem } => format!(
            "virtual_chunks(base={}, width={}, elem={})",
            operand_str(base),
            operand_str(width),
            ty_name(*elem)
        ),
    }
}

fn operand_str(op: &Operand) -> String {
    match op {
        Operand::Const(Const::Int(v, ty)) => format!("{v}_{}", ty_name(*ty)),
        Operand::Const(Const::Float(v, ty)) => format!("{v}_{}", ty_name(*ty)),
        Operand::Const(Const::Char(v)) => format!("'\\u{{{v:x}}}'"),
        Operand::Const(Const::Bool(v)) => v.to_string(),
        Operand::Const(Const::Unit) => "()".to_string(),
        Operand::Value(v) => format!("%{v}"),
        Operand::Arg(i) => format!("arg{i}"),
        Operand::BorrowedPlace(place) => {
            let suffix = place
                .path
                .iter()
                .map(|segment| match segment {
                    hir::BorrowedPathSegment::RootSlot => String::new(),
                    hir::BorrowedPathSegment::StructField(field) => format!(".{field}"),
                    hir::BorrowedPathSegment::EnumPayload {
                        variant,
                        payload_ordinal,
                    } => format!(".variant{variant}.payload{payload_ordinal}"),
                    hir::BorrowedPathSegment::OptionSome => ".Some".to_string(),
                    hir::BorrowedPathSegment::ResultOk => ".Ok".to_string(),
                    hir::BorrowedPathSegment::ResultErr => ".Err".to_string(),
                })
                .collect::<String>();
            format!("borrow slot{}{}", place.slot, suffix)
        }
        Operand::BorrowedElementPlace(place) => format!(
            "borrow-element {}[{}] reservation #{}",
            operand_str(&Operand::BorrowedPlace(Box::new(place.base.clone()))),
            operand_str(&place.index),
            place.guard.reservation,
        ),
        Operand::BorrowedFixedElementPlace(place) => format!(
            "borrow-fixed-element ${}[{}].{}",
            place.base,
            place.index,
            place
                .path
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join("."),
        ),
        Operand::BorrowedCleanupArg(index) => format!("arg{index}.cleanup"),
    }
}

fn unop_str(op: UnOp) -> &'static str {
    match op {
        UnOp::Neg => "-",
        UnOp::Not => "!",
        UnOp::BitNot => "~",
    }
}

fn binop_str(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Rem => "%",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
        BinOp::BitAnd => "&",
        BinOp::BitOr => "|",
        BinOp::BitXor => "^",
        BinOp::Shl => "<<",
        BinOp::Shr => ">>",
    }
}
