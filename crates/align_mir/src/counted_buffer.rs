//! Turn counted writes to a fresh, reserved buffer into checked indexed stores.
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
    pub bytes: ValueId,
    pub offset: Slot,
}

fn number(e: &hir::Expr) -> Option<i64> {
    match e.kind {
        E::Int(value) if e.ty == i64_ty() => i64::try_from(value).ok(),
        _ => None,
    }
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

fn count(index: Slot, repeat: &hir::Expr, owner: Slot, depth: u8) -> Option<i64> {
    if depth == 0 {
        return None;
    }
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
    let trips = number(limit)?;
    if trips <= 0
        || repeat.ty != Ty::Unit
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
    let cap = number(capacity)?;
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
        bytes,
        offset,
    });
    lower_stmt(b, &stmts[at], None);
    b.ctx.put_cursor = None;
    Some(at + 1)
}
