//! Keep a small loop call on the incoming edges of a function-value join (Plan303).

use super::*;
use align_sema::BodyEvent;
use hir::{ExprKind as E, Stmt as S};
use std::collections::HashMap;

/// Index the single callback argument of small, nonrecursive loop consumers.
/// Limit the work the usual inliner might duplicate, including loop control.
/// Checked HIR establishes signature compatibility at both calls.
pub(super) fn loop_parameters(program: &hir::Program) -> HashMap<&str, usize> {
    program
        .fns
        .iter()
        .filter_map(|f| {
            let index = loop_parameter(f)?;
            Some((f.name.as_str(), index))
        })
        .collect()
}

fn loop_parameter(f: &hir::Fn) -> Option<usize> {
    if !matches!(f.ret, Ty::Int(_))
        || f.params.len() > 4
        || !f
            .param_modes
            .iter()
            .all(|mode| *mode == align_ast::ParamMode::ByValue)
    {
        return None;
    }
    let mut parameter = None;
    for (index, &id) in f.params.iter().enumerate() {
        let local = f.locals.get(id as usize)?;
        match local.ty {
            Ty::Fn(_) if !local.is_mut && parameter.is_none() => parameter = Some((index, id)),
            Ty::Slice(Scalar::Int(_)) | Ty::Int(_) | Ty::Bool => {}
            _ => return None,
        }
    }
    let (index, callback) = parameter?;
    let mut seen_loop = false;
    let mut in_loop = false;
    let mut invoked = false;
    // Each statement/expression has an enter and an exit event.
    let events = align_sema::body_events(&f.body);
    if events.len() > 2 * 48 {
        return None;
    }
    for event in events {
        match event {
            BodyEvent::ExprEnter(expr) => match &expr.kind {
                E::Loop { .. } if !seen_loop => {
                    seen_loop = true;
                    in_loop = true;
                }
                E::CallFnValue { callee, .. }
                    if in_loop
                        && !invoked
                        && matches!(callee.kind, E::Local(id) if id == callback) =>
                {
                    invoked = true
                }
                E::Unit
                | E::Int(_)
                | E::Bool(_)
                | E::Local(_)
                | E::Unary { .. }
                | E::Binary { .. }
                | E::If { .. }
                | E::Len(_)
                | E::Index { .. } => {}
                _ => return None,
            },
            BodyEvent::ExprExit { expression, .. } if matches!(expression.kind, E::Loop { .. }) => {
                in_loop = false
            }
            BodyEvent::StmtEnter(
                S::Let { .. } | S::Assign { .. } | S::Break { .. } | S::Return(_) | S::Expr(_),
            )
            | BodyEvent::ExprExit { .. }
            | BodyEvent::StmtExit(_) => {}
            _ => return None,
        }
    }
    invoked.then_some(index)
}

fn target<'a>(b: &Builder, arm: &'a hir::Block) -> Option<&'a str> {
    let E::FnValue(name) = &arm.value.as_deref()?.kind else {
        return None;
    };
    (arm.stmts.is_empty()
        && b.ctx
            .total_integer_callables
            .get(name)
            .is_some_and(|facts| facts.cost <= 16))
    .then_some(name)
}

/// A single terminal choice per function. Both new edges use the original
/// call expression, including its argument order, parameter modes and ABI.
pub(super) fn lower(b: &mut Builder, f: &hir::Fn, loops: &HashMap<&str, usize>) -> bool {
    let (local, init, call) = match (f.body.stmts.as_slice(), f.body.value.as_deref()) {
        ([S::Let { local, init }, S::Return(Some(call))], None)
        | ([S::Let { local, init }], Some(call)) => (*local, init, call),
        _ => return false,
    };
    let E::If { cond, then, els } = &init.kind else {
        return false;
    };
    let E::Call { func, args, .. } = &call.kind else {
        return false;
    };
    let Some(&index) = loops.get(func.as_str()) else {
        return false;
    };
    if !f
        .locals
        .get(local as usize)
        .is_some_and(|l| !l.is_mut && matches!(l.ty, Ty::Fn(_)))
        || !matches!(args.get(index).map(|arg| &arg.kind), Some(E::Local(id)) if *id == local)
        || !args
            .iter()
            .all(|arg| matches!(arg.kind, E::Local(_) | E::Int(_) | E::Bool(_)))
        || !f.drop_locals.is_empty()
    {
        return false;
    }
    let (Some(left), Some(right)) = (target(b, then), target(b, els)) else {
        return false;
    };
    if left == right {
        return false;
    }

    b.set_span(init.span);
    let test = lower_expr(b, cond);
    if !lowering_continues(b) {
        return true;
    }
    let yes = b.new_block();
    let no = b.new_block();
    b.terminate(Term::Branch(test, yes, no));
    for (block, arm) in [(yes, then), (no, els)] {
        b.cur = block;
        if let Some(value) = lower_block(b, arm)
            && lowering_continues(b)
        {
            b.push(Stmt::Store(local, value));
            b.set_span(call.span);
            let result = lower_expr(b, call);
            if lowering_continues(b) {
                b.emit_exit_cleanup();
                b.terminate_return(Some(result), None, f.ret);
            }
        }
    }
    true
}
