//! Loops which only extend a buffer or a builder, and so may keep its address, length and room in registers.
//!
//! The plan is derived from the actual MIR, like that of [`crate::byte_storage`], and changes nothing in it. A loop
//! qualifies for an owner if its body names the slot for a write behind the last byte or a read of the handle alone.
//! Then the handle is live where the loop is entered, and only those writes move the address, the length or the room: no
//! other name of it is valid while the loop may write it. After a write which the runtime does, the length is what it
//! returned, and the others are loaded again. A statement which this module does not know keeps the plain form.
use crate::loop_facts::{Cfg, direct_statement_slots, discover_loops};
use crate::{BlockId, Const, Function, Operand, Rvalue, Slot, Stmt, ValueId};
use align_ast::BinOp;
use align_sema::{IntTy, Ty};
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
    parts: BTreeMap<ValueId, u64>,
}

impl CursorPlan {
    pub fn cursors(&self) -> &[Cursor] {
        &self.cursors
    }

    /// The cursor of the write which defines `value`.
    pub fn cursor(&self, value: ValueId) -> Option<usize> {
        self.writes.get(&value).copied()
    }

    /// The number of bytes of a part such as `text[at..at + 3]`, if a program writes as many by itself.
    pub fn part(&self, text: &Operand) -> Option<u64> {
        if let Operand::Value(value) = text { self.parts.get(value).copied() } else { None }
    }
}

/// A literal or a part of a text which a program writes into a buffer or builder by itself takes no more bytes than this.
pub const SHORT_TEXT: usize = 32;
const LONGEST: i128 = SHORT_TEXT as i128;

/// The owner which a statement writes behind the last byte of, and whether the program does so by itself while there
/// is room. `short` says it of a text.
fn write(rvalue: &Rvalue, short: impl Fn(&Operand) -> bool) -> Option<(&Operand, bool)> {
    match rvalue {
        Rvalue::BufferPut { buffer: owner, .. }
        | Rvalue::ArrayBuilderPush { builder: owner, .. }
        | Rvalue::ArrayBuilderPushStr { builder: owner, .. }
        | Rvalue::BuilderWriteChar(owner, _) => Some((owner, true)),
        Rvalue::BuilderWriteStr(owner, text) => Some((owner, short(text))),
        Rvalue::BufferAppend { buffer: owner, data } => Some((owner, short(data))),
        Rvalue::BufferAppendFilled { buffer: owner, .. }
        | Rvalue::ArrayBuilderAppend { builder: owner, .. }
        | Rvalue::BuilderWriteInt(owner, _)
        | Rvalue::BuilderWriteBool(owner, _)
        | Rvalue::BuilderWriteFloat(owner, _) => Some((owner, false)),
        _ => None,
    }
}

fn is_owner(ty: Ty) -> bool {
    matches!(ty, Ty::Buffer | Ty::Builder) || ty.array_builder_element().is_some()
}

/// The parts of texts and bytes from a place to one which is 1 to [`SHORT_TEXT`] behind it. The checks in front of such a
/// part have seen that its end is not before its start, so the sum did not wrap.
fn parts(f: &Function) -> BTreeMap<ValueId, u64> {
    /// A value, a literal, or what a slot held between two writes.
    #[derive(Clone, Copy, PartialEq)]
    enum Place {
        Value(ValueId),
        Literal(i128),
        Slot(Slot, usize),
    }
    let mut places = BTreeMap::new();
    let (mut ends, mut lengths, mut parts) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
    // Values are defined before they are used, in the block or in one which a lower number need not have. What is not
    // known yet stays a call.
    let mut writes = 0;
    for block in &f.blocks {
        // Another block may have written each slot.
        writes += 1;
        for stmt in &block.stmts {
            let Stmt::Let(value, rvalue) = stmt else {
                writes += 1;
                continue;
            };
            let place = |operand: &Operand| match operand {
                Operand::Value(value) => places.get(value).copied().or(Some(Place::Value(*value))),
                Operand::Const(Const::Int(value, _)) => Some(Place::Literal(*value)),
                _ => None,
            };
            match rvalue {
                Rvalue::Load(slot) => {
                    places.insert(*value, Place::Slot(*slot, writes));
                }
                Rvalue::Bin(BinOp::Add, start, Operand::Const(Const::Int(count @ 1..=LONGEST, _))) => {
                    if let Some(start) = place(start) {
                        ends.insert(*value, (start, *count as u64));
                    }
                }
                Rvalue::Bin(BinOp::Sub, Operand::Const(Const::Int(end, _)), Operand::Const(Const::Int(start, _))) => {
                    if let Some(count @ 1..=LONGEST) = end.checked_sub(*start) {
                        lengths.insert(*value, count as u64);
                    }
                }
                Rvalue::Bin(BinOp::Sub, Operand::Value(end), start) => {
                    if let Some(&(from, count)) = ends.get(end)
                        && place(start) == Some(from)
                    {
                        lengths.insert(*value, count);
                    }
                }
                Rvalue::SubSlice { len: Operand::Value(len), elem: Ty::Int(IntTy { bits: 8, .. }), .. } => {
                    parts.extend(lengths.get(len).map(|&count| (*value, count)));
                }
                // A call may write what the function has lent.
                Rvalue::Use(_) | Rvalue::Un(..) | Rvalue::Bin(..) | Rvalue::Cast { .. } | Rvalue::SliceLen(_) | Rvalue::SliceIndex(..) => {}
                _ => writes += 1,
            }
        }
    }
    parts
}

pub fn plan(f: &Function) -> CursorPlan {
    let mut plan = CursorPlan::default();
    let rvalues = || {
        f.blocks.iter().flat_map(|block| &block.stmts).filter_map(|stmt| match stmt {
            Stmt::Let(value, rvalue) => Some((*value, rvalue)),
            _ => None,
        })
    };
    if !rvalues().any(|(_, rvalue)| write(rvalue, |_| true).is_some()) {
        return plan;
    }
    plan.parts = parts(f);
    let texts: BTreeSet<_> = rvalues()
        .filter(|(_, rvalue)| matches!(rvalue, Rvalue::StrLit(text) if text.len() <= SHORT_TEXT))
        .map(|(value, _)| value)
        .chain(plan.parts.keys().copied())
        .collect();
    let write = |rvalue| write(rvalue, |text| matches!(text, Operand::Value(value) if texts.contains(value)));
    if !rvalues().any(|(_, rvalue)| matches!(write(rvalue), Some((_, true)))) {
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
        let mut writes: BTreeMap<Slot, Vec<(ValueId, bool)>> = BTreeMap::new();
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
                        | Rvalue::ArrayBuilderRead { .. }
                        | Rvalue::BuilderLen(_)
                        | Rvalue::BuilderBytes(_),
                    ) => {}
                    Stmt::Let(value, rvalue) if let Some((owner, by_itself)) = write(rvalue) => {
                        stmt.visit_operands(|operand| {
                            if !std::ptr::eq(operand, owner) {
                                refuse(operand);
                            }
                        });
                        match owner {
                            Operand::Value(handle) if let Some(Some(slot)) = handles.get(handle) => {
                                // Taken by the loop around this one.
                                if plan.writes.contains_key(value) {
                                    named.push(*slot);
                                } else {
                                    writes.entry(*slot).or_default().push((*value, by_itself));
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
            if refused.contains(&slot)
                || !f.slots.get(slot as usize).is_some_and(|ty| is_owner(*ty))
                || !values.iter().any(|(_, by_itself)| *by_itself)
            {
                continue;
            }
            plan.writes.extend(values.into_iter().map(|(value, _)| (value, plan.cursors.len())));
            plan.cursors.push(Cursor { slot, entries: entries.clone() });
        }
    }
    plan
}

/// The slots which a statement names besides those in its operands, or `None` for a statement which this module does
/// not know. The fields are written out, so that a new one has to be looked at here.
pub(crate) fn named_slots(stmt: &Stmt) -> Option<Vec<Slot>> {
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
        | Rvalue::BuilderLen(_)
        | Rvalue::BuilderBytes(_)
        | Rvalue::BuilderToString(_)
        | Rvalue::Template(_, _)
        | Rvalue::StrClone(_)
        | Rvalue::CloneIn { value: _, handle: _ }
        | Rvalue::StrSplit { source: _, separator: _ }
        | Rvalue::StrPredicate { kind: _, haystack: _, needle: _ }
        | Rvalue::StrTrim { kind: _, recv: _ }
        | Rvalue::StrIsTrimmed { kind: _, recv: _ }
        | Rvalue::Utf8Valid { data: _ }
        | Rvalue::JsonDocKind { doc: _ }
        | Rvalue::JsonDocLen { doc: _ }
        | Rvalue::HeapAlloc(_, _)
        | Rvalue::HeapAllocBuf { count: _, elem: _ }
        | Rvalue::ArenaAlloc { handle: _, count: _, elem: _ } => Vec::new(),
        _ => return direct_statement_slots(stmt),
    })
}
