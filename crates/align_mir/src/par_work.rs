//! Plan 486. The runtime measures how long the elements of a `par_map` take, and shares them if that is worth it. Its clock
//! takes as long as some short elements, so it is told how many it may run before it looks: all of a short array if the
//! callables are known to be short.

use super::*;

/// Nobody knows how long an element takes: a loop, a call into the runtime, or a body of another unit.
pub const PAR_MAP_UNKNOWN_WORK: u8 = 4;
/// The most operations of an element with weight 1, some nanoseconds.
const SHORT: u32 = 8;
/// The same for weight 2, some tens of nanoseconds.
const BOUNDED: u32 = 64;

/// Fill in the weights when all functions of the unit have their bodies.
pub(super) fn annotate(fns: &mut [Function]) {
    let is_par_map = |stmt: &Stmt| matches!(stmt, Stmt::Let(_, Rvalue::ParMapParallel { .. } | Rvalue::ParMapReduce { .. }));
    if !fns.iter().flat_map(|f| &f.blocks).flat_map(|block| &block.stmts).any(is_par_map) {
        return;
    }
    let mut weights = Vec::new();
    {
        let bodies: Bodies = fns.iter().map(|f| (&f.name, f)).collect();
        for stmt in fns.iter().flat_map(|f| &f.blocks).flat_map(|block| &block.stmts) {
            if let Stmt::Let(_, Rvalue::ParMapParallel { func, stages, .. } | Rvalue::ParMapReduce { func, stages, .. }) = stmt {
                weights.push(weight(&bodies, stages, func));
            }
        }
    }
    let mut weights = weights.into_iter();
    for stmt in fns.iter_mut().flat_map(|f| &mut f.blocks).flat_map(|block| &mut block.stmts) {
        if let Stmt::Let(_, Rvalue::ParMapParallel { work_weight, .. } | Rvalue::ParMapReduce { work_weight, .. }) = stmt {
            *work_weight = weights.next().unwrap_or(PAR_MAP_UNKNOWN_WORK);
        }
    }
}

type Bodies<'a> = align_hash::HashMap<&'a ProgramCall, &'a Function>;

fn weight(bodies: &Bodies, stages: &[ParMapStage], terminal: &ProgramCall) -> u8 {
    let mut left = BOUNDED;
    let ends = stages.iter().all(|stage| match &stage.kind {
        ParMapStageKind::FilterStrContains => false,
        ParMapStageKind::Project { .. } | ParMapStageKind::FilterField { .. } => spend(&mut left, 1),
        ParMapStageKind::Map | ParMapStageKind::Filter => stage.func.as_ref().is_some_and(|func| calls(bodies, func, &mut left)),
    }) && calls(bodies, terminal, &mut left);
    match BOUNDED - left {
        _ if !ends => PAR_MAP_UNKNOWN_WORK,
        0..=SHORT => 1,
        _ => 2,
    }
}

fn spend(left: &mut u32, operations: u32) -> bool {
    let enough = *left >= operations;
    *left = left.saturating_sub(operations);
    enough
}

/// Whether a call ends after `left` operations, which it takes away. A call counts too, so a recursion runs out of them.
fn calls(bodies: &Bodies, func: &ProgramCall, left: &mut u32) -> bool {
    let Some(f) = bodies.get(func) else { return false };
    f.blocks.iter().filter(|block| !matches!(block.term, Term::Unreachable)).all(|block| {
        let forward = match &block.term {
            Term::Goto(next) => *next > block.id,
            Term::Branch(_, then, otherwise) => then.min(otherwise) > &block.id && spend(left, 2),
            Term::Return(_) => true,
            _ => false,
        };
        forward && block.stmts.iter().all(|stmt| match stmt {
            Stmt::Let(_, Rvalue::Call(DirectCall::Program(func), _)) => spend(left, 1) && calls(bodies, func, left),
            // A comparison takes as long as the texts are, and a copy as long as the array.
            Stmt::Let(_, Rvalue::Bin(_, a, _)) if f.operand_ty(a) == Ty::Str => false,
            Stmt::Let(id, value) => operations(value).is_some_and(|operations| {
                let copied = match f.value_tys[*id as usize] {
                    Ty::Array(_, count) | Ty::StructArray(_, count) => count,
                    _ => 0,
                };
                spend(left, operations.saturating_add(copied))
            }),
            Stmt::StoreIndex(..) => spend(left, 1),
            Stmt::Store(..) | Stmt::StoreField(..) => true,
            _ => false,
        })
    })
}

fn operations(value: &Rvalue) -> Option<u32> {
    use Rvalue as R;
    Some(match value {
        R::Use(_) | R::Load(_) | R::Field(..) | R::TupleIndex { .. } | R::MakeTuple { .. } | R::StrLit(_) | R::SliceLen(_) => 0,
        R::OptionSome(_) | R::OptionNone | R::OptionIsSome(_) | R::OptionUnwrap(_) => 0,
        R::Un(..) | R::Cast { .. } | R::FloatBin { .. } | R::FloatFma { .. } | R::IntArith { .. } | R::Select { .. } => 1,
        R::Index(..) | R::IndexField(..) | R::SliceIndex(..) | R::IndexFieldPtr { .. } | R::IndexPtr { .. } => 1,
        R::Bin(BinOp::Div | BinOp::Rem, ..) => 4,
        R::Bin(..) => 1,
        // A power or a sine.
        R::MathOp { .. } => 16,
        _ => return None,
    })
}
