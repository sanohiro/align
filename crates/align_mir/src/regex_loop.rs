//! Keep the input of a repeated search in a single dominating SSA definition.
//! A borrowed str may refer to a changing file mapping, even if its header is
//! immutable. Only independent string storage can carry a UTF-8 proof here.
use super::{BlockId, Builder, Function, Operand, Rvalue, Scalar, Slot, Stmt, Ty, hir, lower_expr};
use std::collections::HashSet;

pub(super) fn owners(f: &hir::Fn) -> HashSet<Slot> {
    if !f.locals.iter().any(|local| local.ty == Ty::Regex) {
        return HashSet::new();
    }
    let parameters = f
        .params
        .iter()
        .zip(&f.param_modes)
        .filter_map(|(&id, mode)| {
            (*mode == align_ast::ParamMode::ByValue && f.locals.get(id as usize)?.is_param)
                .then_some(id)
        });
    let bindings = f.body.stmts.iter().filter_map(|stmt| match stmt {
        hir::Stmt::Let { local, .. } => Some(*local),
        _ => None,
    });
    parameters
        .chain(bindings)
        .filter(|&id| {
            f.locals
                .get(id as usize)
                .is_some_and(|l| !l.is_mut && l.ty == Ty::String)
        })
        .collect()
}

pub(super) fn lower_text(b: &mut Builder, text: &hir::Expr) -> Operand {
    let Some(frame) = b.loops.first() else {
        return lower_expr(b, text);
    };
    let hir::ExprKind::StrBorrow(inner) = &text.kind else {
        return lower_expr(b, text);
    };
    let hir::ExprKind::Local(id) = inner.kind else {
        return lower_expr(b, text);
    };
    if !b.ctx.regex_owners.contains(&id) || b.borrowed_bindings.contains_key(&id) {
        return lower_expr(b, text);
    }
    // The top-level immutable binding already exists before this loop.
    // Its load cannot fail. Never move a byte access or a check onto a zero-trip path.
    let preheader = frame.preheader;
    let owner = b.fresh_value(Ty::String);
    let view = b.fresh_value(Ty::Str);
    let line = b.cur_line();
    let block = &mut b.blocks[preheader as usize];
    block.stmts.push(Stmt::Let(owner, Rvalue::Load(id)));
    block
        .stmts
        .push(Stmt::Let(view, Rvalue::Use(Operand::Value(owner))));
    if b.ctx.dbg.is_some() {
        block.stmt_lines.extend([line, line]);
    }
    Operand::Value(view)
}

/// Re-derive stability from the final MIR. No mutable bit in cached MIR can
/// assert this property. A loop-local load or a borrowed view fails closed.
pub fn reusable_input(f: &Function, structs: &[hir::StructDef], text: &Operand, result: super::ValueId) -> bool {
    fn definition(
        f: &super::Function,
        value: super::ValueId,
    ) -> Option<(&super::Block, usize, &Rvalue)> {
        let mut found = None;
        for block in &f.blocks {
            for (i, stmt) in block.stmts.iter().enumerate() {
                if let Stmt::Let(id, rv) = stmt
                    && *id == value
                    && found.replace((block, i, rv)).is_some()
                {
                    return None;
                }
            }
        }
        found
    }

    let Operand::Value(view) = text else {
        return false;
    };
    let Some((pre, i, Rvalue::Use(Operand::Value(owner)))) = definition(f, *view) else {
        return false;
    };
    let Some((load, j, Rvalue::Load(slot))) = definition(f, *owner) else {
        return false;
    };
    if load.id != pre.id
        || j >= i
        || f.slots.get(*slot as usize) != Some(&Ty::String)
        || f.value_tys.get(*owner as usize) != Some(&Ty::String)
        || f.value_tys.get(*view as usize) != Some(&Ty::Str)
    {
        return false;
    }
    let Some((site, _, Rvalue::RegexFind { text: Operand::Value(input), out, .. })) = definition(f, result) else {
        return false;
    };
    let Some(&Ty::Struct(id)) = f.slots.get(*out as usize) else {
        return false;
    };
    let Some(span) = structs.get(id as usize) else {
        return false;
    };
    view == input
        && span.name == "regex_match"
        && span.align.is_none()
        && !span.c_repr
        && matches!(span.fields.as_slice(), [start, end] if start.name == "start" && end.name == "end"
            && start.ty == super::i64_ty() && end.ty == super::i64_ty())
        && site.id != pre.id
        && super::producer::str_match_operand_dominates(f, text, site.id)
        && super::producer::on_cycle(f, pre) == Some(false)
        && repeat_paths_are_safe(f, site.id, id) == Some(true)
}

/// Keep only edges reachable from the search, then walk backwards to visit
/// precisely its strongly connected component. The entire site block matters:
/// its prefix runs on re-entry, and its suffix runs before the next search.
fn repeat_paths_are_safe(f: &Function, site: BlockId, span: u32) -> Option<bool> {
    let mut predecessors = vec![Vec::new(); f.blocks.len()];
    let mut reachable = vec![false; f.blocks.len()];
    let mut pending = vec![site];
    while let Some(id) = pending.pop() {
        if std::mem::replace(reachable.get_mut(id as usize)?, true) {
            continue;
        }
        let block = f.blocks.get(id as usize)?;
        if block.id != id {
            return None;
        }
        for next in super::byte_ranges::successors(&block.term) {
            predecessors.get_mut(next as usize)?.push(id);
            pending.push(next);
        }
    }
    if predecessors.get(site as usize)?.is_empty() {
        return Some(false);
    }
    // Even a scalar parameter slot can be a pointer into caller storage.
    let params: HashSet<_> = f.params.iter().copied().collect();
    let local = |slot: Slot| {
        f.slots.get(slot as usize).copied().filter(|_| !params.contains(&slot))
    };
    let safe = |stmt: &Stmt| match stmt {
        Stmt::Store(slot, value) => local(*slot).is_some_and(|ty| {
            (matches!(ty, Ty::Int(_) | Ty::Bool)
                || ty == Ty::Struct(span)
                || ty == Ty::Option(Scalar::Struct(span)))
                && super::producer::preflight_operand_ty(f, value) == Some(ty)
        }),
        Stmt::Let(_, Rvalue::RegexFind { out, .. }) => local(*out) == Some(Ty::Struct(span)),
        Stmt::Let(_, rv) => matches!(rv,
            Rvalue::Load(_) | Rvalue::Field(..) | Rvalue::SliceLen(_)
            | Rvalue::Bin(..) | Rvalue::Un(..) | Rvalue::Select { .. }
            | Rvalue::OptionSome(_) | Rvalue::OptionNone | Rvalue::OptionUnwrap(_)
            | Rvalue::OptionIsSome(_) | Rvalue::RegexIsMatch { .. }
        ),
        _ => false,
    };
    pending.push(site);
    while let Some(id) = pending.pop() {
        if !std::mem::take(reachable.get_mut(id as usize)?) {
            continue;
        }
        if !f.blocks.get(id as usize)?.stmts.iter().all(safe) {
            return Some(false);
        }
        pending.extend(predecessors.get(id as usize)?);
    }
    Some(true)
}
