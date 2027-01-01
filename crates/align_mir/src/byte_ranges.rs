//! Remove byte-read guards only after proving the original reached edge safe.
//! This pass consumes actual MIR, never serialized optimizer metadata. Unknown
//! operations, mutable parameter aliases and ambiguous recurrences keep the guard.
use crate::{
    BlockId, Const, DirectCall, Function, Operand, RuntimeKey, Rvalue, Slot, Stmt, Term, ValueId,
};
use align_ast::BinOp;
use align_sema::{IntTy, Scalar, Ty};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

/// One byte-read guard this invocation proved and removed. The record is passed directly to the
/// immediately following `loop_facts` invocation; it is not MIR and is never serialized.
#[derive(Clone, Debug)]
pub struct EliminatedReadGuard {
    pub(crate) loop_header: BlockId,
    pub(crate) read: ValueId,
    pub(crate) bytes: Operand,
    pub(crate) start: Operand,
    pub(crate) end: Operand,
    pub(crate) len: Operand,
    pub(crate) scalar: Ty,
}

struct SafeGuard {
    ok: BlockId,
    proof: EliminatedReadGuard,
}

fn integer() -> Ty {
    Ty::Int(IntTy {
        bits: 64,
        signed: true,
    })
}
fn bytes() -> Ty {
    Ty::Slice(Scalar::Int(IntTy {
        bits: 8,
        signed: false,
    }))
}
fn literal(op: &Operand, n: i128) -> bool {
    matches!(op, Operand::Const(Const::Int(value, ty)) if *value == n && *ty == integer())
}

fn same(a: &Operand, b: &Operand) -> bool {
    matches!((a, b), (Operand::Value(left), Operand::Value(right)) if left == right)
}

struct Facts<'a> {
    f: &'a Function,
    defs: BTreeMap<ValueId, (BlockId, usize, &'a Rvalue)>,
    stores: BTreeMap<Slot, Vec<SlotStore<'a>>>,
    preds: Vec<Vec<BlockId>>,
    /// The stores which were found for loads in other blocks.
    found: RefCell<BTreeMap<(Slot, BlockId), Option<SlotStore<'a>>>>,
}

/// Where a slot gets a value, and which one.
type SlotStore<'a> = (BlockId, usize, &'a Operand);

/// The loop of a header which admits a round only through one of its two arms, and the block which reads in it.
#[derive(Clone, Copy)]
struct Admission {
    header: BlockId,
    take_true: bool,
    admitted: BlockId,
    read: BlockId,
}

impl<'a> Facts<'a> {
    fn new(f: &'a Function) -> Option<Self> {
        if f.blocks.get(f.entry as usize).is_none() || f.param_modes.len() != f.params.len() {
            return None;
        }
        let mut facts = Self {
            f,
            defs: BTreeMap::new(),
            stores: BTreeMap::new(),
            preds: vec![Vec::new(); f.blocks.len()],
            found: RefCell::default(),
        };
        for (index, block) in f.blocks.iter().enumerate() {
            if block.id as usize != index {
                return None;
            }
            for successor in successors(&block.term) {
                facts.preds.get_mut(successor as usize)?.push(block.id);
            }
            for (position, stmt) in block.stmts.iter().enumerate() {
                match stmt {
                    Stmt::Store(slot, op) => {
                        f.slots.get(*slot as usize)?;
                        facts
                            .stores
                            .entry(*slot)
                            .or_default()
                            .push((block.id, position, op));
                    }
                    Stmt::Let(id, rv) => {
                        let ty = f.value_tys.get(*id as usize)?;
                        if let Rvalue::Load(slot) = rv
                            && f.slots.get(*slot as usize) != Some(ty)
                        {
                            return None;
                        }
                        if facts.defs.insert(*id, (block.id, position, rv)).is_some() {
                            return None;
                        }
                    }
                    _ => {}
                }
            }
        }
        // Incoming descriptors are bound once. The candidate effect proof below
        // separately rejects indirect writes; binding alone does not exclude aliases.
        for (arg, slot) in f.params.iter().enumerate() {
            let stores = facts.stores.get(slot)?;
            if stores.len() != 1
                || stores[0].0 != f.entry
                || !matches!(stores[0].2, Operand::Arg(index) if *index as usize == arg)
            {
                return None;
            }
        }
        Some(facts)
    }

    fn resolved(&self, mut op: &'a Operand) -> Option<&'a Operand> {
        let mut seen = BTreeSet::new();
        loop {
            let Operand::Value(id) = op else {
                return Some(op);
            };
            if !seen.insert(*id) {
                return None;
            }
            let (block, position, rv) = self.defs.get(id)?;
            match rv {
                Rvalue::Use(next)
                    if self.definition_precedes(next, *block, *position)
                        && self.ty(op) == self.ty(next) =>
                {
                    op = next
                }
                Rvalue::Load(slot) if !self.f.params.contains(slot) => {
                    let Some((owner, at, value)) = self.only_store_before(*slot, *block, *position) else {
                        return Some(op);
                    };
                    if self.definition_precedes(value, owner, at)
                        && self.ty(op) == self.ty(value)
                    {
                        op = value;
                    } else {
                        return Some(op);
                    }
                }
                _ => return Some(op),
            }
        }
    }

    /// The store which made the value that a load at this place finds, if it is the same one on each way there.
    fn only_store_before(&self, slot: Slot, block: BlockId, position: usize) -> Option<SlotStore<'a>> {
        let stores = self.stores.get(&slot)?;
        // The stores of a block are in its order.
        if let Some(store) = stores.iter().rfind(|(owner, at, _)| *owner == block && *at < position) {
            return Some(*store);
        }
        if let Some(found) = self.found.borrow().get(&(slot, block)) {
            return *found;
        }
        let is_last = |store: &&SlotStore<'a>| !stores.iter().any(|other| other.0 == store.0 && other.1 > store.1);
        let found = stores
            .iter()
            .filter(is_last)
            .find(|store| {
                store.0 != block && self.dominates(store.0, block) && {
                    let behind = self.reaching(block, store.0);
                    !stores.iter().any(|other| behind.contains(&other.0))
                }
            })
            .copied();
        self.found.borrow_mut().insert((slot, block), found);
        found
    }

    fn rv(&self, op: &'a Operand) -> Option<&'a Rvalue> {
        let Operand::Value(id) = self.resolved(op)? else {
            return None;
        };
        self.defs.get(id).map(|(_, _, rv)| *rv)
    }

    fn ty(&self, op: &Operand) -> Option<Ty> {
        match op {
            Operand::Value(id) => self.f.value_tys.get(*id as usize).copied(),
            Operand::Const(Const::Int(_, ty)) => Some(*ty),
            _ => None,
        }
    }

    fn load(&self, op: &'a Operand, ty: Ty) -> Option<Slot> {
        let Rvalue::Load(slot) = self.rv(op)? else {
            return None;
        };
        (self.ty(op) == Some(ty) && self.f.slots.get(*slot as usize) == Some(&ty)).then_some(*slot)
    }

    fn bin(&self, op: &'a Operand, kind: BinOp) -> Option<(&'a Operand, &'a Operand)> {
        let Rvalue::Bin(actual, left, right) = self.rv(op)? else {
            return None;
        };
        (*actual == kind).then_some((left, right))
    }

    fn length(&self, op: &'a Operand) -> Option<Slot> {
        let Rvalue::SliceLen(source) = self.rv(op)? else {
            return None;
        };
        if self.ty(op) != Some(integer()) {
            return None;
        }
        let slot = self.load(source, bytes())?;
        // Only a stable incoming byte view is admitted in this capability.
        self.f
            .params
            .iter()
            .position(|s| *s == slot)
            .filter(|arg| {
                matches!(
                    self.f.param_modes[*arg],
                    align_ast::ParamMode::ByValue | align_ast::ParamMode::Borrow
                )
            })
            .map(|_| slot)
    }

    fn limit(&self, op: &'a Operand, width: i128) -> Option<Slot> {
        let (length, divisor) = self.bin(op, BinOp::Div)?;
        if self.ty(op) != Some(integer()) || !literal(divisor, width) {
            return None;
        }
        self.length(length)
    }

    fn reachable(&self, start: BlockId, target: BlockId, avoid: Option<BlockId>) -> bool {
        let mut seen = BTreeSet::new();
        let mut pending = vec![start];
        while let Some(block) = pending.pop() {
            if Some(block) == avoid || !seen.insert(block) {
                continue;
            }
            if block == target {
                return true;
            }
            pending.extend(successors(&self.f.blocks[block as usize].term));
        }
        false
    }

    /// The blocks from which a way leads to the target, and not through the other one.
    fn reaching(&self, target: BlockId, avoid: BlockId) -> BTreeSet<BlockId> {
        let mut seen = BTreeSet::new();
        let mut pending = vec![target];
        while let Some(block) = pending.pop() {
            if block != avoid && seen.insert(block) {
                pending.extend(&self.preds[block as usize]);
            }
        }
        seen
    }

    fn dominates(&self, before: BlockId, after: BlockId) -> bool {
        self.reachable(self.f.entry, after, None)
            && !self.reachable(self.f.entry, after, Some(before))
    }

    // Delete exactly one arm while searching for a bypass. Deleting the
    // destination node (or all edges to it) would incorrectly accept equal
    // successors and rejected arms that rejoin the admitted successor.
    fn arm_dominates(&self, header: BlockId, take_true: bool, target: BlockId) -> bool {
        if !self.reachable(self.f.entry, target, None) {
            return false;
        }
        let mut seen = BTreeSet::new();
        let mut pending = vec![self.f.entry];
        while let Some(block) = pending.pop() {
            if !seen.insert(block) {
                continue;
            }
            if block == target {
                return false;
            }
            let term = &self.f.blocks[block as usize].term;
            if block == header {
                let Term::Branch(_, yes, no) = term else {
                    return false;
                };
                pending.push(if take_true { *no } else { *yes });
            } else {
                pending.extend(successors(term));
            }
        }
        true
    }

    fn definition_precedes(&self, operand: &Operand, block: BlockId, position: usize) -> bool {
        match operand {
            Operand::Value(id) => self.defs.get(id).is_some_and(|(owner, index, _)| {
                if *owner == block {
                    *index < position
                } else {
                    self.dominates(*owner, block)
                }
            }),
            Operand::Const(_) => true,
            _ => false,
        }
    }

    fn expression_precedes(&self, operand: &'a Operand, block: BlockId, position: usize) -> bool {
        let mut pending = vec![(operand, block, position)];
        let mut visited = BTreeSet::new();
        while let Some((op, owner, before)) = pending.pop() {
            if !self.definition_precedes(op, owner, before) {
                return false;
            }
            if let Operand::Value(id) = op {
                let Some((block, index, rv)) = self.defs.get(id) else {
                    return false;
                };
                if !visited.insert((*id, owner, before)) {
                    continue;
                }
                match rv {
                    Rvalue::Load(slot) => {
                        if !self.f.params.contains(slot) {
                            match self.only_store_before(*slot, *block, *index) {
                                Some((bound, at, value)) => pending.push((value, bound, at)),
                                None if self.stores.get(slot).is_some_and(|stores| stores.len() == 1) => return false,
                                None => {}
                            }
                        }
                        if self.f.params.contains(slot) {
                            let Some(stores) = self.stores.get(slot) else {
                                return false;
                            };
                            let Some((bound, at, _)) = stores.first() else {
                                return false;
                            };
                            if if *bound == *block {
                                *at >= *index
                            } else {
                                !self.dominates(*bound, *block)
                            } {
                                return false;
                            }
                        }
                    }
                    Rvalue::SliceLen(op) | Rvalue::Use(op) => pending.push((op, *block, *index)),
                    Rvalue::Cast { operand, from, to }
                        if *from == integer() && *to == crate::u64_ty()
                            && self.ty(operand) == Some(*from) && self.ty(op) == Some(*to) =>
                    {
                        pending.push((operand, *block, *index));
                    }
                    Rvalue::Bin(_, a, b) => {
                        pending.push((a, *block, *index));
                        pending.push((b, *block, *index));
                    }
                    _ => return false,
                }
            }
        }
        true
    }

    fn defined_in(&self, op: &Operand, block: BlockId) -> bool {
        matches!(op, Operand::Value(id) if self.defs.get(id).is_some_and(|(owner, _, _)| *owner == block))
    }

    /// The block with the step of a slot which has the value of `initial` in front of the loop and is stepped by
    /// `increment` at the end of each round. A function may have more loops with the same slot, and copies of this one, as
    /// long as none of their stores gets into it.
    fn recurrence(&self, slot: Slot, admission: Admission, initial: SlotStore<'a>, increment: i128) -> Option<BlockId> {
        let Admission { header, take_true, admitted, read } = admission;
        if initial.0 == header || !self.dominates(initial.0, header) {
            return None;
        }
        // The step must close this iteration. It cannot run twice or feed a
        // read without rechecking the loop admission on the next iteration.
        let stores = self.stores.get(&slot)?;
        let step = stores.iter().find(|(owner, _, value)| {
            matches!(self.f.blocks[*owner as usize].term, Term::Goto(target) if target == header)
                && self.bin(value, BinOp::Add).is_some_and(|(value, one)| {
                    literal(one, increment) && self.load(value, integer()) == Some(slot) && self.defined_in(value, *owner)
                })
        })?;
        if self.ty(step.2) != Some(integer())
            || !self.expression_precedes(step.2, step.0, step.1)
            || !self.arm_dominates(header, take_true, step.0)
        {
            return None;
        }
        // What another store leaves is replaced before the loop begins, and is not read in it.
        let (to_header, to_read) = (self.reaching(header, initial.0), self.reaching(read, header));
        if stores.iter().any(|&(owner, at, _)| {
            (owner, at) != (initial.0, initial.1)
                && (owner, at) != (step.0, step.1)
                && (to_header.contains(&owner) || to_read.contains(&owner) || owner == initial.0 && at > initial.1)
        }) {
            return None;
        }
        if self.f.blocks.iter().any(|block| {
            block.id != step.0
                && self.dominates(header, block.id)
                && successors(&block.term).contains(&header)
        }) {
            return None;
        }
        if step.0 != read && self.reachable(step.0, read, Some(header)) {
            return None;
        }
        // No initialization or step may intervene between admission and a read.
        // For a read in the step block, the caller checks its statement position.
        (!self.reachable(admitted, initial.0, Some(header))).then_some(step.0)
    }

    /// Whether the index never starts anew without the offset, which would go on from where it was.
    fn start_together(&self, index: BlockId, offset: BlockId, header: BlockId) -> bool {
        index == offset || !self.reachable(header, index, Some(offset)) || !self.reachable(index, header, Some(offset))
    }

    fn fresh(&self, op: &'a Operand) -> bool {
        let mut current = op;
        let mut seen = BTreeSet::new();
        loop {
            let Some(resolved) = self.resolved(current) else {
                return false;
            };
            let Operand::Value(id) = resolved else {
                return false;
            };
            if !seen.insert(*id) {
                return false;
            }
            match self.defs.get(id).map(|(_, _, rv)| *rv) {
                Some(Rvalue::ArrayBuilderNew {
                    elem: Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char,
                    region: None,
                    ..
                })
                | Some(Rvalue::HeapAllocBuf { elem: Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char, .. }) => {
                    return true;
                }
                Some(Rvalue::MakeDynArray { ptr, .. }) => current = ptr,
                Some(Rvalue::ArrayBuilderBuild { builder }) => current = builder,
                Some(Rvalue::SlicePtr(source)) => current = source,
                _ => return false,
            }
        }
    }

    // Check the complete prefix, including loop re-entry. Unknown effects on a
    // path that can reach this use invalidate the proof; post-scan effects do not.
    // Fresh owned arrays are disjoint from incoming descriptors and byte owners.
    fn effects_safe_until(&self, target: BlockId) -> bool {
        for block in &self.f.blocks {
            if !self.reachable(self.f.entry, block.id, None)
                || !self.reachable(block.id, target, None)
            {
                continue;
            }
            for stmt in &block.stmts {
                let safe = match stmt {
                    Stmt::Store(slot, operand) => {
                        !self.f.params.contains(slot)
                            || matches!(operand, Operand::Arg(arg) if self.f.params.get(*arg as usize) == Some(slot))
                    }
                    Stmt::DropFlagInit(slot) | Stmt::DropFlagMoveOut { slot, .. } => {
                        !self.f.params.contains(slot)
                    }
                    Stmt::PtrStore(ptr, _, _) => self.fresh(ptr),
                    Stmt::Let(_, rv) => match rv {
                        Rvalue::Load(_)
                        | Rvalue::Use(_)
                        | Rvalue::Un(..)
                        | Rvalue::Bin(..)
                        | Rvalue::FloatBin { .. }
                        | Rvalue::FloatFma { .. }
                        | Rvalue::MathOp { .. }
                        | Rvalue::Cast { .. }
                        | Rvalue::SliceLen(_)
                        | Rvalue::SlicePtr(_)
                        | Rvalue::SliceIndex(..)
                        | Rvalue::BytesRead { .. } => true,
                        Rvalue::ArrayBuilderNew { region: None, .. } | Rvalue::HeapAllocBuf { .. } => true,
                        Rvalue::MakeDynArray { ptr, .. } => self.fresh(ptr),
                        Rvalue::ArrayBuilderPush {
                            builder, scalar, ..
                        } => {
                            self.fresh(builder)
                                && matches!(scalar, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char)
                        }
                        Rvalue::ArrayBuilderBuild { builder } => self.fresh(builder),
                        Rvalue::Call(
                            DirectCall::Runtime(RuntimeKey::RangeFail | RuntimeKey::BoundsFail),
                            _,
                        ) => true,
                        _ => false,
                    },
                    _ => false,
                };
                if !safe {
                    return false;
                }
            }
        }
        true
    }

    /// An exact, type-preserving reinterpretation of the signed guard operand.
    fn unsigned_source(&self, op: &'a Operand) -> Option<&'a Operand> {
        let Rvalue::Cast { operand, from, to } = self.rv(op)? else { return None };
        (*from == integer() && *to == crate::u64_ty()
            && self.ty(operand) == Some(*from) && self.ty(op) == Some(*to))
            .then_some(operand)
    }

    fn byte_guard_matches(
        &self,
        condition: &'a Operand,
        start: &Operand,
        end: &Operand,
        length: &Operand,
        width: i128,
    ) -> bool {
        if self.ty(condition) != Some(Ty::Bool) { return false; }
        if width == 1 {
            let Some((index, len)) = self.bin(condition, BinOp::Ge) else { return false };
            return self.unsigned_source(index).is_some_and(|op| same(op, start))
                && self.unsigned_source(len).is_some_and(|op| same(op, length));
        }
        let Some((inverted, over)) = self.bin(condition, BinOp::Or) else { return false };
        if self.ty(inverted) != Some(Ty::Bool) || self.ty(over) != Some(Ty::Bool) {
            return false;
        }
        let (Some((us, ue)), Some((ue2, ul))) =
            (self.bin(inverted, BinOp::Gt), self.bin(over, BinOp::Gt))
        else { return false };
        [(us, start), (ue, end), (ue2, end), (ul, length)].into_iter()
            .all(|(cast, original)| self.unsigned_source(cast).is_some_and(|op| same(op, original)))
    }

    fn safe_guard(&self, block: BlockId) -> Option<SafeGuard> {
        let current = &self.f.blocks[block as usize];
        let Term::Branch(condition, fail, ok) = &current.term else {
            return None;
        };
        let fail_block = &self.f.blocks[*fail as usize];
        let [Stmt::Let(_, Rvalue::Call(DirectCall::Runtime(RuntimeKey::RangeFail), args))] =
            fail_block.stmts.as_slice()
        else {
            return None;
        };
        if args.len() != 3 || !matches!(fail_block.term, Term::Unreachable) {
            return None;
        }
        let (start, end, length) = (&args[0], &args[1], &args[2]);
        let (scaled, amount) = self.bin(end, BinOp::Add)?;
        if !same(scaled, start) || self.ty(end) != Some(integer()) {
            return None;
        }
        let width = [1, 2, 4, 8]
            .into_iter()
            .find(|width| literal(amount, *width))?;
        if self.ty(start) != Some(integer())
            || !self.byte_guard_matches(condition, start, end, length, width)
        {
            return None;
        }
        let (address, scaled) = if let Some((index, factor)) = self.bin(start, BinOp::Mul) {
            if !literal(factor, width) { return None; }
            (index, true)
        } else {
            (start, false)
        };
        let address_slot = self.load(address, integer())?;
        let Operand::Value(address_id) = self.resolved(address)? else { return None };
        let (address_block, _, _) = self.defs.get(address_id)?;
        let source = self.length(length)?;
        if !self.effects_safe_until(block) {
            return None;
        }
        // The actual read must agree with all three checked operands and width.
        let mut read = None;
        for (position, statement) in self.f.blocks[*ok as usize].stmts.iter().enumerate() {
            if let Stmt::Let(
                id,
                Rvalue::BytesRead {
                    bytes: view,
                    offset,
                    scalar,
                    ..
                },
            ) = statement
            {
                let bits = match scalar {
                    Ty::Int(ty) if matches!(ty.bits, 8 | 16 | 32 | 64) => ty.bits,
                    Ty::Float(ty) if matches!(ty.bits, 32 | 64) => ty.bits,
                    _ => return None,
                };
                if same(offset, start)
                    && self.load(view, bytes()) == Some(source)
                    && self.expression_precedes(view, *ok, position)
                    && i128::from(bits) == width * 8
                    && self.f.value_tys.get(*id as usize) == Some(scalar)
                {
                    read = Some((*id, position, view.clone(), *scalar));
                    break;
                }
            }
        }
        let (read, read_position, bytes, scalar) = read?;
        if !self.expression_precedes(start, *ok, read_position) {
            return None;
        }
        for operand in [condition, start, end, length] {
            if !self.expression_precedes(operand, block, current.stmts.len()) {
                return None;
            }
        }
        for header in &self.f.blocks {
            let Term::Branch(test, yes, no) = &header.term else {
                continue;
            };
            let (index, limit, admitted, take_true) =
                if let Some((index, limit)) = self.bin(test, BinOp::Ge) {
                    (index, limit, *no, false)
                } else if let Some((index, limit)) = self.bin(test, BinOp::Lt) {
                    (index, limit, *yes, true)
                } else {
                    continue;
                };
            let Some(slot) = self.load(index, integer()) else { continue };
            let Some(stores) = self.stores.get(&slot) else { continue };
            let address_stores = self.stores.get(&address_slot)?;
            if (scaled && address_slot != slot)
                || self.ty(test) != Some(Ty::Bool)
                || !self.defined_in(index, header.id)
                || !self.expression_precedes(test, header.id, header.stmts.len())
                || self.limit(limit, width) != Some(source)
                || !self.arm_dominates(header.id, take_true, block)
                || !self.dominates(header.id, block)
                || !self.arm_dominates(header.id, take_true, *address_block)
                || *address_block != block
                    && address_stores.iter().any(|(owner, ..)| self.reachable(*owner, block, Some(*address_block)))
            {
                continue;
            }
            let admission = Admission { header: header.id, take_true, admitted, read: *ok };
            let is_proved = |initial: &SlotStore<'a>| {
                let Operand::Const(Const::Int(first, ty)) = initial.2 else { return false };
                if *ty != integer() || *first < 0 || *first > i128::from(i64::MAX) / width {
                    return false;
                }
                let Some(step) = self.recurrence(slot, admission, *initial, 1) else { return false };
                // Both recurrences advance on the same unique latch and start together, so their relation holds
                // at every admission. A separate update path is deliberately not inferred.
                scaled
                    || address_stores.iter().any(|offset| {
                        literal(offset.2, first * width)
                            && self.recurrence(address_slot, admission, *offset, width) == Some(step)
                            && self.start_together(initial.0, offset.0, header.id)
                    })
            };
            if !stores.iter().any(is_proved) {
                continue;
            }
            // A mutable-slot load used by the guard/read must precede the step.
            if address_stores
                .iter()
                .any(|(owner, position, _)| *owner == *ok && *position <= read_position)
            {
                continue;
            }
            return Some(SafeGuard {
                ok: *ok,
                proof: EliminatedReadGuard {
                    loop_header: header.id,
                    read,
                    bytes,
                    start: start.clone(),
                    end: end.clone(),
                    len: length.clone(),
                    scalar,
                },
            });
        }
        None
    }
}

pub(crate) fn successors(term: &Term) -> Vec<BlockId> {
    match term {
        Term::Goto(target) => vec![*target],
        Term::Branch(_, yes, no) => vec![*yes, *no],
        Term::StrMatch { cases, otherwise, .. } => cases
            .iter()
            .map(|(_, target)| *target)
            .chain(std::iter::once(*otherwise))
            .collect(),
        Term::Return(_) | Term::ReturnWithCleanup(_) | Term::Unreachable => Vec::new(),
    }
}

pub(crate) fn structurally_valid(function: &Function) -> bool {
    Facts::new(function).is_some()
}

/// Reuse a descriptor only at a previously reached dominating load. This is a
/// Copy aggregate snapshot, not a backing-byte load and not an ABI attribute.
pub(crate) fn snapshot_descriptors(function: &mut Function) {
    let edits = {
        let Some(facts) = Facts::new(function) else {
            return;
        };
        let mut edits = Vec::new();
        for (arg, slot) in function.params.iter().enumerate() {
            if function.slots.get(*slot as usize) != Some(&bytes())
                || !matches!(
                    function.param_modes[arg],
                    align_ast::ParamMode::Borrow | align_ast::ParamMode::ByValue
                )
            {
                continue;
            }
            let loads: Vec<_> = facts
                .defs
                .iter()
                .filter_map(|(id, (block, at, rv))| {
                    (matches!(rv, Rvalue::Load(source) if source == slot)
                        && function.value_tys.get(*id as usize) == Some(&bytes())
                        && facts.stores.get(slot).is_some_and(|stores| {
                            stores.first().is_some_and(|(owner, position, _)| {
                                if owner == block {
                                    position < at
                                } else {
                                    facts.dominates(*owner, *block)
                                }
                            })
                        }))
                    .then_some((*id, *block, *at))
                })
                .collect();
            for (id, block, at) in &loads {
                if !facts.effects_safe_until(*block) {
                    continue;
                }
                if let Some((source, _, _)) = loads.iter().find(|(other, before, position)| {
                    other != id
                        && (if before == block {
                            position < at
                        } else {
                            facts.dominates(*before, *block)
                        })
                }) {
                    edits.push((*block, *at, *source));
                }
            }
        }
        edits
    };
    for (block, at, source) in edits {
        if let Stmt::Let(_, rv) = &mut function.blocks[block as usize].stmts[at] {
            *rv = Rvalue::Use(Operand::Value(source));
        }
    }
}

/// Prove byte recurrences against the effects that can reach each use. Rewriting
/// a proven branch retains statements, trap blocks, IDs and source coordinates;
/// there is no hoisted trap, speculative load or unchecked-load IR extension.
pub fn simplify(function: &mut Function) -> Vec<EliminatedReadGuard> {
    if !function
        .blocks
        .iter()
        .flat_map(|block| &block.stmts)
        .any(|stmt| matches!(stmt, Stmt::Let(_, Rvalue::BytesRead { .. })))
    {
        return Vec::new();
    }
    let edits = {
        let Some(facts) = Facts::new(function) else {
            return Vec::new();
        };
        function
            .blocks
            .iter()
            .filter_map(|block| {
                facts
                    .safe_guard(block.id)
                    .map(|guard| (block.id, guard.ok, guard.proof))
            })
            .collect::<Vec<_>>()
    };
    let mut original = Vec::new();
    let mut proofs = Vec::new();
    for (block, ok, proof) in edits {
        let term = std::mem::replace(&mut function.blocks[block as usize].term, Term::Goto(ok));
        original.push((block, term));
        proofs.push(proof);
    }
    if Facts::new(function).is_none() {
        for (block, term) in original {
            function.blocks[block as usize].term = term;
        }
        Vec::new()
    } else {
        function.exceptional_edges.retain(|edge| {
            matches!(
                function.blocks.get(edge.block as usize).map(|block| &block.term),
                Some(Term::Branch(..))
            )
        });
        proofs
    }
}
