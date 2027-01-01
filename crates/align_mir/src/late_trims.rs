//! A trim is done in the only arm that reads it.
//!
//! `text := line.trim()` often stands before a condition which most lines fail, and LLVM moves no
//! call whose result several blocks read. This pass moves the trim and the store into its binding to
//! the beginning of the arm, and on through the next branches, while three things hold:
//!
//! - The binding is an immutable `str`, so its `let` is its only write, and everything else which
//!   names it is a load in a block that only the arm leads to. There is one that can be reached.
//! - The arm has no other predecessor, so it runs right after the block, with the same receiver.
//! - What the trim passes over writes no memory but whole local values, so the text and its bytes
//!   are the same. A trim itself writes nothing and cannot fail.

use super::*;

pub(super) fn place(f: &mut Function, immutable: impl Fn(Slot) -> bool) {
    let trims: Vec<(ValueId, Slot)> = f
        .blocks
        .iter()
        .flat_map(|block| block.stmts.windows(2))
        .filter_map(|pair| match pair {
            [Stmt::Let(value, Rvalue::StrTrim { .. }), Stmt::Store(slot, Operand::Value(stored))] if value == stored => Some((*value, *slot)),
            _ => None,
        })
        .filter(|&(_, slot)| immutable(slot))
        .collect();
    for (value, slot) in trims {
        // One that nobody reads has no arm of its own. Any arm would do, and that of a failed check
        // must hold nothing else.
        let Some(readers) = readers(f, value, slot).filter(|readers| reaches(f, None, readers)) else { continue };
        let is_trim = |stmt: &Stmt| matches!(stmt, Stmt::Let(defined, _) if *defined == value);
        let Some(mut place) = f.blocks.iter().find_map(|block| Some((block.id, block.stmts.iter().position(is_trim)?))) else { continue };
        while let Some(arm) = arm(f, place, &readers) {
            let (from, at) = (&mut f.blocks[place.0 as usize], place.1);
            let located = from.stmt_lines.len() == from.stmts.len();
            let stmts: Vec<_> = from.stmts.drain(at..at + 2).collect();
            let lines: Vec<_> = if located { from.stmt_lines.drain(at..at + 2).collect() } else { Vec::new() };
            let to = &mut f.blocks[arm as usize];
            // A build without lines has none anywhere, and a block may have fewer than statements.
            if located && to.stmt_lines.len() == to.stmts.len() {
                to.stmt_lines.splice(0..0, lines);
            }
            to.stmts.splice(0..0, stmts);
            place = (arm, 0);
        }
    }
}

/// The blocks which load `slot`, or `None` if anything else than its store and loads names it, or
/// if anything else than the store reads `value`.
fn readers(f: &Function, value: ValueId, slot: Slot) -> Option<Vec<BlockId>> {
    let (mut blocks, mut writes, mut uses) = (Vec::new(), 0, 0);
    let mut named = false;
    let mut visit = |operand: &Operand| match operand {
        Operand::Value(used) => uses += usize::from(*used == value),
        Operand::Arg(_) | Operand::BorrowedCleanupArg(_) | Operand::Const(_) => {}
        Operand::BorrowedPlace(place) => named |= place.slot == slot,
        Operand::BorrowedFixedElementPlace(place) => named |= place.base == slot,
        Operand::BorrowedElementPlace(place) => named |= place.base.slot == slot,
    };
    for block in &f.blocks {
        for stmt in &block.stmts {
            stmt.visit_operands(&mut visit);
            match stmt {
                Stmt::Let(_, Rvalue::Load(read)) if *read == slot => blocks.push(block.id),
                Stmt::Store(written, _) if *written == slot => writes += 1,
                _ => {}
            }
        }
        block.term.visit_operands(&mut visit);
    }
    (!named && writes == 1 && uses == 1).then_some(blocks)
}

/// The successor which alone leads to all readers, if the trim may move there.
fn arm(f: &Function, (block, at): (BlockId, usize), readers: &[BlockId]) -> Option<BlockId> {
    let from = f.blocks.get(block as usize)?;
    if readers.contains(&block) || !from.stmts[at + 2..].iter().all(|stmt| passes_over(f, stmt)) {
        return None;
    }
    let arms = match from.term {
        Term::Branch(_, yes, no) if yes != no => [Some(yes), Some(no)],
        _ => return None,
    };
    arms.into_iter().flatten().find(|&arm| {
        let entries = f.blocks.iter().flat_map(|block| byte_ranges::successors(&block.term)).filter(|&to| to == arm).count();
        arm != f.entry && entries == 1 && !reaches(f, Some(arm), readers)
    })
}

/// Whether the entry reaches one of `targets`, on a way around `avoided` if there is one.
fn reaches(f: &Function, avoided: Option<BlockId>, targets: &[BlockId]) -> bool {
    let mut seen = vec![false; f.blocks.len()];
    if let Some(avoided) = avoided {
        seen[avoided as usize] = true;
    }
    let mut pending = vec![f.entry];
    while let Some(block) = pending.pop() {
        if std::mem::replace(&mut seen[block as usize], true) {
            continue;
        }
        if targets.contains(&block) {
            return true;
        }
        match decided(f, block) {
            Some(target) => pending.push(target),
            None => pending.extend(byte_ranges::successors(&f.blocks[block as usize].term)),
        }
    }
    false
}

/// Where a block goes on which ends a condition early: `a && b` stores `false` where `a` fails, and
/// the block where both ways meet does nothing but branch on it.
fn decided(f: &Function, block: BlockId) -> Option<BlockId> {
    let block = &f.blocks[block as usize];
    let (Term::Goto(meeting), Some(Stmt::Store(flag, Operand::Const(Const::Bool(known))))) = (&block.term, block.stmts.last()) else {
        return None;
    };
    let meeting = &f.blocks[*meeting as usize];
    match (meeting.stmts.as_slice(), &meeting.term) {
        ([Stmt::Let(loaded, Rvalue::Load(slot))], Term::Branch(Operand::Value(condition), yes, no)) if slot == flag && loaded == condition => {
            Some(if *known { *yes } else { *no })
        }
        _ => None,
    }
}

/// Whether a statement leaves the bytes of every text as they are. Any other is not passed.
fn passes_over(f: &Function, stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Let(_, rvalue) => matches!(
            rvalue,
            Rvalue::Load(_)
                | Rvalue::Use(_)
                | Rvalue::Un(..)
                | Rvalue::Bin(..)
                | Rvalue::Cast { .. }
                | Rvalue::StrLit(_)
                | Rvalue::StrTrim { .. }
                | Rvalue::StrIsTrimmed { .. }
                | Rvalue::StrPredicate { .. }
                | Rvalue::SliceLen(_)
                | Rvalue::SliceIndex(..)
                | Rvalue::SubSlice { .. }
                | Rvalue::OptionIsSome(_)
                | Rvalue::OptionUnwrap(_)
        ),
        // Of a view this is the header, and of a fixed array it would be the bytes.
        Stmt::Store(slot, _) => matches!(
            f.slots.get(*slot as usize),
            Some(Ty::Bool | Ty::Int(_) | Ty::Float(_) | Ty::Str | Ty::Slice(_))
        ),
        _ => false,
    }
}
