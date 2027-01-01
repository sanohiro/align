//! Linear use of attached regions and their immediate sum carriers.
//!
//! The general producer graph proves shape, provenance and active-arm selection.
//! Here a load or Use aliases one owner. A transfer retires every snapshot of
//! that owner, including snapshots taken before evaluating a later argument.
use super::{
    Const, Function, Operand, ProducerError, Program, Rvalue, Slot, Stmt, Term, Ty, ValueId,
    xml_operand_base_ty, xml_option_payload, xml_result_payload,
};
use crate::operand_inputs::OperandInputs;
use align_ast::ParamMode;
use align_hash::{HashMap, HashSet};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

fn tracked(program: &Program, ty: Ty) -> bool {
    ty == Ty::ShmRegion
        || xml_option_payload(program, ty) == Some(Ty::ShmRegion)
        || [true, false]
            .into_iter()
            .any(|ok| xml_result_payload(program, ty, ok) == Some(Ty::ShmRegion))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Owner {
    Slot(Slot),
    Temporary(ValueId),
}

#[derive(Clone, Default, Eq, PartialEq)]
struct State {
    live: BTreeSet<Slot>,
    values: BTreeMap<ValueId, Owner>,
    // A native receiver must still be the value read from its bound local.
    receivers: BTreeSet<ValueId>,
    // An extracted local or hidden guard must be nulled or disarmed before
    // cleanup. A bare transfer cannot authorize a second Drop of the carrier.
    pending: BTreeSet<Slot>,
    disarmed: BTreeSet<Slot>,
}

impl State {
    fn merge(&mut self, other: &Self) -> bool {
        let old = self.clone();
        self.live.retain(|slot| other.live.contains(slot));
        self.values
            .retain(|id, owner| other.values.get(id) == Some(owner));
        self.receivers.retain(|id| other.receivers.contains(id));
        self.pending.extend(&other.pending);
        self.disarmed.extend(&other.disarmed);
        *self != old
    }

    fn retire(&mut self, owner: Owner) {
        self.values.retain(|id, source| {
            if *source == owner {
                self.receivers.remove(id);
                return false;
            }
            true
        });
        if let Owner::Slot(slot) = owner {
            self.live.remove(&slot);
        }
    }

    // Clearing a moved source may precede its consuming action. Already loaded
    // aliases survive as one temporary, but cannot witness a bound receiver.
    fn detach(&mut self, slot: Slot) {
        self.live.remove(&slot);
        let mut temporary = None;
        for (&id, owner) in &mut self.values {
            if *owner == Owner::Slot(slot) {
                self.receivers.remove(&id);
                *owner = *temporary.get_or_insert(Owner::Temporary(id));
            }
        }
    }

    fn consume(&mut self, id: ValueId) -> bool {
        let Some(&owner) = self.values.get(&id) else {
            return false;
        };
        if let Owner::Slot(slot) = owner {
            self.pending.insert(slot);
        }
        self.retire(owner);
        true
    }
}

pub(super) fn validate(program: &Program, function: &Function) -> Result<(), ProducerError> {
    if !function
        .value_tys
        .iter()
        .chain(&function.slots)
        .any(|ty| tracked(program, *ty))
    {
        return Ok(());
    }
    let fail = || {
        ProducerError::Lowering(format!(
            "shared-memory operation in '{}' requires a live owner and one transfer",
            function.name
        ))
    };
    let slot_tracked = |slot: Slot| {
        function
            .slots
            .get(slot as usize)
            .is_some_and(|ty| tracked(program, *ty))
    };
    let value_tracked = |id: ValueId| {
        function
            .value_tys
            .get(id as usize)
            .is_some_and(|ty| tracked(program, *ty))
    };
    let mut flags = HashMap::default();
    let mut bindings = HashSet::default();
    let mut actions = HashSet::default();
    let mut guards = HashMap::default();
    for block in &function.blocks {
        if let (
            Some(Stmt::Let(id, Rvalue::Load(flag))),
            Term::Branch(Operand::Value(test), yes, no),
        ) = (block.stmts.last(), &block.term)
            && id == test
            && yes != no
        {
            guards.insert(block.id, (*yes, *flag));
        }
        for (index, stmt) in block.stmts.iter().enumerate() {
            if let Stmt::DropFlagInit(slot) = stmt
                && slot_tracked(*slot)
                && let Some(Stmt::Store(flag, Operand::Const(Const::Bool(false)))) =
                    block.stmts.get(index + 1)
                && (block.id != function.entry
                    || function.slots.get(*flag as usize) != Some(&Ty::Bool)
                    || flags.insert(*flag, *slot).is_some())
            {
                return Err(fail());
            }
            if let Stmt::Let(id, Rvalue::ProcessLive { kind, .. }) = stmt
                && kind.module() == "std.shm"
            {
                actions.insert(*id);
            }
            // Borrow modes bind an address in the prologue. A naked Arg,
            // including an Arg hidden behind Use, is never the pointee value.
            // Out slices and ByValue parameters retain their native value ABI.
            if let Stmt::Store(slot, Operand::Arg(arg)) = stmt
                && function.params.get(*arg as usize) == Some(slot)
            {
                if block.id != function.entry || !bindings.insert(*arg) {
                    return Err(fail());
                }
            } else if !stmt.operands_satisfy(&mut |op| valid_arg(function, op, &slot_tracked)) {
                return Err(fail());
            }
        }
        if !block
            .term
            .operands_satisfy(&mut |op| valid_arg(function, op, &slot_tracked))
        {
            return Err(fail());
        }
    }

    let mut entries = vec![None; function.blocks.len()];
    *entries.get_mut(function.entry as usize).ok_or_else(&fail)? = Some(State::default());
    let mut work = VecDeque::from([function.entry]);
    while let Some(id) = work.pop_front() {
        let block = function
            .blocks
            .get(id as usize)
            .filter(|block| block.id == id)
            .ok_or_else(&fail)?;
        let mut state = entries[id as usize].clone().ok_or_else(&fail)?;
        for (index, stmt) in block.stmts.iter().enumerate() {
            match stmt {
                Stmt::DropFlagInit(slot) if slot_tracked(*slot) => {
                    state.retire(Owner::Slot(*slot));
                    state.disarmed.remove(slot);
                    state.pending.remove(slot);
                }
                Stmt::DropFlagMoveOut { slot, .. } if slot_tracked(*slot) => {
                    state.detach(*slot);
                    state.disarmed.remove(slot);
                    state.pending.remove(slot);
                }
                Stmt::Drop(slot) if slot_tracked(*slot) => {
                    if state.pending.contains(slot) || state.disarmed.contains(slot) {
                        return Err(fail());
                    }
                    state.retire(Owner::Slot(*slot));
                    state.disarmed.insert(*slot);
                }
                Stmt::Store(flag, source) if flags.contains_key(flag) => {
                    let slot = flags[flag];
                    if matches!(source, Operand::Const(Const::Bool(false))) {
                        // Initializing an empty sum (e.g. Err) stores a false
                        // flag beside a still-readable carrier.
                        let initialization = index > 0
                            && matches!(block.stmts.get(index - 1),
                            Some(Stmt::Store(s, _)) if *s == slot);
                        if state.pending.remove(&slot)
                            || (!initialization && state.live.contains(&slot))
                        {
                            state.detach(slot);
                            state.disarmed.insert(slot);
                        }
                    } else if state.disarmed.contains(&slot) {
                        return Err(fail());
                    }
                }
                Stmt::Store(slot, source) if slot_tracked(*slot) => {
                    match source {
                        Operand::Value(value) if state.consume(*value) => {}
                        Operand::Arg(arg) if function.params.get(*arg as usize) == Some(slot) => {}
                        _ => return Err(fail()),
                    }
                    state.retire(Owner::Slot(*slot));
                    state.pending.remove(slot);
                    state.disarmed.remove(slot);
                    state.live.insert(*slot);
                    // Match/else/map_err stage fresh sums under an unwind owner
                    // before inspecting the original SSA value. Its next transfer
                    // must discharge that very owner's cleanup flag.
                    if let Operand::Value(value) = source
                        && let Some(Stmt::Store(flag, _)) = block.stmts.get(index + 1)
                        && flags.get(flag) == Some(slot)
                    {
                        state.values.insert(*value, Owner::Slot(*slot));
                    }
                }
                Stmt::Let(value, Rvalue::Load(slot)) if value_tracked(*value) => {
                    if !state.live.contains(slot) {
                        return Err(fail());
                    }
                    state.values.insert(*value, Owner::Slot(*slot));
                    state.receivers.insert(*value);
                }
                Stmt::Let(value, Rvalue::Use(Operand::Value(other))) if value_tracked(*value) => {
                    let owner = state.values.get(other).copied().ok_or_else(&fail)?;
                    state.values.insert(*value, owner);
                    if state.receivers.contains(other) {
                        state.receivers.insert(*value);
                    }
                }
                Stmt::Let(value, Rvalue::Use(_)) if value_tracked(*value) => return Err(fail()),
                Stmt::DropValue(Operand::BorrowedPlace(place)) if slot_tracked(place.slot) => {
                    return Err(fail());
                }
                // A Copy payload of the opposite arm transfers no region.
                Stmt::Let(
                    value,
                    Rvalue::ResultIsOk(operand)
                    | Rvalue::OptionIsSome(operand)
                    | Rvalue::ResultUnwrapOk(operand)
                    | Rvalue::ResultUnwrapErr(operand),
                ) if !value_tracked(*value)
                    && xml_operand_base_ty(function, operand)
                        .is_some_and(|ty| tracked(program, ty)) =>
                {
                    if !matches!(operand, Operand::Value(value) if state.values.contains_key(value))
                    {
                        return Err(fail());
                    }
                }
                Stmt::Let(value, Rvalue::ProcessLive { kind, args, .. })
                    if kind.module() == "std.shm" =>
                {
                    actions.remove(value);
                    if kind.shm_constructor() {
                        state.values.insert(*value, Owner::Temporary(*value));
                    } else if !matches!(args.first(), Some(Operand::Value(receiver))
                        if state.receivers.contains(receiver)
                            && matches!(state.values.get(receiver), Some(Owner::Slot(slot)) if state.live.contains(slot)))
                    {
                        return Err(fail());
                    }
                }
                _ => {
                    // Calls borrow places and consume values. This structural walk
                    // also covers payload extraction, aggregate stores and DropValue.
                    if !stmt.operands_satisfy(&mut |op| match op {
                        Operand::Value(value) if value_tracked(*value) => state.consume(*value),
                        Operand::BorrowedPlace(place) if slot_tracked(place.slot) => {
                            if !state.live.contains(&place.slot) {
                                return false;
                            }
                            if place.cleanup.is_some() {
                                state.retire(Owner::Slot(place.slot));
                                state.live.insert(place.slot);
                            }
                            true
                        }
                        _ => true,
                    }) {
                        return Err(fail());
                    }
                    if let Stmt::Let(value, _) = stmt
                        && value_tracked(*value)
                    {
                        state.values.insert(*value, Owner::Temporary(*value));
                    }
                }
            }
        }
        if !block.term.operands_satisfy(&mut |op| match op {
            Operand::Value(value) if value_tracked(*value) => state.consume(*value),
            _ => true,
        }) || (matches!(block.term, Term::Return(_) | Term::ReturnWithCleanup(_))
            && flags.values().any(|slot| state.pending.contains(slot)))
        {
            return Err(fail());
        }
        // On the edge which its set flag selects, an owner is armed, whatever was merged before the
        // test. The drop itself may stand in a block which several exits share.
        let armed = guards.get(&id).and_then(|(yes, flag)| Some((*yes, *flags.get(flag)?)));
        for next in crate::byte_ranges::successors(&block.term) {
            let mut state = state.clone();
            if let Some((yes, slot)) = armed
                && yes == next
            {
                state.disarmed.remove(&slot);
            }
            let entry = entries.get_mut(next as usize).ok_or_else(&fail)?;
            if let Some(previous) = entry {
                if !previous.merge(&state) {
                    continue;
                }
            } else {
                *entry = Some(state.clone());
            }
            work.push_back(next);
        }
    }
    if !actions.is_empty() {
        return Err(fail());
    }
    Ok(())
}

fn valid_arg(function: &Function, operand: &Operand, tracked: &impl Fn(Slot) -> bool) -> bool {
    let Operand::Arg(arg) = operand else {
        return true;
    };
    matches!(
        function.param_modes.get(*arg as usize),
        Some(ParamMode::ByValue | ParamMode::Out)
    ) && function
        .params
        .get(*arg as usize)
        .is_some_and(|slot| !tracked(*slot))
}
