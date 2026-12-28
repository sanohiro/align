//! Lower counted writes to a reserved buffer with indexed stores, packed words or a whole-slice append.
//! No source rewriting, unchecked access, owner substitution or ABI knowledge.
use super::*;
use hir::{ExprKind as E, Stmt as S};

// The extra fill and view calls can lose on one to three writes. Require
// at least four even at the widest scalar width. See Plan305.
const MIN_BATCH_BYTES: i64 = 32;
const BYTE: IntTy = IntTy {
    bits: 8,
    signed: false,
};
const BYTES: Ty = Ty::Slice(Scalar::Int(BYTE));

#[derive(Clone, Copy)]
pub(super) struct Cursor {
    pub owner: Slot,
    pub target: Target,
}

#[derive(Clone, Copy)]
pub(super) enum Target {
    Indexed { bytes: ValueId, offset: Slot },
    Packed { word: Slot, index: Slot, end: ValueId },
}

fn number(e: &hir::Expr) -> Option<i64> {
    match e.kind {
        E::Int(value) if e.ty == i64_ty() => i64::try_from(value).ok(),
        _ => None,
    }
}

// Recognize reservations such as item_count * stride. Never rely on
// wrapping, saturation or reassociation to establish a capacity.
fn positive_capacity(e: &hir::Expr, depth: u8) -> Option<i64> {
    if depth == 0 || e.ty != i64_ty() {
        return None;
    }
    if let E::Binary { op: BinOp::Mul, lhs, rhs, .. } = &e.kind {
        return positive_capacity(lhs, depth - 1)?.checked_mul(positive_capacity(rhs, depth - 1)?);
    }
    number(e).filter(|n| *n > 0)
}

fn reads(e: &hir::Expr, slot: Slot, ty: Ty) -> bool {
    e.ty == ty && matches!(e.kind, E::Local(id) if id == slot)
}

// Closed set: no statements in either branch, no exits, owner reads, aliases,
// captures, or calls. Abort edges from ordinary checked operations are retained.
fn scalar(e: &hir::Expr, depth: u8) -> bool {
    if depth == 0 || !matches!(e.ty, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char) {
        return false;
    }
    let child = |x: &hir::Expr| scalar(x, depth - 1);
    match &e.kind {
        E::Local(_) | E::Int(_) | E::Float(_) | E::Bool(_) | E::Char(_) => true,
        E::Cast(x) | E::Unary { expr: x, .. } => child(x),
        E::Binary { lhs, rhs, .. } => child(lhs) && child(rhs),
        E::MathOp { operands, .. } => operands.iter().all(child),
        E::BytesRead { bytes, offset, .. } => {
            bytes.ty == BYTES && matches!(bytes.kind, E::Local(_)) && child(offset)
        }
        E::If { cond, then, els } => {
            child(cond)
                && [then, els]
                    .iter()
                    .all(|arm| arm.stmts.is_empty() && arm.value.as_deref().is_some_and(child))
        }
        _ => false,
    }
}

fn counted_steps(index: Slot, repeat: &hir::Expr) -> Option<(&hir::Expr, &[S])> {
    let E::Loop {
        body,
        diverges: false,
        ..
    } = &repeat.kind
    else {
        return None;
    };
    let [S::Expr(test), steps @ .., S::Assign { local, value, .. }] = &body.stmts[..] else {
        return None;
    };
    let E::If { cond, then, els } = &test.kind else {
        return None;
    };
    let E::Binary {
        op: BinOp::Eq | BinOp::Ge,
        lhs: at,
        rhs: limit,
        ..
    } = &cond.kind
    else {
        return None;
    };
    let E::Binary {
        op: BinOp::Add,
        lhs,
        rhs,
        ..
    } = &value.kind
    else {
        return None;
    };
    if repeat.ty != Ty::Unit
        || body.value.is_some()
        || !matches!(
            &then.stmts[..],
            [S::Break {
                value: None,
                accepted: true
            }]
        )
        || then.value.is_some()
        || !els.stmts.is_empty()
        || els.value.is_some()
        || !reads(at, index, i64_ty())
        || *local != index
        || !reads(lhs, index, i64_ty())
        || number(rhs) != Some(1)
    {
        return None;
    }
    Some((limit, steps))
}

fn count(index: Slot, repeat: &hir::Expr, owner: Slot, depth: u8) -> Option<i64> {
    if depth == 0 {
        return None;
    }
    let (limit, steps) = counted_steps(index, repeat)?;
    let trips = number(limit)?;
    if trips <= 0 {
        return None;
    }
    let mut width = 0i64;
    let mut remaining = steps;
    while let Some((first, rest)) = remaining.split_first() {
        match first {
            S::Let { local, init } if scalar(init, 32) => {
                if let [S::Expr(nested), tail @ ..] = rest
                    && matches!(nested.kind, E::Loop { .. })
                    && number(init) == Some(0)
                {
                    width = width.checked_add(count(*local, nested, owner, depth - 1)?)?;
                    remaining = tail;
                    continue;
                }
            }
            S::Expr(put) => {
                let E::BufferPut { buffer, value, .. } = &put.kind else {
                    return None;
                };
                if !reads(buffer, owner, Ty::Buffer)
                    || !scalar(value, 32)
                    || !matches!(
                        value.ty,
                        Ty::Int(IntTy {
                            bits: 8 | 16 | 32 | 64,
                            ..
                        }) | Ty::Float(FloatTy { bits: 32 | 64 })
                    )
                {
                    return None;
                }
                width = width.checked_add(i64::try_from(binary_scalar_width(value.ty)).ok()?)?;
            }
            _ => return None,
        }
        remaining = rest;
    }
    width.checked_mul(trips)
}

fn validation_guard(e: &hir::Expr) -> bool {
    let E::If { cond, then, els } = &e.kind else { return false };
    let [S::Return(Some(result))] = &then.stmts[..] else { return false };
    let E::ResultErr(error) = &result.kind else { return false };
    then.value.is_none() && els.stmts.is_empty() && els.value.is_none()
        && matches!(&error.kind, E::EnumValue { payload, .. } if payload.is_empty())
        && scalar(cond, 32)
}

fn packed_body(steps: &[S], owner: Slot) -> bool {
    let mut found = false;
    for step in steps {
        match step {
            S::Let { init, .. } if scalar(init, 32) => {}
            S::Expr(e) if validation_guard(e) => {}
            S::Expr(e) if !found => {
                let E::BufferPut { buffer, value, .. } = &e.kind else { return false };
                if !reads(buffer, owner, Ty::Buffer) || value.ty != Ty::Int(BYTE) || !scalar(value, 32) {
                    return false;
                }
                found = true;
            }
            _ => return false,
        }
    }
    found
}

fn emit(b: &mut Builder, ty: Ty, value: Rvalue) -> Operand {
    let id = b.fresh_value(ty);
    b.push(Stmt::Let(id, value));
    Operand::Value(id)
}

fn word_const(n: i128) -> Operand {
    Operand::Const(Const::Int(n, u64_ty()))
}

// Each complete word shifts all earlier bytes out. A guard that returns
// early drops the fresh, unobserved buffer through its original cleanup.
pub(super) fn pack_byte(b: &mut Builder, owner: Slot, word: Slot, index: Slot, end: ValueId, byte: Operand) {
    let i = emit(b, i64_ty(), Rvalue::Load(index));
    let tail = emit(b, Ty::Bool, Rvalue::Bin(BinOp::Ge, i.clone(), Operand::Value(end)));
    let scalar = b.new_block();
    let pack = b.new_block();
    let done = b.new_block();
    b.terminate(Term::Branch(tail, scalar, pack));
    b.cur = scalar;
    let buffer = emit(b, Ty::Buffer, Rvalue::Load(owner));
    emit(b, Ty::Unit, Rvalue::BufferPut { buffer, value: byte.clone(), scalar: Ty::Int(BYTE), be: false });
    b.terminate(Term::Goto(done));
    b.cur = pack;
    let wide = emit(b, u64_ty(), Rvalue::Cast { operand: byte, from: Ty::Int(BYTE), to: u64_ty() });
    let prior = emit(b, u64_ty(), Rvalue::Load(word));
    let shifted = emit(b, u64_ty(), Rvalue::Bin(BinOp::Shl, prior, word_const(8)));
    let next = emit(b, u64_ty(), Rvalue::Bin(BinOp::BitOr, shifted, wide));
    b.push(Stmt::Store(word, next.clone()));
    let lane = emit(b, i64_ty(), Rvalue::Bin(BinOp::BitAnd, i, index_const(7)));
    let full = emit(b, Ty::Bool, Rvalue::Bin(BinOp::Eq, lane, index_const(7)));
    let put = b.new_block();
    b.terminate(Term::Branch(full, put, done));
    b.cur = put;
    let buffer = emit(b, Ty::Buffer, Rvalue::Load(owner));
    emit(b, Ty::Unit, Rvalue::BufferPut { buffer, value: next, scalar: u64_ty(), be: true });
    b.terminate(Term::Goto(done));
    b.cur = done;
}

// A fresh fixed-capacity buffer and the complete immutable input cannot
// overlap. Preserve the original fallible constructor and all its arguments.
pub(super) fn lower_slice_put(b: &mut Builder, f: &hir::Fn, stmts: &[S]) -> Option<usize> {
    let [
        new @ S::Let { local: owner, init },
        first @ S::Let { local: index, init: start },
        fallback @ S::Expr(repeat), ..
    ] = stmts else { return None };
    let E::Try(inner) = &init.kind else { return None };
    let E::BufferTryNew { capacity, fill: None, .. } = &inner.kind else { return None };
    let E::Binary { op, lhs, rhs, .. } = &capacity.kind else { return None };
    let E::Len(source) = &lhs.kind else { return None };
    let (E::Local(input), Ty::Slice(elem)) = (&source.kind, source.ty) else { return None };
    let src = f.locals.get(usize::try_from(*input).ok()?)?;
    if src.ty != source.ty || src.is_mut
        || (src.is_param && !f.params.iter().zip(&f.param_modes).any(|(id, mode)| {
            id == input && *mode == align_ast::ParamMode::ByValue
        }))
        || b.borrowed_bindings.contains_key(input)
        || number(start) != Some(0)
    {
        return None;
    }

    let (limit, steps) = counted_steps(*index, repeat)?;
    if *op == BinOp::Div && source.ty == BYTES {
        let stride = number(rhs)?;
        let E::Binary { op: BinOp::Div, lhs, rhs, .. } = &limit.kind else { return None };
        let E::Len(bound) = &lhs.kind else { return None };
        if stride <= 0 || number(rhs) != Some(stride) || !reads(bound, *input, BYTES)
            || !packed_body(steps, *owner)
        {
            return None;
        }
        lower_stmt(b, new, None);
        if !lowering_continues(b) {
            return Some(3);
        }
        lower_stmt(b, first, None);
        b.set_span(repeat.span);
        // The validated slice length and positive divisor are stable.
        // Only complete groups enter the shift register.
        let count = lower_expr(b, limit);
        let end = b.fresh_value(i64_ty());
        let mask = Operand::Const(Const::Int(-8, i64_ty()));
        b.push(Stmt::Let(end, Rvalue::Bin(BinOp::BitAnd, count, mask)));
        let word = b.new_slot(u64_ty());
        b.push(Stmt::Store(word, word_const(0)));
        b.ctx.put_cursor = Some(Cursor {
            owner: *owner,
            target: Target::Packed { word, index: *index, end },
        });
        lower_stmt(b, fallback, None);
        b.ctx.put_cursor = None;
        return Some(3);
    }

    if *op != BinOp::Mul || !matches!(elem, Scalar::Int(IntTy { bits: 16 | 32 | 64, .. })
        | Scalar::Float(FloatTy { bits: 32 | 64 })) {
        return None;
    }
    let [S::Expr(put)] = steps else { return None };
    let E::Len(bound) = &limit.kind else { return None };
    let E::BufferPut { buffer, value, be } = &put.kind else { return None };
    let E::Index { recv, index: at } = &value.kind else { return None };
    let scalar = align_sema::scalar_to_ty(elem);
    let width = i64::try_from(binary_scalar_width(scalar)).ok()?;
    // The target is the host triple for every CPU profile. A future
    // cross-compiler must use the resolved target byte order here.
    if *be != cfg!(target_endian = "big")
        || value.ty != scalar || number(rhs) != Some(width)
        || !reads(buffer, *owner, Ty::Buffer) || !reads(at, *index, i64_ty())
        || !reads(recv, *input, source.ty) || !reads(bound, *input, source.ty)
    {
        return None;
    }

    lower_stmt(b, new, None);
    if !lowering_continues(b) {
        return Some(3);
    }
    lower_stmt(b, first, None);
    b.set_span(repeat.span);
    let slice = lower_local(b, *input, source.ty);
    let len = b.fresh_value(i64_ty());
    b.push(Stmt::Let(len, Rvalue::SliceLen(slice.clone())));
    // Keep short puts inline with the scalar path. Exclude wrapped lengths
    // before forming the view even if the capacity expression wrapped.
    let max = Operand::Const(Const::Int(i128::from(i64::MAX / width), i64_ty()));
    lower_guarded_copy(b, *index, Operand::Value(len), 2, max, fallback, |b| {
        b.set_span(put.span);
        let buffer = lower_local(b, *owner, Ty::Buffer);
        let data = b.fresh_value(BYTES);
        b.push(Stmt::Let(data, Rvalue::SliceAsBytes { slice, elem: scalar }));
        let unit = b.fresh_value(Ty::Unit);
        b.push(Stmt::Let(unit, Rvalue::BufferAppend { buffer, data: Operand::Value(data) }));
    });
    Some(3)
}

fn recognize(stmts: &[S]) -> Option<(Slot, usize, i64)> {
    let [S::Let { local: owner, init }, rest @ ..] = stmts else {
        return None;
    };
    let E::Try(inner) = &init.kind else {
        return None;
    };
    let E::BufferTryNew {
        capacity,
        fill: None,
        ..
    } = &inner.kind
    else {
        return None;
    };
    let cap = positive_capacity(capacity, 8)?;
    for (i, stmt) in rest.iter().enumerate() {
        let S::Let { local, init } = stmt else {
            return None;
        };
        if !scalar(init, 32) {
            return None;
        }
        if let Some(S::Expr(repeat)) = rest.get(i + 1)
            && number(init) == Some(0)
        {
            let bytes = count(*local, repeat, *owner, 8)?;
            return (bytes >= MIN_BATCH_BYTES && bytes <= cap).then_some((*owner, i + 2, bytes));
        }
    }
    None
}

pub(super) fn lower(b: &mut Builder, stmts: &[S]) -> Option<usize> {
    let (owner, at, total) = recognize(stmts)?;
    for stmt in &stmts[..at] {
        lower_stmt(b, stmt, None);
        if !lowering_continues(b) {
            return Some(at + 1);
        }
    }
    // try_new succeeded, so initializing this prefix cannot grow the payload.
    // Its length is unobservable until the counted region has finished.
    if let Some(span) = stmt_span(&stmts[at]) {
        b.set_span(span);
    }
    let buffer = b.fresh_value(Ty::Buffer);
    b.push(Stmt::Let(buffer, Rvalue::Load(owner)));
    let unit = b.fresh_value(Ty::Unit);
    b.push(Stmt::Let(
        unit,
        Rvalue::BufferAppendFilled {
            buffer: Operand::Value(buffer),
            length: Operand::Const(Const::Int(i128::from(total), i64_ty())),
            value: Operand::Const(Const::Int(0, Ty::Int(BYTE))),
        },
    ));
    let bytes = b.fresh_value(BYTES);
    b.push(Stmt::Let(
        bytes,
        Rvalue::BufferBytes(Operand::Value(buffer)),
    ));
    let offset = b.new_slot(i64_ty());
    b.push(Stmt::Store(offset, index_const(0)));
    b.ctx.put_cursor = Some(Cursor {
        owner,
        target: Target::Indexed { bytes, offset },
    });
    lower_stmt(b, &stmts[at], None);
    b.ctx.put_cursor = None;
    Some(at + 1)
}
