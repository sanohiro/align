//! Direct sum of an additive signed scan (plans 315 and 318). In wrapping arithmetic the seed
//! occurs in every prefix and x[i] occurs in the last n-i. Count those occurrences
//! for i32. For i64, feed the prefix directly to the sum to avoid wide multiplies.

use super::*;
use hir::ExprKind as E;

/// Called only for checked, by-value bodies with a single total return expression.
pub(super) fn addition_type(f: &hir::Fn, result: &hir::Expr) -> Option<IntTy> {
    let Ty::Int(
        int @ IntTy {
            bits: 32 | 64,
            signed: true,
        },
    ) = f.ret
    else {
        return None;
    };
    let [a, b] = f.params.as_slice() else {
        return None;
    };
    let E::Binary {
        op: BinOp::Add,
        lhs,
        rhs,
        ..
    } = &result.kind
    else {
        return None;
    };
    (a != b
        && lhs.ty == f.ret
        && rhs.ty == f.ret
        && !matches!(f.origin, hir::FnOrigin::Lifted { capture_count } if capture_count != 0)
        && matches!((&lhs.kind, &rhs.kind), (E::Local(x), E::Local(y))
            if (x == a && y == b) || (x == b && y == a)))
    .then_some(int)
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
    let int = b.ctx.total_integer_callables.get(func)?.adds_pair?;
    if !b.arenas.is_empty()
        || !stages.is_empty()
        || !captures.is_empty()
        || result != Ty::Int(int)
        || *elem != result
        || source.ty != Ty::Slice(Scalar::Int(int))
        || !matches!(source.kind, E::Local(_))
        || init.ty != result
        || !matches!(init.kind, E::Local(_) | E::Int(_))
    {
        return None;
    }
    let (sum, _) = lower_array_collect(
        b,
        source,
        stages,
        *elem,
        CollectKind::AdditiveScanSum { init },
        CollectPlanInputs {
            terminal: scan,
            terminal_captures: &[],
            chunks_consumer: ChunksConsumer::Pipeline,
        },
    );
    Some(sum)
}

const INT: IntTy = IntTy {
    bits: 32,
    signed: true,
};
const I32: Ty = Ty::Int(INT);

fn product(b: &mut Builder, count: Operand, value: Operand) -> Operand {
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

pub(super) struct ScanSum {
    pub(super) total: Slot,
    prefix: Option<Slot>,
}

impl ScanSum {
    pub(super) fn new(b: &mut Builder, elem: Ty, bound: Operand, init: Operand) -> Self {
        let total = b.new_slot(elem);
        let (seed, prefix) = if elem == I32 {
            (product(b, bound, init), None)
        } else {
            debug_assert_eq!(elem, i64_ty());
            let prefix = b.new_slot(elem);
            b.push(Stmt::Store(prefix, init));
            (index_const(0), Some(prefix))
        };
        b.push(Stmt::Store(total, seed));
        Self { total, prefix }
    }

    pub(super) fn accumulate(&self, b: &mut Builder, bound: Operand, index: Operand, x: Operand) {
        if let Some(prefix) = self.prefix {
            let term = add(b, i64_ty(), prefix, x);
            add(b, i64_ty(), self.total, term);
        } else {
            // The collector proves 0 <= i < n. Narrow only the coefficient.
            let remaining = b.fresh_value(i64_ty());
            b.push(Stmt::Let(remaining, Rvalue::Bin(BinOp::Sub, bound, index)));
            let term = product(b, Operand::Value(remaining), x);
            add(b, I32, self.total, term);
        }
    }
}

fn add(b: &mut Builder, elem: Ty, slot: Slot, term: Operand) -> Operand {
    let prev = b.fresh_value(elem);
    b.push(Stmt::Let(prev, Rvalue::Load(slot)));
    let sum = b.fresh_value(elem);
    b.push(Stmt::Let(
        sum,
        Rvalue::Bin(BinOp::Add, Operand::Value(prev), term),
    ));
    b.push(Stmt::Store(slot, Operand::Value(sum)));
    Operand::Value(sum)
}
