//! Keep the input of a repeated search in a single dominating SSA definition.
//! A borrowed str may refer to a changing file mapping, even if its header is
//! immutable. Only independent string storage can carry a UTF-8 proof here.
use super::{Builder, Operand, Rvalue, Slot, Stmt, Ty, hir, lower_expr};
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
pub fn reusable_input(f: &super::Function, text: &Operand, result: super::ValueId) -> bool {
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
    let Some((site, _, Rvalue::RegexFind { .. })) = definition(f, result) else {
        return false;
    };
    site.id != pre.id
        && super::producer::str_match_operand_dominates(f, text, site.id)
        && super::producer::on_cycle(f, pre) == Some(false)
        && super::producer::on_cycle(f, site) == Some(true)
}
