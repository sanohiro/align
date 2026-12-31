//! Loops which only extend a buffer or an array builder, and so may keep its address, length and room in registers.
//!
//! The plan is derived from the actual MIR, like that of [`crate::byte_storage`], and changes nothing in it. A loop
//! qualifies for an owner if its body names the slot for a put, a push or a read of the handle alone. Then the handle is
//! live where the loop is entered, and only a put or push which grows the owner moves the address or the room: no other
//! name of it is valid while the loop may write it. A statement which this module does not know keeps the plain form.
use crate::loop_facts::{Cfg, direct_statement_slots, discover_loops};
use crate::{BlockId, Function, Operand, Rvalue, Slot, Stmt, ValueId};
use align_sema::Ty;
use std::collections::{BTreeMap, BTreeSet};

/// One buffer or builder in the outermost loop which qualifies for it.
pub struct Cursor {
    pub slot: Slot,
    /// The blocks from which control enters the loop. The handle is loaded at the end of each.
    pub entries: Vec<BlockId>,
}

#[derive(Default)]
pub struct CursorPlan {
    cursors: Vec<Cursor>,
    writes: BTreeMap<ValueId, usize>,
}

impl CursorPlan {
    pub fn cursors(&self) -> &[Cursor] {
        &self.cursors
    }

    /// The cursor of the put or push which defines `value`.
    pub fn cursor(&self, value: ValueId) -> Option<usize> {
        self.writes.get(&value).copied()
    }
}

/// The handle which a put or push extends, and what it writes.
fn write(rvalue: &Rvalue) -> Option<(&Operand, &Operand)> {
    match rvalue {
        Rvalue::BufferPut { buffer: owner, value, .. }
        | Rvalue::ArrayBuilderPush { builder: owner, value, .. }
        | Rvalue::ArrayBuilderPushStr { builder: owner, value } => Some((owner, value)),
        _ => None,
    }
}

fn is_owner(ty: Ty) -> bool {
    ty == Ty::Buffer || ty.array_builder_element().is_some()
}

pub fn plan(f: &Function) -> CursorPlan {
    let mut plan = CursorPlan::default();
    let statements = || f.blocks.iter().flat_map(|block| &block.stmts);
    if !statements().any(|stmt| matches!(stmt, Stmt::Let(_, rvalue) if write(rvalue).is_some())) {
        return plan;
    }
    let Some(cfg) = Cfg::build(f) else { return plan };
    let Some(loops) = discover_loops(f, &cfg) else { return plan };
    let is_handle = |value: ValueId| f.value_tys.get(value as usize).is_some_and(|ty| is_owner(*ty));
    // The outermost loop first. An inner one then finds its writes taken.
    for shape in loops.iter().rev() {
        // The handles which the body defines, with the slot of a loaded one. Another one belongs to another owner:
        // to take it out of a slot the statement would have to name the slot.
        let mut handles = BTreeMap::new();
        let mut writes: BTreeMap<Slot, Vec<ValueId>> = BTreeMap::new();
        let body = || shape.body.iter().filter_map(|&block| f.blocks.get(block as usize));
        for stmt in body().flat_map(|block| &block.stmts) {
            if let Stmt::Let(value, rvalue) = stmt
                && is_handle(*value)
            {
                handles.insert(*value, if let Rvalue::Load(slot) = rvalue { Some(*slot) } else { None });
            }
        }
        let mut refused = BTreeSet::new();
        // Two flags, because the closure below holds the first.
        let (mut strange_handle, mut strange_statement) = (false, false);
        for block in body() {
            // A handle from outside of the loop could be that of any slot.
            let mut refuse = |operand: &Operand| match operand {
                Operand::Value(value) if is_handle(*value) => match handles.get(value) {
                    Some(slot) => refused.extend(slot),
                    None => strange_handle = true,
                },
                Operand::BorrowedPlace(place) => refused.extend([Some(place.slot), place.cleanup].into_iter().flatten()),
                Operand::BorrowedElementPlace(place) => {
                    refused.extend([Some(place.base.slot), place.base.cleanup].into_iter().flatten())
                }
                Operand::BorrowedFixedElementPlace(place) => {
                    refused.extend([Some(place.base), place.cleanup].into_iter().flatten())
                }
                Operand::Value(_) | Operand::Const(_) | Operand::Arg(_) | Operand::BorrowedCleanupArg(_) => {}
            };
            let mut named = Vec::new();
            for stmt in &block.stmts {
                match stmt {
                    Stmt::Let(_, Rvalue::Load(_)) => {}
                    Stmt::Let(
                        _,
                        Rvalue::BufferLen(_)
                        | Rvalue::BufferBytes(_)
                        | Rvalue::BufferCapacity(_)
                        | Rvalue::ArrayBuilderLen(_)
                        | Rvalue::ArrayBuilderRead { .. },
                    ) => {}
                    Stmt::Let(value, rvalue) if let Some((owner, written)) = write(rvalue) => {
                        refuse(written);
                        match owner {
                            Operand::Value(handle) if let Some(Some(slot)) = handles.get(handle) => {
                                // Taken by the loop around this one.
                                if plan.writes.contains_key(value) {
                                    named.push(*slot);
                                } else {
                                    writes.entry(*slot).or_default().push(*value);
                                }
                            }
                            _ => refuse(owner),
                        }
                    }
                    _ => {
                        match named_slots(stmt) {
                            Some(slots) => named.extend(slots),
                            None => strange_statement = true,
                        }
                        stmt.visit_operands(&mut refuse);
                    }
                }
            }
            block.term.visit_operands(&mut refuse);
            refused.extend(named);
        }
        if strange_handle || strange_statement {
            continue;
        }
        let Some(preds) = cfg.preds.get(shape.header as usize) else { continue };
        let entries: Vec<_> = preds.iter().copied().filter(|pred| !shape.body.contains(pred)).collect();
        if entries.is_empty() {
            continue;
        }
        for (slot, values) in writes {
            if refused.contains(&slot) || !f.slots.get(slot as usize).is_some_and(|ty| is_owner(*ty)) {
                continue;
            }
            plan.writes.extend(values.into_iter().map(|value| (value, plan.cursors.len())));
            plan.cursors.push(Cursor { slot, entries: entries.clone() });
        }
    }
    plan
}

/// The slots which a statement names besides those in its operands, or `None` for a statement which this module does
/// not know. The fields are written out, so that a new one has to be looked at here.
fn named_slots(stmt: &Stmt) -> Option<Vec<Slot>> {
    let Stmt::Let(_, rvalue) = stmt else { return direct_statement_slots(stmt) };
    Some(match rvalue {
        Rvalue::StrParseI64 { input: _, out }
        | Rvalue::BytesAsStr { bytes: _, out }
        | Rvalue::JsonDocGet { doc: _, key: _, out }
        | Rvalue::JsonDocAt { doc: _, index: _, out }
        | Rvalue::JsonDocKey { doc: _, index: _, out }
        | Rvalue::JsonDocAsStr { doc: _, out }
        | Rvalue::JsonDocAsScalar { scalar: _, doc: _, out } => vec![*out],
        Rvalue::BufferNew { capacity: _, fill: _, alignment: _, pages: _ }
        | Rvalue::BufferPut { buffer: _, value: _, scalar: _, be: _ }
        | Rvalue::BufferAppend { buffer: _, data: _ }
        | Rvalue::BufferAppendFilled { buffer: _, length: _, value: _ }
        | Rvalue::BytesSet { bytes: _, offset: _, value: _, scalar: _, be: _ }
        | Rvalue::BytesFill { bytes: _, value: _, scalar: _, be: _ }
        | Rvalue::BytesCopyFrom { dst: _, src: _ }
        | Rvalue::ArrayBuilderNew { elem: _, region: _, capacity: _ }
        | Rvalue::ArrayBuilderPush { builder: _, value: _, scalar: _ }
        | Rvalue::ArrayBuilderPushStr { builder: _, value: _ }
        | Rvalue::ArrayBuilderAppend { builder: _, data: _ }
        | Rvalue::ArrayBuilderBuild { builder: _ }
        | Rvalue::ArrayBuilderLen(_)
        | Rvalue::BuilderNew { capacity: _ }
        | Rvalue::BuilderWriteStr(_, _)
        | Rvalue::BuilderWriteInt(_, _)
        | Rvalue::BuilderWriteBool(_, _)
        | Rvalue::BuilderWriteChar(_, _)
        | Rvalue::BuilderWriteFloat(_, _)
        | Rvalue::BuilderWritePair(_, _, _)
        | Rvalue::BuilderWriteStrIntStr(_, _, _, _)
        | Rvalue::BuilderLen(_)
        | Rvalue::BuilderBytes(_)
        | Rvalue::BuilderToString(_)
        | Rvalue::Template(_, _)
        | Rvalue::StrClone(_)
        | Rvalue::CloneIn { value: _, handle: _ }
        | Rvalue::StrSplit { source: _, separator: _ }
        | Rvalue::StrPredicate { kind: _, haystack: _, needle: _ }
        | Rvalue::StrFinderNew { needle: _ }
        | Rvalue::StrFinderFind { plan: _, haystack: _ }
        | Rvalue::StrTrim { kind: _, recv: _ }
        | Rvalue::Utf8Valid { data: _ }
        | Rvalue::JsonDocKind { doc: _ }
        | Rvalue::JsonDocLen { doc: _ }
        | Rvalue::HeapAlloc(_, _)
        | Rvalue::HeapAllocBuf { count: _, elem: _ }
        | Rvalue::ArenaAlloc { handle: _, count: _, elem: _ } => Vec::new(),
        _ => return direct_statement_slots(stmt),
    })
}
