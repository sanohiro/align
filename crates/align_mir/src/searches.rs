//! Plan 502. Searches for one byte from a moving place to the end of a text, like that of a loop over lines:
//! `text[at..text.len()].find("\n")`. Each of them waits for the one before, since `at` comes from it. If the loop leaves
//! the text as it is, the places can be found ahead, and the next search takes one from a list.
//!
//! The plan is derived from the actual MIR, like that of [`crate::cursor`], and changes nothing in it.
use crate::loop_facts::{Cfg, discover_loops};
use crate::{BlockId, Function, Operand, Program, Rvalue, Slot, Stmt, ValueId, nests};
use align_ast::BinOp;
use align_sema::{Ty, expand_tagged_ty, scalar_to_ty};
use std::collections::{BTreeMap, BTreeSet};

pub struct Search {
    /// The whole text.
    pub text: Operand,
    /// Where the searched part begins. That ends with the text.
    pub start: Operand,
    pub byte: u8,
    /// The blocks from which control enters the loop. The list is empty at the end of each.
    pub entries: Vec<BlockId>,
    /// Which list of the function it uses, below [`MOST`].
    pub list: usize,
}

/// The lists of a function. Each takes 824 bytes of its frame, so without a bound the number of its loops would decide how
/// deep a recursion reaches. Loops of which none runs inside of the other take turns with the same ones.
const MOST: usize = 4;

/// A loop with lists, and which ones.
struct Taken<'a> {
    body: &'a BTreeSet<BlockId>,
    entries: Vec<BlockId>,
    lists: Vec<usize>,
}

impl Taken<'_> {
    /// Whether a list could be in use in this loop when control enters the other one, or is emptied for both at once.
    fn meets(&self, body: &BTreeSet<BlockId>, entries: &[BlockId]) -> bool {
        entries.iter().any(|entry| self.body.contains(entry) || self.entries.contains(entry))
            || self.entries.iter().any(|entry| body.contains(entry))
            || !self.body.is_disjoint(body)
    }
}

/// The searches of a function by the value which each defines.
pub fn plan(program: &Program, f: &Function) -> BTreeMap<ValueId, Search> {
    let mut plan = BTreeMap::new();
    let is_search = |stmt: &Stmt| matches!(stmt, Stmt::Let(_, Rvalue::StrPredicate { kind: align_sema::hir::StrPredKind::Find, .. }));
    if !f.blocks.iter().flat_map(|block| &block.stmts).any(is_search) {
        return plan;
    }
    let Some(cfg) = Cfg::build(f) else { return plan };
    let Some(loops) = discover_loops(f, &cfg) else { return plan };
    let mut seen = vec![false; f.blocks.len()];
    let mut taken: Vec<Taken> = Vec::new();
    // The innermost loop first.
    for shape in &loops {
        let body = || shape.body.iter().filter_map(|&block| f.blocks.get(block as usize));
        let mut found = Vec::new();
        let mut values = BTreeMap::new();
        for block in body() {
            for stmt in &block.stmts {
                if let Stmt::Let(value, rvalue) = stmt {
                    values.insert(*value, rvalue);
                    if is_search(stmt) && !seen.get(block.id as usize).copied().unwrap_or(true) {
                        found.push((*value, rvalue));
                    }
                }
            }
        }
        for block in body() {
            if let Some(seen) = seen.get_mut(block.id as usize) {
                *seen = true;
            }
        }
        if found.is_empty() {
            continue;
        }
        let Some(written) = written_slots(program, f, body().flat_map(|block| &block.stmts)) else { continue };
        let entries: Vec<_> = cfg.preds.get(shape.header as usize).into_iter().flatten().copied().filter(|pred| !shape.body.contains(pred)).collect();
        let mut free = (0..MOST).filter(|list| !taken.iter().any(|other| other.lists.contains(list) && other.meets(&shape.body, &entries)));
        let mut lists = Vec::new();
        for (value, rvalue) in found {
            let Some((text, start, byte)) = parts(f, &values, rvalue, &written) else { continue };
            let Some(list) = free.next() else { break };
            lists.push(list);
            plan.insert(value, Search { text, start, byte, entries: entries.clone(), list });
        }
        drop(free);
        taken.push(Taken { body: &shape.body, entries, lists });
    }
    plan
}

/// The text, the start and the byte of a search from a place which the loop moves to the end of a text which it keeps.
fn parts(f: &Function, values: &BTreeMap<ValueId, &Rvalue>, rvalue: &Rvalue, written: &[Slot]) -> Option<(Operand, Operand, u8)> {
    let def = |operand: &Operand| if let Operand::Value(value) = operand { values.get(value).copied() } else { None };
    let loaded = |operand: &Operand| {
        let mut rvalue = def(operand)?;
        while let Rvalue::Use(inner) = rvalue {
            rvalue = def(inner)?;
        }
        if let Rvalue::Load(slot) = rvalue { Some(*slot) } else { None }
    };
    let Rvalue::StrPredicate { haystack, needle, .. } = rvalue else { return None };
    let (Rvalue::StrLit(needle), Rvalue::SubSlice { base, start, len, .. }) = (def(needle)?, def(haystack)?) else { return None };
    let &[byte] = needle.as_bytes() else { return None };
    let Rvalue::Bin(BinOp::Sub, end, from) = def(len)? else { return None };
    let Rvalue::SliceLen(whole) = def(end)? else { return None };
    let text = loaded(base)?;
    let same = matches!((from, start), (Operand::Value(a), Operand::Value(b)) if a == b);
    let keeps = f.operand_ty(base) == Ty::Str && matches!(f.slots.get(text as usize), Some(Ty::Str | Ty::String)) && !written.contains(&text);
    (keeps && same &&  loaded(whole) == Some(text) && written.contains(&loaded(start)?)).then(|| (base.clone(), start.clone(), byte))
}

/// The slots which the statements of a loop write, or `None` if they may write the bytes of a text. No text which is in use
/// changes, unless it is a view of bytes which another view can write. So no statement may have such a view or anything
/// that is not known to have none, except for the ones which only read.
fn written_slots<'a>(program: &Program, f: &Function, stmts: impl Iterator<Item = &'a Stmt>) -> Option<Vec<Slot>> {
    let mut written = Vec::new();
    for stmt in stmts {
        let slots = nests::written_in_place(f, stmt)?;
        let reads = match stmt {
            Stmt::Let(_, rvalue) => matches!(
                rvalue,
                Rvalue::Load(_)
                    | Rvalue::Use(_)
                    | Rvalue::Un(..)
                    | Rvalue::Bin(..)
                    | Rvalue::Cast { .. }
                    | Rvalue::SliceLen(_)
                    | Rvalue::SliceIndex(..)
                    | Rvalue::SubSlice { .. }
            ),
            Stmt::Store(..) | Stmt::StoreField(..) | Stmt::Drop(_) | Stmt::DropField(..) | Stmt::DropFlagInit(_) | Stmt::DropFlagMoveOut { .. } => false,
            Stmt::NullTupleField(..) | Stmt::NullStructField(..) => false,
            _ => return None,
        };
        let mut safe = reads || slots.iter().all(|&slot| f.slots.get(slot as usize).is_some_and(|&ty| has_no_view(program, ty, 0)));
        stmt.visit_operands(|operand| {
            safe &= reads || has_no_view(program, f.operand_ty(operand), 0);
            // It may be lent to be written.
            if let Operand::BorrowedPlace(place) = operand {
                written.push(place.slot);
            }
        });
        if !safe {
            return None;
        }
        written.extend(slots);
    }
    Some(written)
}

/// Whether a value of this type has no view in it which can write bytes, and no handle or function behind which one could be.
fn has_no_view(program: &Program, ty: Ty, depth: usize) -> bool {
    let inner = |scalar| has_no_view(program, scalar_to_ty(scalar), depth + 1);
    if depth > 8 {
        return false;
    }
    match expand_tagged_ty(ty, &program.tagged_types) {
        Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Unit | Ty::Str | Ty::String | Ty::Builder => true,
        Ty::Option(some) | Ty::DynArray(some) | Ty::ArrayBuilder(some) => inner(some),
        Ty::Result(ok, err) => inner(ok) && inner(err),
        Ty::Struct(id) | Ty::DynStructArray(id, _) => {
            program.structs.get(id as usize).is_some_and(|def| def.fields.iter().all(|field| has_no_view(program, field.ty, depth + 1)))
        }
        Ty::Tuple(id) => program.tuples.get(id as usize).is_some_and(|def| def.elems.iter().copied().all(inner)),
        Ty::Enum(id) => program.enums.get(id as usize).is_some_and(|def| {
            def.variants.iter().all(|variant| variant.payload.iter().copied().all(inner))
        }),
        _ => false,
    }
}
