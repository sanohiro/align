//! `line == line.trim_start()`: whether a text has white space at its ends. That is one byte of each end, and neither the
//! place where the trimmed text begins nor its other bytes are needed.
use super::*;
use hir::ExprKind as E;

/// The binding, and the ends of it which `==` or `!=` with its own trim asks about. Nothing for all other operands.
pub(super) fn ends<'a>(op: BinOp, lhs: &'a hir::Expr, rhs: &'a hir::Expr) -> Option<(&'a hir::Expr, hir::StrTrimKind)> {
    let of = |text: &'a hir::Expr, trim: &hir::Expr| match (&text.kind, &trim.kind) {
        (E::Local(name), E::StrTrim { kind, recv }) if matches!(recv.kind, E::Local(other) if other == *name) => Some((text, *kind)),
        _ => None,
    };
    if !matches!(op, BinOp::Eq | BinOp::Ne) || lhs.ty != Ty::Str || rhs.ty != Ty::Str {
        return None;
    }
    of(lhs, rhs).or_else(|| of(rhs, lhs))
}

pub(super) fn lower(b: &mut Builder, op: BinOp, lhs: &hir::Expr, rhs: &hir::Expr) -> Option<Operand> {
    let (text, kind) = ends(op, lhs, rhs)?;
    let recv = lower_expr(b, text);
    let same = b.fresh_value(Ty::Bool);
    b.push(Stmt::Let(same, Rvalue::StrIsTrimmed { kind, recv }));
    if op == BinOp::Eq {
        return Some(Operand::Value(same));
    }
    let differs = b.fresh_value(Ty::Bool);
    b.push(Stmt::Let(differs, Rvalue::Un(UnOp::Not, Operand::Value(same))));
    Some(Operand::Value(differs))
}
