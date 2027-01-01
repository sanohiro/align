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
    let mut weights = Vec::new();
    {
        let mut bodies = None;
        for stmt in fns.iter().flat_map(|f| &f.blocks).flat_map(|block| &block.stmts) {
            if let Stmt::Let(_, Rvalue::ParMap { kernel, .. }) = stmt {
                weights.push(weight(bodies.get_or_insert_with(|| fns.iter().map(|f| (&f.name, f)).collect()), kernel));
            }
        }
    }
    if weights.is_empty() {
        return;
    }
    let mut weights = weights.into_iter();
    for stmt in fns.iter_mut().flat_map(|f| &mut f.blocks).flat_map(|block| &mut block.stmts) {
        if let Stmt::Let(_, Rvalue::ParMap { work_weight, .. }) = stmt {
            *work_weight = weights.next().unwrap_or(PAR_MAP_UNKNOWN_WORK);
        }
    }
}

type Bodies<'a> = align_hash::HashMap<&'a ProgramCall, &'a Function>;

/// An element costs what the pipeline calls. A kernel may have several loops, over blocks and over what is left, and
/// they call the same functions, so each function counts once. One which several stages call counts once too: then the
/// runtime looks at its clock a little later. Its loops are those of the pipeline, except for the flat sum of `chunks`,
/// whose elements are longer than one round.
fn weight(bodies: &Bodies, kernel: &ProgramCall) -> u8 {
    let Some(f) = bodies.get(kernel) else { return PAR_MAP_UNKNOWN_WORK };
    let mut left = BOUNDED;
    let mut called = align_hash::HashSet::default();
    let ends = f.blocks.iter().flat_map(|block| &block.stmts).all(|stmt| match stmt {
        Stmt::Let(_, Rvalue::Call(DirectCall::Program(func), _)) => !called.insert(func) || calls(bodies, func, &mut left),
        Stmt::Let(_, Rvalue::SubSlice { .. }) => true,
        Stmt::Let(_, value) => operations(value).is_some(),
        _ => true,
    });
    match BOUNDED - left {
        _ if !ends || called.is_empty() => PAR_MAP_UNKNOWN_WORK,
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
            // An array of constants is read where it is, or is one short copy.
            Stmt::Store(..) | Stmt::StoreField(..) | Stmt::StoreConstArray { .. } => true,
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
