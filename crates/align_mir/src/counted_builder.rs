//! Direct collection and bulk appends for loops with one push per passing index.
//! See Plans 287, 323, 324, 338, 339, 344, 345, 347, 363, 367 and 374. Recognition is read-only. No partial lowering on a near match.

use super::*;
use hir::{ExprKind as E, Stmt as S};

enum Count<'a> {
    LoopLimit(&'a hir::Expr),
    ExplicitCapacity(&'a hir::Expr),
    CopyFrom(&'a hir::Expr),
}

struct Factory<'a> {
    count: Count<'a>,
    index: Slot,
    value: &'a hir::Expr,
    finish: Span,
}

fn local(e: &hir::Expr, slot: Slot, ty: Ty) -> bool {
    e.ty == ty && matches!(e.kind, E::Local(id) if id == slot)
}

fn int(e: &hir::Expr, value: i128) -> bool {
    e.ty == i64_ty() && matches!(e.kind, E::Int(x) if x == value)
}

fn immediate(f: &hir::Fn, e: &hir::Expr) -> bool {
    match (&e.kind, e.ty) {
        (E::Int(_), Ty::Int(_)) | (E::Float(_), Ty::Float(_)) | (E::Char(_), Ty::Char) => true,
        (E::Local(slot), ty) if f.params.contains(slot) => f.locals.get(*slot as usize).is_some_and(|l| l.ty == ty),
        _ => false,
    }
}

// Only the value may wrap. The capacity, bound and step retain their
// original proofs. Lower the expression normally inside the guarded body.
fn fill_value(f: &hir::Fn, value: &hir::Expr, index: Slot) -> bool {
    match &value.kind {
        E::Unary { op: UnOp::Neg, expr } if value.ty == expr.ty => matches!(
            (&expr.kind, expr.ty),
            (E::Int(_), Ty::Int(align_sema::IntTy { signed: true, .. })) | (E::Float(_), Ty::Float(_))
        ),
        E::Binary {
            op: BinOp::Add,
            lhs,
            rhs,
            ..
        } if value.ty == i64_ty() && lhs.ty == value.ty && rhs.ty == value.ty => {
            (local(lhs, index, value.ty) && immediate(f, rhs))
                || (local(rhs, index, value.ty) && immediate(f, lhs))
        }
        E::Bool(_) => value.ty == Ty::Bool,
        _ => immediate(f, value) || local(value, index, i64_ty()),
    }
}

// Keep the original checked read and cast inside the loop. Unlike an
// entire-view copy, the requested count need not fit the input.
fn widens_bytes(f: &hir::Fn, value: &hir::Expr, index: Slot, bound: &hir::Expr) -> bool {
    use align_ast::ParamMode::{Borrow, ByValue};
    let E::Cast(read) = &value.kind else {
        return false;
    };
    let E::BytesRead { bytes, offset, .. } = &read.kind else {
        return false;
    };
    let E::Binary {
        op: BinOp::Add,
        lhs,
        rhs,
        ..
    } = &offset.kind
    else {
        return false;
    };
    let (start, at) = if local(lhs, index, i64_ty()) { (rhs, lhs) } else { (lhs, rhs) };
    let (E::Local(source), E::Local(base), E::Local(count)) = (&bytes.kind, &start.kind, &bound.kind) else {
        return false;
    };
    let byte = IntTy { bits: 8, signed: false };
    let param = |slot: Slot, mode, ty| {
        f.params.iter().zip(&f.param_modes).any(|(&id, &m)| id == slot && m == mode)
            && usize::try_from(slot)
                .ok()
                .and_then(|i| f.locals.get(i))
                .is_some_and(|l| l.is_param && l.ty == ty)
    };
    matches!(value.ty, Ty::Int(IntTy { bits: 16 | 32 | 64, .. }))
        && read.ty == Ty::Int(byte)
        && bytes.ty == Ty::Slice(Scalar::Int(byte))
        && offset.ty == i64_ty()
        && start.ty == i64_ty()
        && local(at, index, i64_ty())
        && base != count
        && f.params.len() == 3
        && param(*source, Borrow, bytes.ty)
        && param(*base, ByValue, start.ty)
        && param(*count, ByValue, bound.ty)
}

struct PushLoop<'a> {
    guard: BinOp,
    bound: &'a hir::Expr,
    receiver: &'a hir::Expr,
    value: &'a hir::Expr,
}

fn push_loop(repeat: &hir::Expr, index: Slot) -> Option<PushLoop<'_>> {
    let E::Loop {
        body, diverges: false, ..
    } = &repeat.kind
    else {
        return None;
    };
    let [
        S::Expr(test),
        S::Expr(push),
        S::Assign {
            local: updated,
            value: step,
            ..
        },
    ] = body.stmts.as_slice()
    else {
        return None;
    };
    let E::If { cond, then, els } = &test.kind else {
        return None;
    };
    let E::Binary {
        op: guard @ (BinOp::Ge | BinOp::Eq),
        lhs: at,
        rhs: bound,
        ..
    } = &cond.kind
    else {
        return None;
    };
    let E::ArrayBuilderPush {
        builder: receiver,
        value,
        moves_value: false,
    } = &push.kind
    else {
        return None;
    };
    let E::Binary {
        op: BinOp::Add,
        lhs,
        rhs,
        ..
    } = &step.kind
    else {
        return None;
    };
    if body.value.is_some()
        || !matches!(
            then.stmts.as_slice(),
            [S::Break {
                value: None,
                accepted: true
            }]
        )
        || then.value.is_some()
        || !els.stmts.is_empty()
        || els.value.is_some()
        || !local(at, index, i64_ty())
        || bound.ty != i64_ty()
        || *updated != index
        || !local(lhs, index, i64_ty())
        || !int(rhs, 1)
    {
        return None;
    }
    Some(PushLoop { guard: *guard, bound, receiver, value })
}

fn index_init(first: &S) -> Option<(Slot, &hir::Expr)> {
    Some(match first {
        S::Let { local, init } => (*local, init),
        S::Assign { local, value, drop_old, drop_new } if !drop_old.get() && !drop_new.get() => (*local, value),
        _ => return None,
    })
}

fn can_append(element: Scalar) -> bool {
    // Indexed boolean loads normalize the payload. A raw byte copy would skip that.
    matches!(element,
        Scalar::Int(IntTy { bits: 8 | 16 | 32 | 64, .. })
        | Scalar::Float(align_sema::FloatTy { bits: 32 | 64 })
        | Scalar::Char
    )
}

// A complete immutable slice can feed the existing A73 append even when
// the caller owns the builder. The checked loop moves no owners and the
// builder cannot expose a view of its unfinished storage.
pub(super) fn lower_append(b: &mut Builder, f: &hir::Fn, stmts: &[S]) -> Option<usize> {
    let [first, S::Expr(repeat), ..] = stmts else { return None };
    let (index, start) = index_init(first)?;
    if !int(start, 0) || repeat.ty != Ty::Unit || !matches!(repeat.kind, E::Loop { .. }) {
        return None;
    }
    let PushLoop { receiver, value, bound, .. } = push_loop(repeat, index)?;
    let (E::Local(output), E::Len(source), E::Index { recv, index: at }) =
        (&receiver.kind, &bound.kind, &value.kind)
    else {
        return None;
    };
    let (E::Local(input), Ty::Slice(element)) = (&source.kind, source.ty) else { return None };
    if !can_append(element) || receiver.ty != Ty::ArrayBuilder(element)
        || value.ty != align_sema::scalar_to_ty(element)
        || !local(recv, *input, source.ty)
        || !local(at, index, i64_ty())
    {
        return None;
    }
    let binding = |slot| f.locals.get(usize::try_from(slot).ok()?);
    let mode = |slot| f.params.iter().zip(&f.param_modes).find_map(|(&id, &m)| (id == slot).then_some(m));
    let i = binding(index)?;
    let src = binding(*input)?;
    let dst = binding(*output)?;
    if i.ty != i64_ty() || i.is_param || !i.is_mut
        || src.ty != source.ty || src.is_mut
        || (src.is_param && mode(*input) != Some(align_ast::ParamMode::ByValue))
        || dst.ty != receiver.ty || !dst.is_mut
        || (dst.is_param && mode(*output) != Some(align_ast::ParamMode::BorrowMut))
    {
        return None;
    }

    lower_stmt(b, first, None);
    b.set_span(repeat.span);
    let builder = lower_local(b, *output, receiver.ty);
    let data = lower_local(b, *input, source.ty);
    let len = b.fresh_value(i64_ty());
    b.push(Stmt::Let(len, Rvalue::SliceLen(data.clone())));
    let unit = b.fresh_value(Ty::Unit);
    b.push(Stmt::Let(unit, Rvalue::ArrayBuilderAppend { builder, data }));
    b.push(Stmt::Store(index, Operand::Value(len)));
    Some(2)
}

// A direct dynamic array can supply the prefix of a new builder. Validate
// the requested extent after construction. Preserve the scalar loop on
// failure, including its indexed diagnostic and all earlier pushes.
pub(super) fn lower_prefix(
    b: &mut Builder,
    block: &hir::Block,
    stmts: &[S],
    declarations: &mut Option<std::collections::HashSet<Slot>>,
) -> Option<usize> {
    let [new @ S::Let { local: output, init }, first, fallback @ S::Expr(repeat), ..] = stmts else {
        return None;
    };
    let E::ArrayBuilderNew {
        elem: align_sema::ArrayBuilderElem::Scalar(element),
        region: None,
        capacity,
    } = &init.kind else {
        return None;
    };
    let E::Local(limit) = capacity.kind else { return None };
    let (index, start) = index_init(first)?;
    if index == limit || !int(start, 0) || repeat.ty != Ty::Unit || capacity.ty != i64_ty() {
        return None;
    }
    let PushLoop { receiver, value, bound, .. } = push_loop(repeat, index)?;
    let E::Index { recv, index: at } = &value.kind else { return None };
    let E::Local(input) = recv.kind else { return None };
    let builder_ty = Ty::ArrayBuilder(*element);
    if !can_append(*element)
        || init.ty != builder_ty
        || !local(receiver, *output, builder_ty)
        || !local(bound, limit, i64_ty())
        || !local(at, index, i64_ty())
        || recv.ty != Ty::DynArray(*element)
        || value.ty != align_sema::scalar_to_ty(*element)
        || [input, limit, index].iter().any(|slot| b.borrowed_bindings.contains_key(slot))
    {
        return None;
    }
    // Checked HIR admits assignments only after declaration. Build the
    // block's set once, and only for an otherwise eligible reset.
    if matches!(first, S::Assign { .. })
        && !declarations.get_or_insert_with(|| block.stmts.iter().filter_map(|s| {
            if let S::Let { local, .. } = s { Some(*local) } else { None }
        }).collect()).contains(&index)
    {
        return None;
    }

    lower_stmt(b, new, None);
    lower_stmt(b, first, None);
    b.set_span(repeat.span);
    let count = lower_local(b, limit, i64_ty());
    let array = lower_borrowed_owned(b, recv);
    let base = lower_view_retype(b, array, Ty::Slice(*element));
    let len = b.fresh_value(i64_ty());
    b.push(Stmt::Let(len, Rvalue::SliceLen(base.clone())));
    lower_guarded_copy(b, index, count.clone(), 0, Operand::Value(len), fallback, |b| {
        b.set_span(value.span);
        let data = b.fresh_value(Ty::Slice(*element));
        b.push(Stmt::Let(data, Rvalue::SubSlice {
            base, start: Operand::Const(Const::Int(0, i64_ty())), len: count, elem: value.ty,
        }));
        let builder = lower_local(b, *output, builder_ty);
        let unit = b.fresh_value(Ty::Unit);
        b.push(Stmt::Let(unit, Rvalue::ArrayBuilderAppend { builder, data: Operand::Value(data) }));
    });
    Some(3)
}

fn recognize(f: &hir::Fn) -> Option<Factory<'_>> {
    let Ty::DynArray(
        element @ (Scalar::Int(align_sema::IntTy {
            bits: 8 | 16 | 32 | 64, ..
        })
        | Scalar::Float(align_sema::FloatTy { bits: 32 | 64 })
        | Scalar::Char
        | Scalar::Bool),
    ) = f.ret
    else {
        return None;
    };
    let (prefix, finish) = match (&f.body.stmts[..], f.body.value.as_deref()) {
        ([prefix @ .., S::Return(Some(finish))], None) => (prefix, finish),
        (prefix, Some(finish)) => (prefix, finish),
        _ => return None,
    };
    let [
        S::Let { local: builder, init },
        S::Let {
            local: index,
            init: start,
        },
        S::Expr(repeat),
    ] = prefix
    else {
        return None;
    };
    let E::ArrayBuilderNew {
        elem: align_sema::ArrayBuilderElem::Scalar(elem),
        region: None,
        capacity,
    } = &init.kind
    else {
        return None;
    };
    let E::ArrayBuilderBuild(result) = &finish.kind else {
        return None;
    };
    let builder_ty = Ty::ArrayBuilder(element);
    if !matches!(
        f.origin,
        hir::FnOrigin::Source { .. } | hir::FnOrigin::Monomorph | hir::FnOrigin::ImportedInline
    ) || f.return_cleanup != hir::ReturnCleanupAbi::DynamicBit
        || f.params.len() != f.param_modes.len()
        || f.locals.len() != f.params.len().checked_add(2)?
        || builder == index
        || f.params.contains(builder)
        || f.params.contains(index)
        || f.locals.get(*builder as usize)?.ty != builder_ty
        || f.locals.get(*index as usize)?.ty != i64_ty()
        || f.drop_locals != [*builder]
        || f.drop_individual_locals != [*builder]
        || *elem != element
        || init.ty != builder_ty
        || !int(start, 0)
        || !local(result, *builder, builder_ty)
        || finish.ty != f.ret
    {
        return None;
    }

    let PushLoop { receiver, value, guard, bound } = push_loop(repeat, *index)?;
    if !local(receiver, *builder, builder_ty) || value.ty != align_sema::scalar_to_ty(element) {
        return None;
    }
    let count = if let E::Len(source) = &bound.kind {
        // Keep boolean copies on the ordinary path. A fill only writes
        // canonical bytes and needs no assumptions about a source payload.
        if element == Scalar::Bool {
            return None;
        }
        // Copy one entire view. The same descriptor supplies the nonnegative
        // trip count and the indexed read, so both guards stop at its length.
        let ([id], [mode]) = (f.params.as_slice(), f.param_modes.as_slice()) else {
            return None;
        };
        let input = match mode {
            align_ast::ParamMode::Borrow => f.ret,
            align_ast::ParamMode::ByValue => Ty::Slice(element),
            _ => return None,
        };
        let E::Index { recv, index: offset } = &value.kind else {
            return None;
        };
        let param = f.locals.get(*id as usize)?;
        if !param.is_param
            || param.ty != input
            || !local(source, *id, input)
            || !local(recv, *id, input)
            || !local(offset, *index, i64_ty())
            || capacity.ty != i64_ty()
            || !(int(capacity, 0) || matches!(&capacity.kind, E::Len(xs) if local(xs, *id, input)))
        {
            return None;
        }
        Count::CopyFrom(source)
    } else if matches!(bound.kind, E::Local(id) if local(capacity, id, i64_ty()))
        && widens_bytes(f, value, *index, bound)
    {
        Count::ExplicitCapacity(capacity)
    } else {
        if f.param_modes.iter().any(|mode| *mode != align_ast::ParamMode::ByValue)
            || !f.params.iter().all(|id| {
                f.locals
                    .get(*id as usize)
                    .is_some_and(|l| l.is_param && matches!(l.ty, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char))
            })
            || !immediate(f, bound)
            || !fill_value(f, value, *index)
        {
            return None;
        }
        // Starting at zero and stepping by one, equality reaches the same
        // exit as >= only for a nonnegative bound. An identical explicit
        // capacity checks this before the first iteration, even for a parameter.
        let nonnegative = matches!(bound.kind, E::Int(n) if n >= 0);
        match bound.kind {
            E::Local(id) if local(capacity, id, i64_ty()) => Count::ExplicitCapacity(capacity),
            E::Int(n) if nonnegative && int(capacity, n) => Count::ExplicitCapacity(capacity),
            _ if int(capacity, 0) && (guard == BinOp::Ge || nonnegative) => Count::LoopLimit(bound),
            _ => return None,
        }
    };
    Some(Factory {
        count,
        index: *index,
        value,
        finish: finish.span,
    })
}

/// Allocate exactly count elements and store one per index from zero. The
/// caller supplies a nonnegative count or one the allocation must reject.
fn emit_fill(
    b: &mut Builder,
    index: Slot,
    count: &Operand,
    elem: Ty,
    span: Span,
    element: impl FnOnce(&mut Builder, Operand) -> Operand,
) -> Operand {
    // Use collect's checked, target-stride allocation and matching ownership ABI.
    let ptr = b.fresh_value(Ty::Box(scalar_of(elem)));
    b.push(Stmt::Let(ptr, Rvalue::HeapAllocBuf { count: count.clone(), elem }));
    b.push(Stmt::Store(index, index_const(0)));
    let header = b.new_block();
    let body = b.new_block();
    let end = b.new_block();
    b.terminate(Term::Goto(header));

    b.cur = header;
    let at = b.fresh_value(i64_ty());
    b.push(Stmt::Let(at, Rvalue::Load(index)));
    let done = b.fresh_value(Ty::Bool);
    b.push(Stmt::Let(done, Rvalue::Bin(BinOp::Ge, Operand::Value(at), count.clone())));
    b.terminate(Term::Branch(Operand::Value(done), end, body));

    // 0 <= at < count <= i64::MAX. The only back edge increments exactly once,
    // so the pointer is in bounds and the induction update cannot wrap.
    b.cur = body;
    b.set_span(span);
    let value = element(b, Operand::Value(at));
    b.push(Stmt::PtrStore(Operand::Value(ptr), Operand::Value(at), value));
    let next = b.fresh_value(i64_ty());
    b.push(Stmt::Let(next, Rvalue::Bin(BinOp::Add, Operand::Value(at), index_const(1))));
    b.push(Stmt::Store(index, Operand::Value(next)));
    b.terminate(Term::Goto(header));

    b.cur = end;
    Operand::Value(ptr)
}

// Positions of a direct dynamic array, built and bound without any other
// statement between. Nothing can observe or abandon the partial payload, so
// the builder is never created and its cleanup bit stays false. See Plan 374.
pub(super) fn lower_indices(b: &mut Builder, block: &hir::Block, stmts: &[S]) -> Option<usize> {
    let [
        S::Let { local: builder, init },
        S::Let { local: index, init: start },
        S::Expr(repeat),
        S::Let { local: output, init: finish },
        ..
    ] = stmts else {
        return None;
    };
    let E::ArrayBuilderNew {
        elem: align_sema::ArrayBuilderElem::Scalar(element),
        region: None,
        capacity,
    } = &init.kind else {
        return None;
    };
    let (E::Len(source), E::ArrayBuilderBuild(built)) = (&capacity.kind, &finish.kind) else { return None };
    let (E::Local(input), Ty::DynArray(_)) = (&source.kind, source.ty) else { return None };
    let builder_ty = Ty::ArrayBuilder(*element);
    let slot_is = |slot: Slot, ty| usize::try_from(slot).ok().and_then(|i| b.slots.get(i)) == Some(&ty);
    let owned = |slot: &Slot, e: &hir::Expr| {
        b.drop_locals.contains(slot)
            && b.drop_individual_locals.contains(slot)
            && b.drop_individual_exprs.get(&e.span) != Some(&false)
    };
    if align_sema::scalar_to_ty(*element) != i64_ty()
        || init.ty != builder_ty
        || capacity.ty != i64_ty()
        || !int(start, 0)
        || repeat.ty != Ty::Unit
        || finish.ty != Ty::DynArray(*element)
        || !local(built, *builder, builder_ty)
        || [builder, index, output].contains(&input)
        || builder == index || builder == output || index == output
        || !slot_is(*input, source.ty)
        || !slot_is(*builder, builder_ty)
        || !slot_is(*index, i64_ty())
        || !slot_is(*output, finish.ty)
        || b.borrowed_bindings.contains_key(input)
        || !owned(builder, init)
        || !owned(output, finish)
    {
        return None;
    }
    let PushLoop { receiver, value, bound, .. } = push_loop(repeat, *index)?;
    if !local(receiver, *builder, builder_ty)
        || !local(value, *index, i64_ty())
        || !matches!(&bound.kind, E::Len(xs) if local(xs, *input, source.ty))
        // A later assignment would become the slot's only constructor store.
        // The stack header proof reads one store as one declaration.
        || align_sema::body_events(block).into_iter().any(|event| matches!(event,
            align_sema::BodyEvent::StmtEnter(S::Assign { local, .. }) if local == builder))
    {
        return None;
    }

    b.set_span(capacity.span);
    let array = lower_borrowed_owned(b, source);
    let len = b.fresh_value(i64_ty());
    b.push(Stmt::Let(len, Rvalue::SliceLen(array)));
    let len = Operand::Value(len);
    let ptr = emit_fill(b, *index, &len, value.ty, value.span, |b, _| lower_expr(b, value));
    b.set_span(finish.span);
    bind_local(b, *output, Rvalue::MakeDynArray { ptr, len }, None);
    Some(4)
}

/// On entry only the ordinary parameter stores and cleared owner flags exist.
/// Leave the builder slot uninitialized and its flag false throughout.
pub(super) fn lower(b: &mut Builder, f: &hir::Fn) -> bool {
    let Some(Factory {
        count,
        index,
        value,
        finish,
    }) = recognize(f)
    else {
        return false;
    };
    // A negative loop limit yields no iterations, but a negative constructor
    // capacity must reach the checked allocation and fail before any store.
    let (count, source) = match count {
        Count::CopyFrom(source) => {
            b.set_span(source.span);
            let array = lower_borrowed_owned(b, source);
            let len = b.fresh_value(i64_ty());
            b.push(Stmt::Let(len, Rvalue::SliceLen(array.clone())));
            (Operand::Value(len), Some(array))
        }
        Count::ExplicitCapacity(capacity) => {
            b.set_span(capacity.span);
            (lower_expr(b, capacity), None)
        }
        Count::LoopLimit(bound) => {
            b.set_span(bound.span);
            let limit = lower_expr(b, bound);
            let positive = b.fresh_value(Ty::Bool);
            b.push(Stmt::Let(
                positive,
                Rvalue::Bin(BinOp::Gt, limit.clone(), index_const(0)),
            ));
            let count = b.fresh_value(i64_ty());
            b.push(Stmt::Let(
                count,
                Rvalue::Select {
                    cond: Operand::Value(positive),
                    a: limit,
                    b: index_const(0),
                },
            ));
            (Operand::Value(count), None)
        }
    };
    let ptr = emit_fill(b, index, &count, value.ty, value.span, |b, at| {
        if let Some(array) = source {
            // The same at < count test guards the borrowed load and the owned store.
            let loaded = b.fresh_value(value.ty);
            b.push(Stmt::Let(loaded, Rvalue::SliceIndex(array, at)));
            Operand::Value(loaded)
        } else {
            lower_expr(b, value)
        }
    });
    b.set_span(finish);
    let result = b.fresh_value(f.ret);
    b.push(Stmt::Let(
        result,
        Rvalue::MakeDynArray {
            ptr,
            len: count,
        },
    ));
    b.emit_exit_cleanup();
    b.terminate_return(
        Some(Operand::Value(result)),
        Some(Operand::Const(Const::Bool(true))),
        f.ret,
    );
    true
}
