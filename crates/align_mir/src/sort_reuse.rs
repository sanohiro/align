//! Closed scalar sort specializations (docs 300, 332 and 362).

use super::{Slot, Ty, donation_scalar_bytes, hir};
use align_sema::BodyEvent;
use hir::{ExprKind as E, Stmt as S};
use align_hash::{HashMap, HashSet};

/// A parameter read has no effects and preserves the entire payload, including float bits.
/// Never infer identity from a function name, a signature or an unavailable body.
pub(super) fn identity_key(f: &hir::Fn) -> bool {
    let [param] = f.params.as_slice() else {
        return false;
    };
    if !matches!(f.origin, hir::FnOrigin::Lifted { capture_count: 0 })
        || f.param_modes != [align_ast::ParamMode::ByValue]
        || align_sema::ty_to_scalar(f.ret)
            .and_then(donation_scalar_bytes)
            .is_none()
    {
        return false;
    }
    let result = match (f.body.stmts.as_slice(), f.body.value.as_deref()) {
        ([], Some(value)) | ([hir::Stmt::Return(Some(value))], None) => value,
        _ => return false,
    };
    result.ty == f.ret && matches!(result.kind, hir::ExprKind::Local(id) if id == *param)
}

#[derive(Default)]
struct Uses {
    references: usize,
    builder_operations: usize,
}

fn direct_sort_source(expr: &hir::Expr) -> Option<Slot> {
    let (source, stages) = match &expr.kind {
        E::ArraySort { source, stages, .. }
        | E::ArraySortBy { source, stages, .. }
        | E::ArraySortCmp { source, stages, .. } => (source, stages),
        _ => return None,
    };
    let E::Local(id) = source.kind else { return None };
    (stages.is_empty() && source.ty == expr.ty).then_some(id)
}

/// Count every occurrence, including aliases, captures and writes, even on other paths.
/// A builder may also be used as the receiver of nonescaping push/append/len operations.
/// Only consider functions that actually have a scalar builder and a named array.
pub(super) fn single_use_sources(f: &hir::Fn) -> HashSet<Slot> {
    let mut sources = HashSet::default();
    if !f.locals.iter().any(|l| matches!(l.ty, Ty::ArrayBuilder(_)))
        || !f
            .locals
            .iter()
            .any(|l| matches!(l.ty, Ty::DynArray(_)) && !l.is_mut)
    {
        return sources;
    }
    let mut uses: Vec<Uses> = f.locals.iter().map(|_| Uses::default()).collect();
    let mut blocks = vec![&f.body];
    for event in align_sema::body_events(&f.body) {
        let slot = match event {
            BodyEvent::StmtEnter(stmt) => match stmt {
                S::Assign { local, .. }
                | S::AssignVecLane { local, .. }
                | S::AssignField { root: local, .. }
                | S::AssignIndex { base: local, .. }
                | S::AssignElemField { base: local, .. }
                | S::AssignElem { base: local, .. } => *local,
                S::Let { .. }
                | S::LetTuple { .. }
                | S::Return(_)
                | S::Break { .. }
                | S::TestAssert { .. }
                | S::Expr(_) => continue,
            },
            BodyEvent::ExprEnter(expr) => match &expr.kind {
                E::Local(id)
                | E::ArrayTruncate { root: id, .. }
                | E::Field { root: id, .. }
                | E::SoaColumn { base: id, .. }
                | E::IndexField { base: id, .. }
                | E::ArrayGroupAgg { base: id, .. }
                | E::ArrayGroupAggMulti { base: id, .. }
                | E::ArrayDictEncode { base: id, .. } => *id,
                E::BorrowedIndex { base, .. } => base.root_local,
                E::JsonEncode { source, .. } => source.root,
                E::ArrayBuilderPush { builder, .. }
                | E::ArrayBuilderAppend { builder, .. }
                | E::ArrayBuilderLen { builder } => {
                    if let E::Local(id) = builder.kind {
                        uses[id as usize].builder_operations += 1;
                    }
                    continue;
                }
                E::If { then, els, .. } => {
                    blocks.extend([then, els]);
                    continue;
                }
                E::Block(block) | E::Loop { body: block, .. } => {
                    blocks.push(block);
                    continue;
                }
                _ => continue,
            },
            _ => continue,
        };
        uses[slot as usize].references += 1;
    }

    // Require straight-line sibling declarations in this order. No owner joins,
    // parameters or builder reassignments can supply the source. The lowering site
    // additionally checks the innermost iteration owner and excludes arenas.
    for block in blocks {
        let mut builders = HashMap::default();
        let mut frozen = HashMap::default();
        for stmt in &block.stmts {
            let S::Let { local, init } = stmt else {
                continue;
            };
            let usage = &uses[*local as usize];
            let owned = || {
                f.drop_locals.contains(local)
                    && f.drop_individual_locals.contains(local)
                    && f.drop_individual_exprs.get(&init.span) != Some(&false)
            };
            match &init.kind {
                E::ArrayBuilderNew { region: None, capacity, .. }
                    if usage.references == usage.builder_operations + 1 && owned() =>
                {
                    builders.insert(*local, matches!(capacity.kind, E::Int(0)));
                }
                E::ArrayBuilderBuild(builder)
                    if usage.references == 1 && !f.locals[*local as usize].is_mut && owned() =>
                {
                    if let E::Local(id) = builder.kind
                        && let Some(&zero_start) = builders.get(&id)
                    {
                        frozen.insert(*local, (init.ty, zero_start));
                    }
                }
                _ => {
                    if let Some(id) = direct_sort_source(init)
                        && frozen.get(&id).is_some_and(|&(ty, _)| ty == init.ty)
                    {
                        sources.insert(id);
                    }
                }
            }
        }

        // An escaping result can keep unused capacity live in the caller.
        // Restrict new return sites to growth from zero, never an arbitrary reserve.
        if std::ptr::eq(block, &f.body) && f.return_cleanup == hir::ReturnCleanupAbi::DynamicBit {
            let result = match (block.value.as_deref(), block.stmts.last()) {
                (Some(value), _) | (None, Some(S::Return(Some(value)))) => value,
                _ => continue,
            };
            if result.ty == f.ret
                && let Some(id) = direct_sort_source(result)
                && frozen.get(&id) == Some(&(result.ty, true))
            {
                sources.insert(id);
            }
        }
    }
    sources
}
