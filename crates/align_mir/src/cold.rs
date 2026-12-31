use align_hash::{HashMap, HashSet};

use align_sema::Ty;

use crate::{
    DirectCall, Function, Operand, Program, ProgramCall, Rvalue, StaticData, StaticDataTarget,
    Stmt, Successor, Term,
};

#[derive(Clone, Copy)]
struct CallSite {
    caller: usize,
    block: u32,
}

pub(crate) fn infer(program: &mut Program) {
    for function in &mut program.fns {
        function.cold = false;
    }
    let mut calls: HashMap<ProgramCall, Vec<CallSite>> = HashMap::default();
    let mut address_taken = HashSet::default();
    let exceptional_regions = program
        .fns
        .iter()
        .map(exceptional_region)
        .collect::<Vec<_>>();

    for (caller, function) in program.fns.iter().enumerate() {
        let reachable = reachable(function);
        for block in &function.blocks {
            if !reachable.get(block.id as usize).copied().unwrap_or(false) {
                continue;
            }
            for statement in &block.stmts {
                let Stmt::Let(_, value) = statement else {
                    continue;
                };
                match value {
                    Rvalue::Call(DirectCall::Program(target), _) => {
                        calls.entry(target.clone()).or_default().push(CallSite {
                            caller,
                            block: block.id,
                        });
                    }
                    Rvalue::CallWithCleanup(call) => {
                        calls
                            .entry(call.target.clone())
                            .or_default()
                            .push(CallSite {
                                caller,
                                block: block.id,
                            });
                    }
                    Rvalue::FnAddr { target, .. } => {
                        address_taken.insert(target.clone());
                    }
                    Rvalue::Closure { lifted, .. } => {
                        address_taken.insert(lifted.clone());
                    }
                    Rvalue::SqliteCallbackDescriptor(descriptor) => {
                        address_taken.insert(descriptor.target.clone());
                    }
                    Rvalue::StaticData(data) => collect_static_targets(data, &mut address_taken),
                    Rvalue::ParMapParallel { func, stages, .. }
                    | Rvalue::ParMapReduce { func, stages, .. } => {
                        address_taken.insert(func.clone());
                        address_taken.extend(stages.iter().filter_map(|stage| stage.func.clone()));
                    }
                    _ => {}
                }
            }
        }
    }

    let candidates = program
        .fns
        .iter()
        .map(|function| {
            !function.exportable
                && !address_taken.contains(&function.name)
                && returns_only_err(function)
        })
        .collect::<Vec<_>>();
    let mut cold = vec![false; program.fns.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for callee in 0..program.fns.len() {
            if cold[callee] || !candidates[callee] {
                continue;
            }
            let Some(sites) = calls.get(&program.fns[callee].name) else {
                continue;
            };
            let mut outside_cycle = false;
            let qualifies = sites.iter().all(|site| {
                if site.caller == callee {
                    return true;
                }
                outside_cycle = true;
                cold[site.caller] || exceptional_regions[site.caller].contains(&site.block)
            });
            if qualifies && outside_cycle {
                cold[callee] = true;
                changed = true;
            }
        }
    }
    for (function, cold) in program.fns.iter_mut().zip(cold) {
        function.cold = cold;
    }
}

fn collect_static_targets(data: &StaticData, targets: &mut HashSet<ProgramCall>) {
    for relocation in &data.relocations {
        match &relocation.target {
            StaticDataTarget::Function(target) => {
                targets.insert(target.clone());
            }
            StaticDataTarget::Record(record) => collect_static_targets(record, targets),
            StaticDataTarget::Bytes { .. } => {}
        }
    }
}

fn reachable(function: &Function) -> Vec<bool> {
    let mut reached = vec![false; function.blocks.len()];
    let mut pending = vec![function.entry];
    while let Some(id) = pending.pop() {
        let Some(slot) = reached.get_mut(id as usize) else {
            return Vec::new();
        };
        if std::mem::replace(slot, true) {
            continue;
        }
        let Some(block) = function.blocks.get(id as usize) else {
            return Vec::new();
        };
        match block.term {
            Term::Goto(next) => pending.push(next),
            Term::Branch(_, yes, no) => pending.extend([yes, no]),
            Term::StrMatch { ref cases, otherwise, .. } => {
                pending.extend(cases.iter().map(|(_, target)| *target));
                pending.push(otherwise);
            }
            Term::Return(_) | Term::ReturnWithCleanup(_) | Term::Unreachable => {}
        }
    }
    reached
}

fn exceptional_region(function: &Function) -> HashSet<u32> {
    // No exceptional successor can dominate a block when no edge records seed the region.
    // Avoid computing the complete dominator relation for ordinary control flow.
    if function.exceptional_edges.is_empty() {
        return HashSet::default();
    }
    let count = function.blocks.len();
    let reached = reachable(function);
    if count == 0 || reached.len() != count {
        return HashSet::default();
    }
    let mut successors = Vec::with_capacity(count);
    let mut predecessors = vec![Vec::new(); count];
    for (id, block) in function.blocks.iter().enumerate() {
        let next = if reached[id] { successor_blocks(&block.term) } else { Vec::new() };
        for target in &next {
            predecessors[*target as usize].push(id);
        }
        successors.push(next);
    }
    // Reverse postorder, so that every block but a loop header follows its predecessors.
    let entry = function.entry as usize;
    let mut order = Vec::with_capacity(count);
    let mut visited = vec![false; count];
    visited[entry] = true;
    let mut pending = vec![(entry, 0)];
    while let Some((id, next)) = pending.last_mut() {
        if let Some(target) = successors[*id].get(*next) {
            *next += 1;
            let target = *target as usize;
            if !std::mem::replace(&mut visited[target], true) {
                pending.push((target, 0));
            }
        } else {
            order.push(*id);
            pending.pop();
        }
    }
    order.reverse();
    let mut position = vec![usize::MAX; count];
    for (index, id) in order.iter().enumerate() {
        position[*id] = index;
    }
    // Immediate dominators by position. A dominator always has the smaller position.
    let mut dominator = vec![usize::MAX; order.len()];
    dominator[0] = 0;
    let mut changed = true;
    while changed {
        changed = false;
        for index in 1..order.len() {
            let mut common = usize::MAX;
            for predecessor in &predecessors[order[index]] {
                let mut other = position[*predecessor];
                if dominator[other] == usize::MAX {
                    continue;
                }
                if common == usize::MAX {
                    common = other;
                }
                // Nothing is above the entry, whatever the other predecessors are.
                if common == 0 {
                    break;
                }
                while common != other {
                    if common > other {
                        common = dominator[common];
                    } else {
                        other = dominator[other];
                    }
                }
            }
            if dominator[index] != common {
                dominator[index] = common;
                changed = true;
            }
        }
    }
    let mut exceptional = vec![false; order.len()];
    for edge in &function.exceptional_edges {
        let Some(Term::Branch(_, yes, no)) =
            function.blocks.get(edge.block as usize).map(|block| &block.term)
        else {
            continue;
        };
        let root = match edge.unlikely {
            Successor::Then => *yes,
            Successor::Else => *no,
        };
        if let Some(index) = position.get(root as usize).filter(|index| **index != usize::MAX) {
            exceptional[*index] = true;
        }
    }
    for index in 1..order.len() {
        exceptional[index] |= exceptional[dominator[index]];
    }
    order
        .into_iter()
        .zip(exceptional)
        .filter_map(|(id, exceptional)| exceptional.then_some(id as u32))
        .collect()
}

fn successor_blocks(term: &Term) -> Vec<u32> {
    match term {
        Term::Goto(next) => vec![*next],
        Term::Branch(_, yes, no) => vec![*yes, *no],
        Term::StrMatch { cases, otherwise, .. } => cases
            .iter()
            .map(|(_, target)| *target)
            .chain(std::iter::once(*otherwise))
            .collect(),
        Term::Return(_) | Term::ReturnWithCleanup(_) | Term::Unreachable => Vec::new(),
    }
}

fn returns_only_err(function: &Function) -> bool {
    if !matches!(function.ret, Ty::Result(..))
        || function.blocks.is_empty()
        || function.entry as usize >= function.blocks.len()
    {
        return false;
    }
    let reached = reachable(function);
    if reached.len() != function.blocks.len() {
        return false;
    }
    let mut values = HashMap::default();
    let mut stores: HashMap<u32, Vec<&Operand>> = HashMap::default();
    for block in &function.blocks {
        if !reached[block.id as usize] {
            continue;
        }
        for statement in &block.stmts {
            match statement {
                Stmt::Let(id, value) if values.insert(*id, value).is_some() => return false,
                Stmt::Store(slot, value) => stores.entry(*slot).or_default().push(value),
                _ => {}
            }
        }
    }
    for block in &function.blocks {
        if !reached[block.id as usize] {
            continue;
        }
        let returned = match &block.term {
            Term::Return(Some(value)) => Some(value),
            Term::ReturnWithCleanup(value) => Some(&value.0),
            Term::Return(None) => return false,
            Term::Goto(_) | Term::Branch(..) | Term::StrMatch { .. } | Term::Unreachable => None,
        };
        if let Some(value) = returned
            && !operand_is_err(value, &values, &stores, &mut HashSet::default())
        {
            return false;
        }
    }
    true
}

fn operand_is_err<'a>(
    operand: &'a Operand,
    values: &HashMap<u32, &'a Rvalue>,
    stores: &HashMap<u32, Vec<&'a Operand>>,
    visiting: &mut HashSet<(bool, u32)>,
) -> bool {
    let Operand::Value(id) = operand else {
        return false;
    };
    if !visiting.insert((false, *id)) {
        return false;
    }
    let result = match values.get(id).copied() {
        Some(Rvalue::ResultErr(_)) => true,
        Some(Rvalue::Use(value)) => operand_is_err(value, values, stores, visiting),
        Some(Rvalue::Load(slot)) => slot_is_err(*slot, values, stores, visiting),
        _ => false,
    };
    visiting.remove(&(false, *id));
    result
}

fn slot_is_err<'a>(
    slot: u32,
    values: &HashMap<u32, &'a Rvalue>,
    stores: &HashMap<u32, Vec<&'a Operand>>,
    visiting: &mut HashSet<(bool, u32)>,
) -> bool {
    if !visiting.insert((true, slot)) {
        return false;
    }
    let result = stores.get(&slot).is_some_and(|writes| {
        !writes.is_empty()
            && writes
                .iter()
                .all(|value| operand_is_err(value, values, stores, visiting))
    });
    visiting.remove(&(true, slot));
    result
}

#[cfg(test)]
mod tests {
    use align_ast::ParamMode;
    use align_sema::{IntTy, Scalar};

    use super::*;
    use crate::{Block, Const, ExceptionalEdge};

    fn result_ty() -> Ty {
        let scalar = Scalar::Int(IntTy {
            bits: 64,
            signed: true,
        });
        Ty::Result(scalar, scalar)
    }

    fn function(name: &str, blocks: Vec<Block>, value_tys: Vec<Ty>) -> Function {
        Function {
            name: ProgramCall::from_validated(name),
            params: Vec::new(),
            param_modes: Vec::<ParamMode>::new(),
            borrow_mut_cleanup_slots: Vec::new(),
            ret: result_ty(),
            return_borrow: align_sema::hir::ReturnBorrowSummary::None,
            return_region: align_sema::hir::ReturnRegionSummary::None,
            return_cleanup: align_sema::hir::ReturnCleanupAbi::None,
            slots: Vec::new(),
            slot_align: Vec::new(),
            value_tys,
            blocks,
            entry: 0,
            exceptional_edges: Vec::new(),
            unrolled: Vec::new(),
            cold: false,
            exportable: false,
            available_externally: false,
        }
    }

    fn err_function(name: &str, calls: &[&str]) -> Function {
        let mut statements = calls
            .iter()
            .enumerate()
            .map(|(id, target)| {
                Stmt::Let(
                    id as u32,
                    Rvalue::Call(
                        DirectCall::Program(ProgramCall::from_validated(target)),
                        vec![],
                    ),
                )
            })
            .collect::<Vec<_>>();
        let err = calls.len() as u32;
        statements.push(Stmt::Let(
            err,
            Rvalue::ResultErr(Operand::Const(Const::Int(
                1,
                Ty::Int(IntTy {
                    bits: 64,
                    signed: true,
                }),
            ))),
        ));
        function(
            name,
            vec![Block {
                id: 0,
                stmts: statements,
                stmt_lines: Vec::new(),
                term: Term::Return(Some(Operand::Value(err))),
            }],
            vec![result_ty(); calls.len() + 1],
        )
    }

    fn exceptional_caller(target: &str) -> Function {
        let mut function = function(
            "caller",
            vec![
                Block {
                    id: 0,
                    stmts: Vec::new(),
                    stmt_lines: Vec::new(),
                    term: Term::Branch(Operand::Const(Const::Bool(true)), 1, 2),
                },
                Block {
                    id: 1,
                    stmts: Vec::new(),
                    stmt_lines: Vec::new(),
                    term: Term::Unreachable,
                },
                Block {
                    id: 2,
                    stmts: vec![Stmt::Let(
                        0,
                        Rvalue::Call(
                            DirectCall::Program(ProgramCall::from_validated(target)),
                            vec![],
                        ),
                    )],
                    stmt_lines: Vec::new(),
                    term: Term::Unreachable,
                },
            ],
            vec![result_ty()],
        );
        function.exceptional_edges.push(ExceptionalEdge {
            block: 0,
            unlikely: Successor::Else,
            kind: crate::ExceptionalKind::ResultPropagate,
        });
        function
    }

    #[test]
    fn cold_inference_closes_two_levels_and_self_recursion() {
        let mut program = Program::default();
        program.fns = vec![
            exceptional_caller("first"),
            err_function("first", &["second"]),
            err_function("second", &[]),
        ];
        infer(&mut program);
        assert!(!program.fns[0].cold);
        assert!(program.fns[1].cold);
        assert!(program.fns[2].cold);

        let mut recursive = Program::default();
        recursive.fns = vec![
            exceptional_caller("recursive"),
            err_function("recursive", &["recursive"]),
        ];
        infer(&mut recursive);
        assert!(recursive.fns[1].cold);
    }

    #[test]
    fn cold_inference_fails_closed_for_hot_exported_and_address_taken_functions() {
        let base = vec![exceptional_caller("error"), err_function("error", &[])];

        let mut mixed = Program::default();
        mixed.fns = base.clone();
        mixed.fns.push(err_function("hot", &["error"]));
        infer(&mut mixed);
        assert!(!mixed.fns[1].cold);

        let mut exported = Program::default();
        exported.fns = base.clone();
        exported.fns[1].exportable = true;
        infer(&mut exported);
        assert!(!exported.fns[1].cold);

        let mut addressed = Program::default();
        addressed.fns = base;
        addressed.fns.push(function(
            "addressor",
            vec![Block {
                id: 0,
                stmts: vec![Stmt::Let(
                    0,
                    Rvalue::FnAddr {
                        target: ProgramCall::from_validated("error"),
                        signature: Box::new(crate::FnSignatureFacts {
                            param_modes: Vec::new(),
                            return_borrow: align_sema::hir::ReturnBorrowSummary::None,
                            return_region: align_sema::hir::ReturnRegionSummary::None,
                            return_cleanup: align_sema::hir::ReturnCleanupAbi::None,
                        }),
                    },
                )],
                stmt_lines: Vec::new(),
                term: Term::Unreachable,
            }],
            vec![Ty::Fn(0)],
        ));
        infer(&mut addressed);
        assert!(!addressed.fns[1].cold);
    }

    /// A block is in the region exactly when it becomes unreachable without one root.
    #[test]
    fn exceptional_region_contains_exactly_the_dominated_blocks() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut below = |limit: u32| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            u32::try_from(state >> 33).unwrap_or(0) % limit
        };
        let (mut inside, mut outside, mut unreachable) = (0, 0, 0);
        for _ in 0..20_000 {
            let count = 1 + below(12);
            let blocks = (0..count)
                .map(|id| Block {
                    id,
                    stmts: Vec::new(),
                    stmt_lines: Vec::new(),
                    term: match below(8) {
                        0 => Term::Unreachable,
                        1 | 2 => Term::Goto(below(count)),
                        3 => Term::StrMatch {
                            scrutinee: Operand::Const(Const::Int(0, Ty::Str)),
                            cases: (0..below(4)).map(|case| (case.to_string(), below(count))).collect(),
                            otherwise: below(count),
                        },
                        _ => Term::Branch(Operand::Const(Const::Bool(true)), below(count), below(count)),
                    },
                })
                .collect();
            let mut function = function("graph", blocks, Vec::new());
            function.entry = below(count);
            for _ in 0..1 + below(3) {
                function.exceptional_edges.push(ExceptionalEdge {
                    block: below(count),
                    unlikely: if below(2) == 0 { Successor::Then } else { Successor::Else },
                    kind: crate::ExceptionalKind::ResultPropagate,
                });
            }
            let reached = reachable(&function);
            let mut expected = HashSet::default();
            for edge in &function.exceptional_edges {
                let Term::Branch(_, yes, no) = function.blocks[edge.block as usize].term else {
                    continue;
                };
                let root = if edge.unlikely == Successor::Then { yes } else { no };
                let mut without = function.clone();
                without.blocks[root as usize].term = Term::Unreachable;
                let rest = reachable(&without);
                expected.extend((0..count).filter(|id| {
                    reached[*id as usize]
                        && reached[root as usize]
                        && (*id == root || root == function.entry || !rest[*id as usize])
                }));
            }
            assert_eq!(exceptional_region(&function), expected, "{function:?}");
            inside += expected.len();
            let live = reached.iter().filter(|reached| **reached).count();
            outside += live - expected.len();
            unreachable += reached.len() - live;
        }
        assert!(inside > 10_000 && outside > 10_000 && unreachable > 10_000);
    }
}
