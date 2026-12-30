//! One copy of the cleanup which several exits of a function end with.
//!
//! Lowering writes the whole cleanup at each `return` and `?`. An exit drops the owners which are
//! live there, the newest first, so the cleanup of one exit is the end of the cleanup of the next.
//! This pass finds equal ends, as rustc does with its `DropTree`, and lets the exits jump into one
//! copy. An exit keeps its result in a slot meanwhile. Of a large result which is an `Err` built
//! here, only the error is kept, and the shared return builds the result again. Any other large
//! result keeps its own cleanup and return, because codegen builds it in the storage of the caller.

use super::*;
use align_hash::HashMap;

/// The most bytes of a result which goes through a slot as it is. Codegen copies larger ones as
/// blocks of memory (plan 377).
pub(super) const SMALL_RESULT: u64 = 64;

/// A statement of a cleanup, comparable between exits.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Step {
    Drop(Slot),
    DropField(Slot, Vec<u32>),
    DropValue(ValueId),
    ArenaEnd(ValueId),
    TgWait(ValueId),
    TgEnd(ValueId),
    Clear(Slot),
}

/// What the exits of one shared return keep in a slot.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kept {
    Nothing,
    Whole(Ty),
    Error(Ty),
}

/// Where a block of a cleanup goes on, by the classes of its successors.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Next {
    Return { kept: Kept, cleanup: bool },
    Goto(usize),
    Guard(Slot, usize, usize),
}

/// All blocks which do the same from here to the return.
struct Class {
    next: Next,
    member: BlockId,
    members: usize,
    /// Whether anything is left to do but to clear flags and return.
    works: bool,
    /// Whether it is nothing but a return.
    bare: bool,
}

/// The class of a block, and the block with the return which it reaches.
type Exit = (usize, BlockId);

/// The value which the last statement of a block loads for its guard, and the flag.
type Guard = (ValueId, Slot);

/// What one exit returns.
struct Leaf {
    /// The result, or of a large `Err` the error.
    value: Option<Operand>,
    cleanup: Option<Operand>,
    /// The large `Err` itself, which the shared return builds instead.
    built: Option<ValueId>,
}

/// The one copy of a class, and the slots which its return reads.
#[derive(Clone, Copy)]
struct Shared {
    block: BlockId,
    value: Option<Slot>,
    cleanup: Option<Slot>,
}

pub(super) fn share(f: &mut Function, small: impl Fn(Ty) -> bool) {
    let returns = f.blocks.iter().filter(|block| matches!(block.term, Term::Return(_) | Term::ReturnWithCleanup(_)));
    if returns.count() < 2 {
        return;
    }
    let errors = errors(f);
    let mut classes: Vec<Class> = Vec::new();
    let mut known: HashMap<(Vec<Step>, Next), usize> = HashMap::default();
    let mut leaves: HashMap<BlockId, Leaf> = HashMap::default();
    let mut exits: Vec<Option<Exit>> = vec![None; f.blocks.len()];
    // From the last block on, so that the end of a cleanup is known before what leads to it. A block
    // which jumps back finds nothing known there.
    for id in (0..f.blocks.len()).rev() {
        let block = &f.blocks[id];
        let Some((steps, guard)) = steps(block).filter(|_| id != f.entry as usize) else { continue };
        let exit = |target: BlockId| exits[target as usize];
        let (next, leaf) = match &block.term {
            Term::Return(_) | Term::ReturnWithCleanup(_) if guard.is_none() => {
                let Some((kept, leaf)) = leaf(f, &errors, &small, &block.term) else { continue };
                let cleanup = leaf.cleanup.is_some();
                leaves.insert(id as BlockId, leaf);
                (Next::Return { kept, cleanup }, id as BlockId)
            }
            Term::Goto(target) if guard.is_none() => {
                let Some((class, leaf)) = exit(*target) else { continue };
                if steps.is_empty() {
                    exits[id] = Some((class, leaf));
                    continue;
                }
                (Next::Goto(class), leaf)
            }
            Term::Branch(Operand::Value(condition), then_bb, else_bb) => {
                let Some((value, flag)) = guard else { continue };
                let (Some((live, leaf)), Some((dead, other))) = (exit(*then_bb), exit(*else_bb)) else { continue };
                if value != *condition || leaf != other || leaves[&leaf].reads(value) {
                    continue;
                }
                (Next::Guard(flag, live, dead), leaf)
            }
            _ => continue,
        };
        let works = steps.iter().any(|step| !matches!(step, Step::Clear(_))) || match next {
            Next::Return { .. } => false,
            Next::Goto(next) => classes[next].works,
            Next::Guard(_, live, dead) => classes[live].works || classes[dead].works,
        };
        let bare = steps.is_empty() && matches!(next, Next::Return { .. });
        let class = *known.entry((steps, next.clone())).or_insert_with(|| {
            classes.push(Class { next, member: id as BlockId, members: 0, works, bare });
            classes.len() - 1
        });
        classes[class].members += 1;
        exits[id] = Some((class, leaf));
    }
    // Shared is what several exits do, and all which follows it.
    let mut shared: Vec<bool> = classes.iter().map(|class| class.works && class.members > 1).collect();
    if !shared.contains(&true) {
        return;
    }
    for class in (0..classes.len()).rev() {
        match classes[class].next {
            _ if !shared[class] => {}
            Next::Return { .. } => {}
            Next::Goto(next) => shared[next] = true,
            Next::Guard(_, live, dead) => (shared[live], shared[dead]) = (true, true),
        }
    }
    let located = f.blocks.iter().any(|block| !block.stmt_lines.is_empty());
    let mut copies: Vec<Option<Shared>> = Vec::with_capacity(classes.len());
    for (class, Class { next, member, .. }) in classes.iter().enumerate() {
        // What follows a shared cleanup was classified before it, so its copy is there.
        copies.push(match *next {
            _ if !shared[class] => None,
            Next::Return { kept, cleanup } => Some(shared_return(f, *member, kept, cleanup, located)),
            Next::Goto(next) => copies[next].map(|next| {
                f.blocks[*member as usize].term = Term::Goto(next.block);
                Shared { block: *member, ..next }
            }),
            Next::Guard(_, live, dead) => copies[live].zip(copies[dead]).map(|(live, dead)| {
                if let Term::Branch(_, then_bb, else_bb) = &mut f.blocks[*member as usize].term {
                    (*then_bb, *else_bb) = (live.block, dead.block);
                }
                Shared { block: *member, ..dead }
            }),
        });
        if copies[class].is_some() {
            let block = &mut f.blocks[*member as usize];
            block.stmt_lines = lines(located, block.stmts.len());
        }
    }

    // An exit which only returns does not go to a shared return.
    let copy = |class: usize| copies[class].filter(|_| !classes[class].bare);

    for id in 0..exits.len() {
        if exits[id].is_some_and(|(class, _)| copy(class).is_some()) {
            continue;
        }
        // The shared copy to jump to, and what it wants to find in its slots.
        let enters = |target: BlockId| {
            let (class, leaf) = (*exits.get(target as usize)?)?;
            let copy = copy(class)?;
            let leaf = &leaves[&leaf];
            let store = |slot: Option<Slot>, value: &Option<Operand>| Some(Stmt::Store(slot?, value.clone()?));
            Some((copy.block, [store(copy.value, &leaf.value), store(copy.cleanup, &leaf.cleanup)]))
        };
        let mut term = std::mem::replace(&mut f.blocks[id].term, Term::Unreachable);
        if let Term::Goto(target) = &mut term {
            if let Some((copy, stores)) = enters(*target) {
                *target = copy;
                let block = &mut f.blocks[id];
                block.stmts.extend(stores.into_iter().flatten());
                if located {
                    block.stmt_lines.resize(block.stmts.len(), (0, 0));
                }
            }
        } else {
            let mut enter = |target: &mut BlockId| {
                if let Some((copy, stores)) = enters(*target) {
                    *target = f.blocks.len() as BlockId;
                    let stmts: Vec<_> = stores.into_iter().flatten().collect();
                    f.blocks.push(Block { id: *target, stmt_lines: lines(located, stmts.len()), stmts, term: Term::Goto(copy) });
                }
            };
            match &mut term {
                Term::Branch(_, then_bb, else_bb) => {
                    enter(then_bb);
                    enter(else_bb);
                }
                Term::StrMatch { cases, otherwise, .. } => {
                    cases.iter_mut().for_each(|(_, target)| enter(target));
                    enter(otherwise);
                }
                _ => {}
            }
        }
        f.blocks[id].term = term;
    }
    remove_unreachable_blocks(f);
    remove_unread_errors(f, leaves.values().filter_map(|leaf| leaf.built).collect());
}

/// A return which does the steps of `member` and then reads what the exits kept.
fn shared_return(f: &mut Function, member: BlockId, kept: Kept, cleanup: bool, located: bool) -> Shared {
    let mut stmts = f.blocks[member as usize].stmts.clone();
    let mut load = |f: &mut Function, ty: Ty| {
        let (slot, value) = (f.scratch_slot(ty), f.value(ty));
        stmts.push(Stmt::Let(value, Rvalue::Load(slot)));
        (slot, Operand::Value(value))
    };
    let kept_value = match kept {
        Kept::Nothing => None,
        Kept::Whole(ty) | Kept::Error(ty) => Some(load(f, ty)),
    };
    let flag = cleanup.then(|| load(f, Ty::Bool));
    let (value, mut returned) = kept_value.unzip();
    if let (Kept::Error(_), Some(error)) = (kept, &mut returned) {
        let result = f.value(f.ret);
        stmts.push(Stmt::Let(result, Rvalue::ResultErr(error.clone())));
        *error = Operand::Value(result);
    }
    let (cleanup, flag) = flag.unzip();
    let term = match (returned, flag) {
        (Some(returned), Some(flag)) => Term::ReturnWithCleanup(Box::new((returned, flag))),
        (returned, _) => Term::Return(returned),
    };
    let block = f.blocks.len() as BlockId;
    f.blocks.push(Block { id: block, stmt_lines: lines(located, stmts.len()), stmts, term });
    Shared { block, value, cleanup }
}

impl Leaf {
    fn reads(&self, value: ValueId) -> bool {
        [&self.value, &self.cleanup].into_iter().any(|read| matches!(read, Some(Operand::Value(read)) if *read == value))
    }
}

impl Function {
    fn scratch_slot(&mut self, ty: Ty) -> Slot {
        self.slots.push(ty);
        self.slot_align.push(None);
        (self.slots.len() - 1) as Slot
    }

    fn value(&mut self, ty: Ty) -> ValueId {
        self.value_tys.push(ty);
        (self.value_tys.len() - 1) as ValueId
    }
}

fn lines(located: bool, statements: usize) -> Vec<(u32, u32)> {
    if located { vec![(0, 0); statements] } else { Vec::new() }
}

/// The errors of the values which `ResultErr` builds.
fn errors(f: &Function) -> HashMap<ValueId, Operand> {
    let statements = f.blocks.iter().flat_map(|block| &block.stmts);
    statements
        .filter_map(|statement| match statement {
            Stmt::Let(value, Rvalue::ResultErr(error @ (Operand::Value(_) | Operand::Const(_)))) => Some((*value, error.clone())),
            _ => None,
        })
        .collect()
}

/// The cleanup of a block and the flag which its last statement loads for a guard, or `None` if the
/// block does anything else.
fn steps(block: &Block) -> Option<(Vec<Step>, Option<Guard>)> {
    let (guard, stmts) = match (block.stmts.split_last(), &block.term) {
        (Some((Stmt::Let(value, Rvalue::Load(flag)), rest)), Term::Branch(..)) => (Some((*value, *flag)), rest),
        _ => (None, &block.stmts[..]),
    };
    let steps = stmts.iter().map(|statement| {
        Some(match statement {
            Stmt::Drop(slot) => Step::Drop(*slot),
            Stmt::DropField(slot, path) => Step::DropField(*slot, path.clone()),
            Stmt::DropValue(Operand::Value(value)) => Step::DropValue(*value),
            Stmt::ArenaEnd(Operand::Value(arena)) => Step::ArenaEnd(*arena),
            Stmt::TgWait(Operand::Value(group)) => Step::TgWait(*group),
            Stmt::TgEnd(Operand::Value(group)) => Step::TgEnd(*group),
            Stmt::Store(flag, Operand::Const(Const::Bool(false))) => Step::Clear(*flag),
            _ => return None,
        })
    });
    Some((steps.collect::<Option<_>>()?, guard))
}

/// What an exit returns, if it is small enough for a slot.
fn leaf(f: &Function, errors: &HashMap<ValueId, Operand>, small: &impl Fn(Ty) -> bool, term: &Term) -> Option<(Kept, Leaf)> {
    let (returned, cleanup) = match term {
        Term::Return(None) => return Some((Kept::Nothing, Leaf { value: None, cleanup: None, built: None })),
        Term::Return(Some(returned)) => (returned, None),
        Term::ReturnWithCleanup(returned) => (&returned.0, Some(returned.1.clone())),
        _ => return None,
    };
    let ty_of = |operand: &Operand| match operand {
        Operand::Value(value) => f.value_tys.get(*value as usize).copied(),
        Operand::Const(Const::Int(_, ty) | Const::Float(_, ty)) => Some(*ty),
        Operand::Const(Const::Bool(_)) => Some(Ty::Bool),
        Operand::Const(Const::Char(_)) => Some(Ty::Char),
        _ => None,
    };
    let ty = ty_of(returned)?;
    if small(ty) {
        return Some((Kept::Whole(ty), Leaf { value: Some(returned.clone()), cleanup, built: None }));
    }
    let Operand::Value(value) = returned else { return None };
    let error = errors.get(value)?;
    // An error of any size: one more copy where a function fails costs less than its cleanup again.
    Some((Kept::Error(ty_of(error)?), Leaf { value: Some(error.clone()), cleanup, built: Some(*value) }))
}

/// Remove each of these values which nothing returns any more.
fn remove_unread_errors(f: &mut Function, built: std::collections::BTreeSet<ValueId>) {
    let read = read_values(f);
    for block in &mut f.blocks {
        let mut index = 0;
        while index < block.stmts.len() {
            if let Stmt::Let(value, Rvalue::ResultErr(_)) = &block.stmts[index]
                && built.contains(value)
                && !read[*value as usize]
            {
                block.stmts.remove(index);
                if index < block.stmt_lines.len() {
                    block.stmt_lines.remove(index);
                }
            } else {
                index += 1;
            }
        }
    }
}
