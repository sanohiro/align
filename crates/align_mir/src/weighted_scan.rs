//! Direct sum of an additive i32 scan (plan 315). In wrapping arithmetic the seed
//! occurs in every prefix and x[i] occurs in the last n-i. Count those occurrences
//! instead of storing each prefix and reading it back.

use super::*;
use hir::ExprKind as E;

const INT: IntTy = IntTy {
    bits: 32,
    signed: true,
};
const I32: Ty = Ty::Int(INT);

/// Called only for checked, by-value bodies with a single total return expression.
pub(super) fn is_addition(f: &hir::Fn, result: &hir::Expr) -> bool {
    let [a, b] = f.params.as_slice() else {
        return false;
    };
    let E::Binary {
        op: BinOp::Add,
        lhs,
        rhs,
        ..
    } = &result.kind
    else {
        return false;
    };
    a != b
        && f.ret == I32
        && lhs.ty == I32
        && rhs.ty == I32
        && !matches!(f.origin, hir::FnOrigin::Lifted { capture_count } if capture_count != 0)
        && matches!((&lhs.kind, &rhs.kind), (E::Local(x), E::Local(y))
            if (x == a && y == b) || (x == b && y == a))
}

/// Decide before lowering either operand. Preserve the original scan as the planner
/// terminal and let the collector evaluate its operands and reserve the full buffer.
pub(super) fn lower(b: &mut Builder, scan: &hir::Expr, result: Ty) -> Option<Operand> {
    let E::ArrayScan {
        source,
        stages,
        func,
        captures,
        init,
        elem,
    } = &scan.kind
    else {
        return None;
    };
    if !b.arenas.is_empty()
        || !stages.is_empty()
        || !captures.is_empty()
        || result != I32
        || *elem != I32
        || source.ty != Ty::Slice(Scalar::Int(INT))
        || !matches!(source.kind, E::Local(_))
        || init.ty != I32
        || !matches!(init.kind, E::Local(_) | E::Int(_))
        || !b
            .ctx
            .total_integer_callables
            .get(func)
            .is_some_and(|facts| facts.adds_i32_pair)
    {
        return None;
    }
    let (sum, _) = lower_array_collect(
        b,
        source,
        stages,
        *elem,
        CollectKind::WeightedScanSum { init },
        CollectPlanInputs {
            terminal: scan,
            terminal_captures: &[],
            chunks_consumer: ChunksConsumer::Pipeline,
        },
    );
    Some(sum)
}

pub(super) fn product(b: &mut Builder, count: Operand, value: Operand) -> Operand {
    let weight = b.fresh_value(I32);
    b.push(Stmt::Let(
        weight,
        Rvalue::Cast {
            operand: count,
            from: i64_ty(),
            to: I32,
        },
    ));
    let term = b.fresh_value(I32);
    b.push(Stmt::Let(
        term,
        Rvalue::Bin(BinOp::Mul, Operand::Value(weight), value),
    ));
    Operand::Value(term)
}

pub(super) fn accumulate(b: &mut Builder, total: Slot, bound: Operand, index: Operand, x: Operand) {
    // The collector proves 0 <= i < n. Narrow only the coefficient, never a bound or index.
    let remaining = b.fresh_value(i64_ty());
    b.push(Stmt::Let(remaining, Rvalue::Bin(BinOp::Sub, bound, index)));
    let term = product(b, Operand::Value(remaining), x);
    let prev = b.fresh_value(I32);
    b.push(Stmt::Let(prev, Rvalue::Load(total)));
    let sum = b.fresh_value(I32);
    b.push(Stmt::Let(
        sum,
        Rvalue::Bin(BinOp::Add, Operand::Value(prev), term),
    ));
    b.push(Stmt::Store(total, Operand::Value(sum)));
}
