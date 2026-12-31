//! Loops which only put into a buffer, and so may keep its bytes, length and room in registers.
//!
//! The plan is derived from the actual MIR, like that of [`crate::byte_storage`], and changes nothing in it. A loop
//! qualifies for a buffer if its body names the slot for a put or a read of the handle alone. Then the handle is live
//! where the loop is entered, and only a put which grows the buffer moves the bytes or the room: no other name of the
//! buffer is valid while the loop may write it. A statement which this module does not know keeps the plain put.
use crate::loop_facts::{Cfg, direct_statement_slots, discover_loops};
use crate::{BlockId, Function, Operand, Rvalue, Slot, Stmt, ValueId};
use align_sema::Ty;
use std::collections::{BTreeMap, BTreeSet};

/// One buffer in the outermost loop which qualifies for it.
pub struct Cursor {
    pub slot: Slot,
    /// The blocks from which control enters the loop. The handle is loaded at the end of each.
    pub entries: Vec<BlockId>,
}

#[derive(Default)]
pub struct CursorPlan {
    cursors: Vec<Cursor>,
    puts: BTreeMap<ValueId, usize>,
}

impl CursorPlan {
    pub fn cursors(&self) -> &[Cursor] {
        &self.cursors
    }

    /// The cursor of the put which defines `value`.
    pub fn put(&self, value: ValueId) -> Option<usize> {
        self.puts.get(&value).copied()
    }
}

pub fn plan(f: &Function) -> CursorPlan {
    let mut plan = CursorPlan::default();
    let statements = || f.blocks.iter().flat_map(|block| &block.stmts);
    if !statements().any(|stmt| matches!(stmt, Stmt::Let(_, Rvalue::BufferPut { .. }))) {
        return plan;
    }
    let Some(cfg) = Cfg::build(f) else { return plan };
    let Some(loops) = discover_loops(f, &cfg) else { return plan };
    let is_buffer = |value: ValueId| f.value_tys.get(value as usize) == Some(&Ty::Buffer);
    // The outermost loop first. An inner one then finds its puts taken.
    for shape in loops.iter().rev() {
        let mut handles = BTreeMap::new();
        let mut puts: BTreeMap<Slot, Vec<ValueId>> = BTreeMap::new();
        let body = || shape.body.iter().filter_map(|&block| f.blocks.get(block as usize));
        for stmt in body().flat_map(|block| &block.stmts) {
            if let Stmt::Let(value, Rvalue::Load(slot)) = stmt
                && is_buffer(*value)
            {
                handles.insert(*value, *slot);
            }
        }
        let mut refused = BTreeSet::new();
        let mut known = true;
        for block in body() {
            for stmt in &block.stmts {
                match stmt {
                    Stmt::Let(_, Rvalue::Load(_)) => {}
                    Stmt::Let(value, Rvalue::BufferPut { buffer: Operand::Value(handle), .. }) => {
                        match handles.get(handle) {
                            Some(slot) if plan.puts.contains_key(value) => drop(refused.insert(*slot)),
                            Some(slot) => puts.entry(*slot).or_default().push(*value),
                            None => known = false,
                        }
                    }
                    Stmt::Let(_, Rvalue::BufferLen(_) | Rvalue::BufferBytes(_) | Rvalue::BufferCapacity(_)) => {}
                    _ => {
                        match named_slots(stmt) {
                            Some(slots) => refused.extend(slots),
                            None => known = false,
                        }
                        stmt.visit_operands(|operand| match operand {
                            Operand::Value(value) if is_buffer(*value) => match handles.get(value) {
                                Some(slot) => drop(refused.insert(*slot)),
                                None => known = false,
                            },
                            Operand::BorrowedPlace(place) => refused.extend([Some(place.slot), place.cleanup].into_iter().flatten()),
                            Operand::BorrowedElementPlace(place) => {
                                refused.extend([Some(place.base.slot), place.base.cleanup].into_iter().flatten())
                            }
                            Operand::BorrowedFixedElementPlace(place) => {
                                refused.extend([Some(place.base), place.cleanup].into_iter().flatten())
                            }
                            Operand::Value(_) | Operand::Const(_) | Operand::Arg(_) | Operand::BorrowedCleanupArg(_) => {}
                        });
                    }
                }
            }
            block.term.visit_operands(|operand| {
                if let Operand::Value(value) = operand
                    && is_buffer(*value)
                {
                    known = false;
                }
            });
        }
        if !known {
            continue;
        }
        let Some(preds) = cfg.preds.get(shape.header as usize) else { continue };
        let entries: Vec<_> = preds.iter().copied().filter(|pred| !shape.body.contains(pred)).collect();
        if entries.is_empty() {
            continue;
        }
        for (slot, values) in puts {
            if refused.contains(&slot) || f.slots.get(slot as usize) != Some(&Ty::Buffer) {
                continue;
            }
            plan.puts.extend(values.into_iter().map(|value| (value, plan.cursors.len())));
            plan.cursors.push(Cursor { slot, entries: entries.clone() });
        }
    }
    plan
}

/// The slots which a statement names besides those in its operands, or `None` for a statement which this module does
/// not know.
fn named_slots(stmt: &Stmt) -> Option<Vec<Slot>> {
    match stmt {
        Stmt::Let(
            _,
            Rvalue::BufferPut { .. }
            | Rvalue::BufferAppend { .. }
            | Rvalue::BufferAppendFilled { .. }
            | Rvalue::BytesSet { .. }
            | Rvalue::BytesFill { .. }
            | Rvalue::BytesCopyFrom { .. }
            | Rvalue::ArrayBuilderPush { .. }
            | Rvalue::ArrayBuilderLen(_)
            | Rvalue::BuilderWriteStr { .. }
            | Rvalue::BuilderWriteInt { .. }
            | Rvalue::BuilderWriteChar { .. }
            | Rvalue::BuilderLen(_),
        ) => Some(Vec::new()),
        _ => direct_statement_slots(stmt),
    }
}
