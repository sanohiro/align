//! Certify bound native inputs at the call and isolate each owned output slot.
use super::{Block, Const, Function, Operand, Rvalue, Slot, Stmt, Term, ValueId};
use crate::operand_inputs::OperandInputs;
use crate::producer::ProducerError;
use align_hash::{HashMap, HashSet};
use std::collections::{BTreeSet, VecDeque};

fn borrowed_root(operand: &Operand) -> Option<Slot> {
    match operand {
        Operand::BorrowedPlace(place) => Some(place.slot),
        Operand::BorrowedElementPlace(place) => Some(place.base.slot),
        Operand::BorrowedFixedElementPlace(place) => Some(place.base),
        _ => None,
    }
}

// A bound expression is either a projected match binding (loaded by the call), or a local
// loaded immediately before the call. Both source operands are names, so no side effect
// may intervene between loading their handles and the native use.
fn current_root(block: &Block, position: usize, operand: &Operand) -> Option<Slot> {
    match operand {
        Operand::BorrowedPlace(place) => Some(place.slot),
        Operand::Value(value) => block.stmts[..position]
            .iter()
            .rev()
            .map_while(|statement| match statement {
                Stmt::Let(id, Rvalue::Load(slot)) => Some((*id, *slot)),
                _ => None,
            })
            .find_map(|(id, slot)| (id == *value).then_some(slot)),
        _ => None,
    }
}

// Direct slot mutations (borrowed addresses and native writers are inventoried separately).
fn modified_slot(statement: &Stmt) -> Option<Slot> {
    match statement {
        Stmt::Store(slot, _)
        | Stmt::StoreField(slot, ..)
        | Stmt::StoreIndex(slot, ..)
        | Stmt::StoreConstArray { slot, .. }
        | Stmt::StoreElemField(slot, ..)
        | Stmt::DropFlagInit(slot)
        | Stmt::DropFlagMoveOut { slot, .. }
        | Stmt::NullTupleField(slot, _)
        | Stmt::NullStructField(slot, _)
        | Stmt::NullElemField(slot, ..)
        | Stmt::Drop(slot)
        | Stmt::DropField(slot, _)
        | Stmt::DropElem(slot, ..)
        | Stmt::DropElemField(slot, ..)
        | Stmt::ArrayTruncate { root: slot, .. } => Some(*slot),
        _ => None,
    }
}

pub(super) fn validate(function: &Function) -> Result<(), ProducerError> {
    let fail = || {
        ProducerError::Lowering(format!(
            "native operation in '{}' requires live bound inputs and a private owned output",
            function.name
        ))
    };
    let mut outputs = HashSet::default();
    let mut publications = HashSet::default();
    let mut branches = Vec::new();
    let mut success_blocks = HashMap::default();
    let mut sources = HashMap::default();
    let mut tracked = BTreeSet::new();
    for block in &function.blocks {
        for (position, stmt) in block.stmts.iter().enumerate() {
            if let Stmt::Let(id, rv) = stmt {
                let (owner, buffer, out) = match rv {
                    Rvalue::SocketObserve { socket, buffer, out } => (Some(socket), buffer.as_ref(), out),
                    Rvalue::UnixSocket { op, input, out } => {
                        let accept = matches!(op, align_sema::net::UnixSocketOp::Accept);
                        (accept.then_some(input), None, out)
                    }
                    Rvalue::FsTree { kind, args, output: super::FsTreeOutput::Owner(out) } => {
                        use align_sema::fs_tree::FsTreeKind;
                        match kind {
                            FsTreeKind::Watch => (None, None, out),
                            FsTreeKind::WatcherNext => (Some(args.first().ok_or_else(&fail)?), None, out),
                            _ => continue,
                        }
                    }
                    _ => continue,
                };
                let root = |op| current_root(block, position, op).ok_or_else(&fail);
                let owner = owner.map(root).transpose()?;
                let buffer = buffer.map(root).transpose()?;
                if !outputs.insert(*out) || sources.insert(*id, (owner, buffer)).is_some() {
                    return Err(fail());
                }
                let Term::Branch(Operand::Value(test), yes, no) = &block.term else {
                    return Err(fail());
                };
                if yes == no || !block.stmts[position + 1..].iter().any(|s| matches!(s,
                    Stmt::Let(condition, Rvalue::Bin(align_ast::BinOp::Eq, Operand::Value(status),
                        Operand::Const(Const::Int(0, ty))))
                        if condition == test && status == id && *ty == super::status_ty()
                )) { return Err(fail()); }
                // A private slot alone does not guarantee a single ownership transfer.
                // Match emit_open_handle_result, then check both SSA uses globally below.
                let success = function.blocks.get(*yes as usize).ok_or_else(&fail)?;
                let [
                    Stmt::Let(payload, Rvalue::Load(slot)),
                    Stmt::Let(result, Rvalue::ResultOk(Operand::Value(input))),
                    Stmt::Store(destination, Operand::Value(stored)),
                ] = success.stmts.as_slice() else { return Err(fail()) };
                if slot != out || input != payload || stored != result
                    || !publications.insert(*payload) || !publications.insert(*result)
                {
                    return Err(fail());
                }
                let failure = function.blocks.get(*no as usize).ok_or_else(&fail)?;
                let [.., Stmt::Let(error, Rvalue::ResultErr(_)),
                    Stmt::Store(target, Operand::Value(published))] = failure.stmts.as_slice()
                else { return Err(fail()) };
                let (Term::Goto(join), Term::Goto(other)) = (&success.term, &failure.term)
                else { return Err(fail()) };
                let joined = function.blocks.get(*join as usize).ok_or_else(&fail)?;
                if error != published || !publications.insert(*error) || target != destination
                    || join != other || *join == function.entry
                    || !matches!(joined.stmts.first(), Some(Stmt::Let(_, Rvalue::Load(slot))) if slot == target)
                {
                    return Err(fail());
                }
                branches.push((block.id, *yes, *no, *join));
                success_blocks.insert(*out, *yes);
                tracked.extend(owner);
                tracked.extend(buffer);
            }
        }
    }
    if outputs.is_empty() {
        return Ok(());
    }
    let mut parameters = HashSet::default();
    let mut used = HashSet::default();
    let mut private = |op: &Operand| match op {
        Operand::Value(id) if publications.contains(id) => used.insert(*id),
        // Native arguments enter tracked locals only via the prologue store below.
        Operand::Arg(i) => function.params.get(*i as usize).is_some_and(|s| !tracked.contains(s)),
        _ => borrowed_root(op).is_none_or(|slot| !outputs.contains(&slot)),
    };
    let mut aliases = HashMap::<ValueId, Vec<ValueId>>::default();
    let mut loads = HashMap::<ValueId, Slot>::default();
    let mut transferred = HashSet::default();
    let mut predecessors = HashMap::<_, BTreeSet<_>>::default();
    for block in &function.blocks {
        for next in crate::byte_ranges::successors(&block.term) {
            predecessors.entry(next).or_default().insert(block.id);
        }
        if !block.term.operands_satisfy(&mut private) {
            return Err(fail());
        }
        for stmt in &block.stmts {
            if let Stmt::Store(slot, Operand::Arg(index)) = stmt
                && tracked.contains(slot)
            {
                if block.id != function.entry || function.params.get(*index as usize) != Some(slot)
                    || !parameters.insert(*slot) || outputs.contains(slot)
                {
                    return Err(fail());
                }
                continue;
            }
            if modified_slot(stmt).is_some_and(|slot| outputs.contains(&slot))
                || !stmt.operands_satisfy(&mut private)
            {
                return Err(fail());
            }
            match stmt {
                Stmt::Let(alias, Rvalue::Use(Operand::Value(source))) => {
                    aliases.entry(*source).or_default().push(*alias);
                }
                Stmt::Let(value, Rvalue::Load(slot)) => {
                    loads.insert(*value, *slot);
                    if let Some(success) = success_blocks.get(slot)
                        && (*success != block.id || !transferred.insert(*slot))
                    {
                        return Err(fail());
                    }
                }
                Stmt::Let(
                    _,
                    Rvalue::MakeSlice(slot, _)
                    | Rvalue::MakeFieldSlice(slot, ..)
                    | Rvalue::Field(slot, _)
                    | Rvalue::Index(slot, _)
                    | Rvalue::IndexField(slot, ..),
                ) if outputs.contains(slot) => return Err(fail()),
                Stmt::DropFlagMoveOut { flag, .. } | Stmt::BorrowedElementReservation { root: flag, .. }
                    if outputs.contains(flag) => return Err(fail()),
                Stmt::Let(id, rv) if !sources.contains_key(id)
                    && crate::producer::overlaps_native_scratch(rv, &outputs) => return Err(fail()),
                _ => {}
            }
        }
    }

    if used != publications || transferred != outputs
        || branches.iter().any(|(source, yes, no, join)| {
            [yes, no].into_iter().any(|target| *target == function.entry ||
                predecessors.get(target).is_none_or(|pred| pred.len() != 1 || !pred.contains(source)))
                || predecessors.get(join).is_none_or(|pred| pred.len() != 2
                    || !pred.contains(yes) || !pred.contains(no))
        })
    {
        return Err(fail());
    }

    // Follow transparent copies independently of block order. All definitions,
    // including auxiliary results, are unique under validate_operand_availability.
    let mut work: Vec<_> = loads.keys().copied().collect();
    while let Some(source) = work.pop() {
        if let Some(copies) = aliases.remove(&source) {
            let root = loads.get(&source).copied().ok_or_else(&fail)?;
            for copy in copies {
                if loads.insert(copy, root).is_some() {
                    return Err(fail());
                }
                work.push(copy);
            }
        }
    }

    // Must-initialization: merge by intersection. A zeroed or dropped owner is never a
    // usable handle. The static producer graph separately authenticates the stored type,
    // active projection, exclusive buffer permission and the native output's unique writer.
    let entry = function
        .params
        .iter()
        .zip(&function.param_modes)
        .filter(|(slot, mode)| {
            tracked.contains(slot)
                && matches!(
                    mode,
                    align_ast::ParamMode::Borrow | align_ast::ParamMode::BorrowMut
                )
        })
        .map(|(slot, _)| *slot)
        .collect::<BTreeSet<_>>();
    let mut entries = vec![None; function.blocks.len()];
    *entries.get_mut(function.entry as usize).ok_or_else(&fail)? = Some(entry);
    let mut pending = VecDeque::from([function.entry]);
    let mut seen = HashSet::default();
    while let Some(id) = pending.pop_front() {
        let block = function
            .blocks
            .get(id as usize)
            .filter(|b| b.id == id)
            .ok_or_else(&fail)?;
        let mut live = entries[id as usize].clone().ok_or_else(&fail)?;
        for stmt in &block.stmts {
            match stmt {
                Stmt::Let(id, _) if sources.contains_key(id) => {
                    let (owner, buffer) = sources.get(id).ok_or_else(&fail)?;
                    if owner.is_some_and(|s| !live.contains(&s)) || buffer.is_some_and(|s| !live.contains(&s)) {
                        return Err(fail());
                    }
                    seen.insert(*id);
                }
                Stmt::Store(slot, source) => {
                    // A store transfers a Move value. Retire its previous binding even if
                    // the destination is not itself a receiver of a native operation.
                    if let Operand::Value(value) = source
                        && let Some(previous) = loads.get(value)
                        && tracked.contains(previous)
                        && !live.remove(previous) && tracked.contains(slot)
                    {
                        return Err(fail());
                    }
                    if tracked.contains(slot) {
                        live.insert(*slot);
                    }
                }
                Stmt::Let(_, rv) => {
                    // Calls receive Move arguments as values and reborrows as places.
                    // A value handed to a consuming callee no longer certifies its old slot.
                    let arguments: &[Operand] = match rv {
                        Rvalue::Call(super::DirectCall::Program(_), args)
                        | Rvalue::Call(
                            super::DirectCall::Runtime(
                                super::RuntimeKey::BufferFree
                                | super::RuntimeKey::FsWatcherFree
                                | super::RuntimeKey::TcpConnFree
                                | super::RuntimeKey::TcpListenerFree
                                | super::RuntimeKey::UdpSocketFree,
                            ),
                            args,
                        )
                        | Rvalue::CallIndirect { args, .. }
                        | Rvalue::RawCall { args, .. } => args,
                        Rvalue::CallWithCleanup(call) => &call.args,
                        Rvalue::CallIndirectWithCleanup(call) => &call.args,
                        _ => &[],
                    };
                    for op in arguments {
                        if let Operand::Value(value) = op
                            && let Some(slot) = loads.get(value)
                        {
                            live.remove(slot);
                        }
                    }
                }
                Stmt::DropValue(operand) => {
                    let root = match operand {
                        Operand::Value(value) => loads.get(value).copied(),
                        _ => borrowed_root(operand),
                    };
                    if let Some(slot) = root {
                        live.remove(&slot);
                    }
                }
                _ => {
                    if let Some(slot) = modified_slot(stmt) {
                        live.remove(&slot);
                    }
                }
            }
        }
        for next in crate::byte_ranges::successors(&block.term) {
            let entry = entries.get_mut(next as usize).ok_or_else(&fail)?;
            if let Some(previous) = entry {
                let before = previous.len();
                previous.retain(|slot| live.contains(slot));
                if previous.len() == before {
                    continue;
                }
            } else {
                *entry = Some(live.clone());
            }
            pending.push_back(next);
        }
    }
    if seen.len() == sources.len() {
        Ok(())
    } else {
        Err(fail())
    }
}
