//! Plans 327 and 354. Combining adjacent chunks is sound only if the complete callback
//! is a total, zero-seeded wrapping sum of the very same element type.
use super::{Scalar, Ty, hir};

/// Pipelines are still explicit in checked HIR. Bind a direct sum to its
/// definition in this unit, before any MIR partitioning.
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
