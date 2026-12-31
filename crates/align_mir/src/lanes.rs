//! Plan 480. `count()`, and `sum()` of small numbers as large ones, add 64 bits for each element, and a vector holds
//! two of these. The sum of a block of elements fits into fewer bits. So each block is added up in lanes as wide as
//! the elements, and so are those behind the last block.

use super::*;
use early_exit::{Callable, bytes};
use hir::ExprKind as E;

/// Elements of a block. LLVM unrolls the vectors over them, and even lanes of a byte can count as many.
pub(super) const BLOCK: usize = 64;

/// What a callable makes of its element, as far as the types tell. It is only equal modulo the values of the result
/// type, which is all that a sum needs.
#[derive(Clone, Debug)]
pub(super) enum Number {
    Element,
    Between(i128, i128),
    Either(Box<[Number; 2]>),
    Binary(BinOp, Box<[Number; 2]>),
}

impl Number {
    fn range(&self, element: Option<(i128, i128)>) -> Option<(i128, i128)> {
        let both = |pair: &[Number; 2]| Some((pair[0].range(element)?, pair[1].range(element)?));
        Some(match self {
            Number::Element => element?,
            Number::Between(least, most) => (*least, *most),
            Number::Either(pair) => both(pair).map(|(a, b)| (a.0.min(b.0), a.1.max(b.1)))?,
            Number::Binary(op, pair) => {
                let (a, b) = both(pair)?;
                match op {
                    BinOp::Add => (a.0.checked_add(b.0)?, a.1.checked_add(b.1)?),
                    BinOp::Sub => (a.0.checked_sub(b.1)?, a.1.checked_sub(b.0)?),
                    _ => {
                        let ends = [a.0.checked_mul(b.0)?, a.0.checked_mul(b.1)?, a.1.checked_mul(b.0)?, a.1.checked_mul(b.1)?];
                        (ends.into_iter().min()?, ends.into_iter().max()?)
                    }
                }
            }
        })
    }
}

/// `None` if it is no whole number.
fn range_of(ty: Ty) -> Option<(i128, i128)> {
    Some(match ty {
        Ty::Int(IntTy { bits, signed: true }) => (-1 << (bits - 1), (1 << (bits - 1)) - 1),
        Ty::Int(IntTy { bits, signed: false }) => (0, (1 << bits) - 1),
        Ty::Char => (0, char::MAX as i128),
        Ty::Bool => (0, 1),
        _ => return None,
    })
}

fn number(expr: &hir::Expr, element: Option<&hir::LocalId>) -> Option<Number> {
    let both = |a, b| Some(Box::new([number(a, element)?, number(b, element)?]));
    Some(match &expr.kind {
        E::Int(value) => Number::Between(*value, *value),
        E::Local(local) if Some(local) == element => Number::Element,
        E::Unary { op: UnOp::Neg, expr } => Number::Binary(BinOp::Sub, Box::new([Number::Between(0, 0), number(expr, element)?])),
        E::Binary { op: op @ (BinOp::Add | BinOp::Sub | BinOp::Mul), lhs, rhs, .. } => Number::Binary(*op, both(lhs, rhs)?),
        // The value itself if it is narrower, and else it is cut to the bits of the result.
        E::Cast(value) if let Some((least, most)) = range_of(value.ty) => {
            if bytes(value.ty) < bytes(expr.ty) && !matches!(value.kind, E::Int(_)) {
                Number::Between(least, most)
            } else {
                number(value, element)?
            }
        }
        E::If { then, els, .. } if let Some((then, els)) = computed::values(expr.ty, then, els) => Number::Either(both(then, els)?),
        _ => {
            let (least, most) = range_of(expr.ty)?;
            Number::Between(least, most)
        }
    })
}

/// What a callable does with an element.
pub(super) struct Use {
    /// What it returns, or adds to the accumulator, if that is a whole number.
    number: Option<Number>,
    /// The bytes of the widest number which it reads.
    reads: u32,
}

/// `f` as the callable of a `map` or a `where`. A `return` inside of the value may give something else.
pub(super) fn stage(f: &hir::Fn) -> Use {
    let value = f.body.value.as_deref().filter(|value| f.body.stmts.is_empty() && computed::only_value(value));
    Use { number: value.and_then(|value| number(value, f.params.first())), reads: reads(f, f.params.first()) }
}

/// `f` as the callable of a `reduce` which only adds up.
pub(super) fn reducer(f: &hir::Fn) -> Option<Use> {
    let value = f.body.value.as_deref().filter(|_| early_exit::gathers(f))?;
    let E::Binary { op: BinOp::Add, lhs, rhs, .. } = &value.kind else {
        return None;
    };
    let is_accumulator = matches!(&lhs.kind, E::Local(local) if Some(local) == f.params.first());
    let element = f.params.get(1);
    Some(Use { number: number(if is_accumulator { rhs } else { lhs }, element), reads: reads(f, element) })
}

fn reads(f: &hir::Fn, element: Option<&hir::LocalId>) -> u32 {
    let is_element = |expr: &hir::Expr| matches!(&expr.kind, E::Local(local) if Some(local) == element);
    let (mut widest, mut whole) = (0, 0);
    align_sema::for_each_expr(&f.body, |expr| match &expr.kind {
        E::TupleIndex { recv, .. } if is_element(recv) => {
            widest = widest.max(bytes(expr.ty));
            whole -= 1;
        }
        E::Field { root, .. } if Some(root) == element => widest = widest.max(bytes(expr.ty)),
        _ if is_element(expr) && matches!(expr.ty, Ty::Tuple(_)) => whole += 1,
        _ if is_element(expr) => widest = widest.max(bytes(expr.ty)),
        _ => {}
    });
    if whole > 0 { u32::MAX } else { widest }
}

/// The lanes in which the elements of a block are counted or added up, if these are fewer bits than the result has.
/// `rejects` says that a `where` leaves elements out.
pub(super) fn lane(
    callables: &align_hash::HashMap<String, Callable>,
    source: Ty,
    stages: &[hir::Stage],
    reducer: &ReducerSpec<'_>,
    rejects: bool,
    result: Ty,
) -> Option<Ty> {
    let Ty::Int(IntTy { bits: all, .. }) = result else { return None };
    let element = element_ty(source, source);
    // The numbers of records do not lie side by side, unless they are columns. Collecting them is most of the work.
    if matches!(element, Ty::Struct(_)) && !matches!(source, Ty::Soa(_)) {
        return None;
    }
    // What is loaded for each element, and what the stages make of it.
    let (mut loaded, mut computed) = (0, false);
    let mut value = range_of(element);
    let mut current = element;
    for stage in stages {
        match &stage.kind {
            hir::StageKind::Map { func, .. } | hir::StageKind::Where { func, .. } => {
                let callable = callables.get(func)?;
                if !computed {
                    loaded = loaded.max(callable.stage.reads);
                }
                if matches!(stage.kind, hir::StageKind::Map { .. }) {
                    computed = true;
                    value = callable.stage.number.as_ref().and_then(|number| number.range(value));
                }
            }
            hir::StageKind::WhereField { .. } => loaded = loaded.max(1),
            hir::StageKind::Project { .. } => value = range_of(stage.out_ty),
            hir::StageKind::WhereStrContains { .. } => return None,
        }
        current = stage.out_ty;
    }
    let (least, most) = match reducer {
        ReducerSpec::Count if rejects => (0, 1),
        ReducerSpec::Sum(_) => {
            if !computed {
                loaded = loaded.max(bytes(current));
            }
            value?
        }
        ReducerSpec::Fold { func, .. } => {
            let adds = callables.get(*func)?.reducer.as_ref()?;
            if !computed {
                loaded = loaded.max(adds.reads);
            }
            adds.number.as_ref()?.range(value)?
        }
        _ => return None,
    };
    let block = BLOCK as i128;
    [8u8, 16, 32]
        .into_iter()
        .filter(|&bits| bits < all && u32::from(bits) >= loaded.saturating_mul(8))
        .map(|bits| Ty::Int(IntTy { bits, signed: true }))
        .find(|&lane| {
            let fits = |end: i128| end.checked_mul(block).zip(range_of(lane)).is_some_and(|(sum, (low, high))| (low..=high).contains(&sum));
            // A rejected element adds nothing.
            fits(least.min(0)) && fits(most.max(0))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_fits_into_its_lanes() {
        const RETURNS: &str = "fn capped(x: i8) -> i64 = (if x > 3 { return 1000000 } else { x }) as i64 + 1
fn either(x: i8) -> i64 = if x > 3 && (if x > 5 { return 1000000 } else { true }) { 1 } else { 2 }
fn add(a: i64, x: i8) -> i64 = a + (if x > 3 { return 1000000 } else { x }) as i64\n";
        let cases = [
            ("xs.where(fn x { x == 7 }).count()", "u8", Some(8)),
            ("xs.where(fn x { x > 7 }).count()", "i16", Some(16)),
            ("xs.where(fn x { x > 0.5 }).count()", "f32", Some(32)),
            ("xs.where(fn x { x > 7 }).count()", "i64", None),
            ("xs.where(fn x { (x as i64) * 1000 > 7 }).count()", "u8", Some(8)),
            ("xs.map(fn x { x * 3 }).where(fn y { y > 7 }).count()", "i16", Some(16)),
            // Nothing is counted.
            ("xs.count()", "u8", None),
            // 64 times 255, and 64 times -32768.
            ("xs.map(fn x { x as i64 }).sum()", "u8", Some(16)),
            ("xs.map(fn x { x as i64 }).sum()", "i16", Some(32)),
            ("xs.map(fn x { x as i64 }).sum()", "i32", None),
            ("xs.sum() as i64", "u8", None),
            // At most 511 fits, and 512 does not.
            ("xs.map(fn x { (x as i64) + 256 }).sum()", "u8", Some(16)),
            ("xs.map(fn x { (x as i64) + 257 }).sum()", "u8", Some(32)),
            ("xs.map(fn x { (x as i64) - 257 }).sum()", "u8", Some(16)),
            ("xs.map(fn x { 0 - (x as i64) - 257 }).sum()", "u8", Some(16)),
            ("xs.map(fn x { 0 - (x as i64) - 258 }).sum()", "u8", Some(32)),
            ("xs.map(fn x { (x as i64) * (x as i64) }).sum()", "i8", Some(32)),
            ("xs.map(fn x { (x as i64) * (x as i64) }).sum()", "i16", None),
            // The first stage wraps, so all that is known behind it is its type.
            ("xs.map(fn x { x * 100 }).map(fn y { y as i64 }).sum()", "u8", Some(16)),
            ("xs.map(fn x { x as i64 }).map(fn y { y * 3 - 1 }).sum()", "i8", Some(16)),
            ("xs.map(fn x { if x > 9 { x as i64 } else { 0 - 5000 } }).sum()", "u8", Some(32)),
            ("xs.map(fn x { (x as i64) / 2 }).sum()", "u8", None),
            // What a `return` gives is no part of the value.
            ("xs.map(capped).sum()", "i8", None),
            ("xs.map(either).sum()", "i8", None),
            ("xs.reduce(0, add)", "i8", None),
            ("xs.map(fn x { x as i64 }).where(fn y { y > 3 }).sum()", "u8", Some(16)),
            ("(zip(xs, xs).map(fn v { (v.0 as i32) - (v.1 as i32) }).sum()) as i64", "u8", Some(16)),
            // Someone sees the calls, or the program may stop in one.
            ("xs.where(fn x { 10 / x > 1 }).count()", "u8", None),
            // Texts are compared one after another.
            ("xs.where(fn x { x == \"a\" }).count()", "str", None),
            ("xs.reduce(7, fn a, x { a + x as i64 })", "u8", Some(16)),
            ("xs.map(fn x { x as i64 }).reduce(0, fn a, x { x * 700 + a })", "u8", Some(32)),
            ("xs.reduce(0, fn a, x { a - x as i64 })", "u8", None),
            ("xs.reduce(1, fn a, x { a * x as i64 })", "u8", None),
            ("xs.reduce(1, fn a, x { a + a * x as i64 })", "u8", None),
        ];
        for (pipeline, ty, bits) in cases {
            let source = format!("{RETURNS}fn f(xs: slice<{ty}>) -> i64 = {pipeline}\nfn main() -> i32 = 0\n");
            let mut diagnostics = align_diag::Diagnostics::new();
            let tokens = align_lexer::tokenize(0, &source, &mut diagnostics);
            let file = align_parser::parse_file(tokens, &mut diagnostics);
            let hir = align_sema::check_file(&file, &mut diagnostics);
            assert!(!diagnostics.has_errors(), "{source}{:?}", diagnostics.iter().map(|d| &d.message).collect::<Vec<_>>());
            let callables = early_exit::callables(&hir);
            let mut lanes = Vec::new();
            align_sema::for_each_expr(&hir.fns.iter().find(|f| f.name == "f").unwrap().body, |expr| {
                let (source, stages, reducer) = match &expr.kind {
                    E::ArrayCount { source, stages } => (source, stages, ReducerSpec::Count),
                    E::ArraySum { source, stages, .. } => (source, stages, ReducerSpec::Sum(hir::FloatMode::default())),
                    E::ArrayReduce { source, stages, func, captures, .. } => (source, stages, ReducerSpec::Fold { func, captures }),
                    _ => return,
                };
                lanes.push(lane(&callables, source.ty, stages, &reducer, pipeline.contains("where"), expr.ty));
            });
            let wanted = bits.map(|bits| Ty::Int(IntTy { bits, signed: true }));
            assert_eq!(lanes, [wanted], "{source}");
        }
    }
}
