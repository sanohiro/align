//! Plan 327. Combining adjacent chunks is sound only if the complete callback
//! is a total, zero-seeded wrapping sum of the very same element type.
use super::{BinOp, Const, Function, Operand, Rvalue, Scalar, Stmt, Term, Ty, hir, i64_ty};

/// Check the emitted body, without relying on its name, origin or cost hint.
/// The caller must restrict the proof to definitions in this emission scope.
pub fn is_wrapping_slice_sum(f: &Function) -> bool {
    use Operand::{Arg, Const as C, Value as V};
    use Rvalue::{Bin, Load, SliceIndex, SliceLen};
    use Stmt::{Let, Store};
    use Term::{Branch, Goto, Return};

    let [init, head, body, step, done] = f.blocks.as_slice() else {
        return false;
    };
    let Ty::Int(int) = f.ret else { return false };
    let slice = Ty::Slice(Scalar::Int(int));
    let index = i64_ty();
    let t = f.ret;
    if !matches!(int.bits, 8 | 16 | 32 | 64)
        || f.available_externally
        || f.entry != 0
        || [init.id, head.id, body.id, step.id, done.id] != [0, 1, 2, 3, 4]
        || f.params != [0]
        || f.param_modes != [align_ast::ParamMode::ByValue]
        || f.borrow_mut_cleanup_slots != [None]
        || f.return_borrow != hir::ReturnBorrowSummary::None
        || f.return_region != hir::ReturnRegionSummary::None
        || f.return_cleanup != hir::ReturnCleanupAbi::None
        || !f.exceptional_edges.is_empty()
        || f.slots != [slice, t, index]
        || f.slot_align != [None; 3]
        || f.value_tys != [slice, index, index, Ty::Bool, index, t, t, t, index, index, t]
    {
        return false;
    }

    // Spell out every use as well as every definition. In particular the
    // length test must guard the very index used by the sole slice read.
    matches!(init.stmts.as_slice(), [
        Store(0, Arg(0)), Let(0, Load(0)), Let(1, SliceLen(V(0))),
        Store(1, C(Const::Int(0, seed))), Store(2, C(Const::Int(0, start)))
    ] if *seed == t && *start == index)
        && matches!(init.term, Goto(1))
        && matches!(head.stmts.as_slice(), [
            Let(2, Load(2)), Let(3, Bin(BinOp::Lt, V(2), V(1)))
        ])
        && matches!(head.term, Branch(V(3), 2, 4))
        && matches!(body.stmts.as_slice(), [
            Let(4, Load(2)), Let(5, SliceIndex(V(0), V(4))), Let(6, Load(1)),
            Let(7, Bin(BinOp::Add, V(6), V(5))), Store(1, V(7))
        ])
        && matches!(body.term, Goto(3))
        && matches!(step.stmts.as_slice(), [
            Let(8, Load(2)), Let(9, Bin(BinOp::Add, V(8), C(Const::Int(1, stride)))), Store(2, V(9))
        ] if *stride == index)
        && matches!(step.term, Goto(1))
        && matches!(done.stmts.as_slice(), [Let(10, Load(1))])
        && matches!(done.term, Return(Some(V(10))))
}

/// Plan 354. Sequential pipelines are still explicit in checked HIR. Bind
/// a direct sum to its definition in this unit, before any MIR partitioning.
pub(super) fn direct_sum(f: &hir::Fn) -> Option<Ty> {
    let Ty::Int(int) = f.ret else { return None };
    let slice = Ty::Slice(Scalar::Int(int));
    let [local] = f.locals.as_slice() else { return None };
    if !matches!(int.bits, 8 | 16 | 32 | 64)
        || !matches!(f.origin, hir::FnOrigin::Source { .. } | hir::FnOrigin::Monomorph
            | hir::FnOrigin::Lifted { capture_count: 0 })
        || f.params != [local.id]
        || local.ty != slice
        || f.param_modes != [align_ast::ParamMode::ByValue]
    {
        return None;
    }
    let value = match (f.body.stmts.as_slice(), f.body.value.as_deref()) {
        ([], Some(value)) | ([hir::Stmt::Return(Some(value))], None) => value,
        _ => return None,
    };
    let hir::ExprKind::ArraySum { source, stages, .. } = &value.kind else { return None };
    (value.ty == f.ret && stages.is_empty() && source.ty == slice
        && matches!(source.kind, hir::ExprKind::Local(id) if id == local.id))
        .then_some(f.ret)
}

pub(super) fn covers_input(
    b: &super::Builder,
    source: &hir::Expr,
    stages: &[hir::Stage],
    acc: Ty,
) -> bool {
    let hir::ExprKind::ArrayChunks { elem, .. } = &source.kind else { return false };
    let [hir::Stage { kind: hir::StageKind::Map { func, captures }, out_ty }] = stages else {
        return false;
    };
    captures.is_empty() && *elem == acc && *out_ty == acc
        && b.ctx.slice_sums.get(func) == Some(&acc)
}
