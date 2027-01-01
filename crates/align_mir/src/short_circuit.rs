//! The sides of `a || b` and `a && b` jump where the whole condition does.
//!
//! Lowering keeps the value of such a condition in a slot, joins both sides, and branches on the slot. Behind the join
//! nothing says any more that `b` was only asked because `a` was false. LLVM threads these jumps by itself, but the passes
//! over MIR which want to know what holds in a block come before it.

use super::*;

/// The value on which a block branches, if that is all it does with a slot, and where it goes on.
fn join(f: &Function, block: &Block) -> Option<(Slot, ValueId, [BlockId; 2])> {
    match (block.stmts.as_slice(), &block.term) {
        ([Stmt::Let(value, Rvalue::Load(slot))], Term::Branch(Operand::Value(condition), yes, no))
            if value == condition && yes != no && f.slots.get(*slot as usize) == Some(&Ty::Bool) =>
        {
            Some((*slot, *value, [*yes, *no]))
        }
        _ => None,
    }
}

pub(super) fn thread(f: &mut Function) {
    let mut joins: Vec<_> = f.blocks.iter().map(|block| join(f, block).filter(|_| block.id != f.entry)).collect();
    if joins.iter().all(Option::is_none) {
        return;
    }
    let mut compared = vec![false; f.value_tys.len()];
    let mut uses = vec![0_u32; f.value_tys.len()];
    for block in &f.blocks {
        let mut count = |operand: &Operand| {
            if let Operand::Value(value) = operand {
                uses[*value as usize] += 1;
            }
        };
        for stmt in &block.stmts {
            stmt.visit_operands(&mut count);
            if let Stmt::Let(value, Rvalue::Bin(..) | Rvalue::Un(..)) = stmt {
                compared[*value as usize] = true;
            }
        }
        block.term.visit_operands(&mut count);
    }
    // The flag of an owner is a slot like this as well. What tests it ends in a drop, and stays as it is.
    let drops = |target: BlockId| {
        f.blocks[target as usize].stmts.iter().any(|stmt| {
            matches!(stmt, Stmt::Drop(_) | Stmt::DropField(..) | Stmt::DropElem(..) | Stmt::DropElemField(..) | Stmt::DropValue(_))
        })
    };
    for join in &mut joins {
        if join.is_some_and(|(_, value, targets)| uses[value as usize] != 1 || targets.into_iter().any(drops)) {
            *join = None;
        }
    }
    let mut threaded = false;
    for block in 0..f.blocks.len() {
        let Term::Goto(target) = f.blocks[block].term else { continue };
        let Some(Some((slot, _, [yes, no]))) = joins.get(target as usize).copied() else { continue };
        let term = match f.blocks[block].stmts.last() {
            Some(Stmt::Store(stored, Operand::Const(Const::Bool(value)))) if *stored == slot => Term::Goto(if *value { yes } else { no }),
            Some(Stmt::Store(stored, condition @ Operand::Value(value))) if *stored == slot && compared[*value as usize] => {
                Term::Branch(condition.clone(), yes, no)
            }
            _ => continue,
        };
        f.blocks[block].term = term;
        threaded = true;
    }
    if threaded {
        remove_unreachable_blocks(f);
    }
}
