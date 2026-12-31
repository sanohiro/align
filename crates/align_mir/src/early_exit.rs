//! Plan 473. `any` and `all` call their predicate for every element. Nobody can tell that a call is
//! missing if it has a result for every input, ends, and has no effect. Where this holds for all
//! callables before the reduction, the loop ends soon after the element which decides.

use super::*;
use align_ast::ParamMode;
use hir::{ExprKind as E, MathFn as M};

/// How the loop stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Stop {
    /// Little work on numbers: like `Vectors`, but the last block ends with the input, and may look at elements
    /// again. That needs less code, and less time than single elements.
    Again,
    /// Numbers: looked at in blocks, which LLVM computes in vectors, with one test for each.
    Vectors,
    /// Texts are compared or integers divided, one after another. Also in blocks.
    Blocks,
    /// Texts are ordered or searched. That is more work than the test of one element.
    Elements,
}

/// A callable whose calls may be left out.
pub(super) struct Callable {
    pub(super) stop: Stop,
    /// What it computes, in bytes of operands, and how much of that only for some input.
    pub(super) work: u32,
    pub(super) skipped: u32,
    /// It has `&&`, `||` or `if`.
    pub(super) chooses: bool,
    /// As the callable of a `reduce` over integers it only adds up or the like, in any order.
    pub(super) gathers: bool,
    /// What it does with numbers, in either place.
    pub(super) stage: lanes::Use,
    pub(super) reducer: Option<lanes::Use>,
}

const LIMIT: usize = 256;
/// So many bytes of operands are little work. A register holds as many.
const LITTLE: u32 = 16;

pub(super) fn callables(program: &hir::Program) -> align_hash::HashMap<String, Callable> {
    let bodies: align_hash::HashMap<&str, &hir::Fn> = program.fns.iter().map(|f| (f.name.as_str(), f)).collect();
    program.fns.iter().filter_map(|f| check(f, &bodies, program).map(|callable| (f.name.clone(), callable))).collect()
}

/// What a number costs which is read from a record. A small record is in a cache line which the loop reads anyway. Of
/// a large one each number may be in another line, and rejected elements would be read for nothing.
fn reading(f: &hir::Fn, record: hir::LocalId, program: &hir::Program) -> u32 {
    let size = f.locals.iter().find(|local| local.id == record).map_or(0, |local| size(local.ty, &program.structs));
    16 * (size.div_ceil(64).max(1) - 1).min(3)
}

/// About how many bytes a value has.
pub(super) fn size(ty: Ty, structs: &[hir::StructDef]) -> u32 {
    match ty {
        Ty::Struct(id) => structs.get(id as usize).map_or(0, |record| {
            record.fields.iter().fold(0, |sum, field| size(field.ty, structs).saturating_add(sum))
        }),
        Ty::Array(element, count) => size(align_sema::scalar_to_ty(element), structs).saturating_mul(count),
        _ => bytes(ty),
    }
}

/// No loop can be written with the forms which this accepts. Recursion runs into the limit.
fn check<'a>(f: &'a hir::Fn, bodies: &align_hash::HashMap<&'a str, &'a hir::Fn>, program: &hir::Program) -> Option<Callable> {
    enum Part<'a> {
        Expr(&'a hir::Expr),
        Block(&'a hir::Block),
        Call(&'a hir::Fn),
    }
    // With each part, the function which it is in, and whether some input skips it.
    let mut pending = vec![(f, Part::Call(f), false)];
    let mut cost = 0;
    let mut callable = Callable { stop: Stop::Vectors, work: 0, skipped: 0, chooses: false, gathers: gathers(f), stage: lanes::stage(f), reducer: lanes::reducer(f) };
    while let Some((f, part, skipped)) = pending.pop() {
        let mut works = |bytes: u32| {
            callable.work += bytes;
            callable.skipped += if skipped { bytes } else { 0 };
        };
        cost += 1;
        if cost > LIMIT {
            return None;
        }
        let expr = match part {
            Part::Call(f) => {
                // The caller of a function with a `borrow mut` or `out` parameter sees what was assigned.
                if f.param_modes.iter().any(|mode| !matches!(mode, ParamMode::ByValue | ParamMode::Borrow))
                    || !f.drop_locals.is_empty()
                    || !f.locals.iter().all(|local| is_value(local.ty) || matches!(local.ty, Ty::Struct(_) | Ty::Tuple(_)))
                {
                    return None;
                }
                pending.push((f, Part::Block(&f.body), skipped));
                continue;
            }
            Part::Block(block) => {
                for statement in &block.stmts {
                    match statement {
                        hir::Stmt::Let { init: value, .. }
                        | hir::Stmt::Assign { value, .. }
                        | hir::Stmt::Return(Some(value))
                        | hir::Stmt::Expr(value) => pending.push((f, Part::Expr(value), skipped)),
                        _ => return None,
                    }
                }
                pending.extend(block.value.as_deref().map(|value| (f, Part::Expr(value), skipped)));
                continue;
            }
            Part::Expr(expr) => expr,
        };
        match &expr.kind {
            // An `if` which returns has no value.
            E::If { cond, then, els } if is_value(expr.ty) || expr.ty == Ty::Unit => {
                callable.chooses = true;
                pending.extend([(f, Part::Expr(cond), skipped), (f, Part::Block(then), true), (f, Part::Block(els), true)]);
                continue;
            }
            E::Block(block) if is_value(expr.ty) || expr.ty == Ty::Unit => {
                pending.push((f, Part::Block(block), skipped));
                continue;
            }
            E::Unit => continue,
            // A record or tuple may only be read or passed on.
            E::Local(_) => continue,
            _ if !is_value(expr.ty) => return None,
            _ => {}
        }
        match &expr.kind {
            E::Int(_) | E::Float(_) | E::Char(_) | E::Str(_) | E::Bool(_) => {}
            E::Field { root, .. } => works(reading(f, *root, program)),
            E::TupleIndex { recv, .. } if matches!(recv.kind, E::Local(_)) => {}
            E::Unary { expr, .. } => pending.push((f, Part::Expr(expr), skipped)),
            // Not every number is a `char`.
            E::Cast(value) if expr.ty != Ty::Char && is_value(value.ty) => {
                works(match (value.ty, expr.ty) {
                    _ if matches!(value.kind, E::Int(_)) => 0,
                    // Elements of vectors change their width, with a test for what is too large.
                    (Ty::Float(from), Ty::Int(to)) if from.bits != to.bits => 8 * bytes(value.ty).max(bytes(expr.ty)),
                    (from, to) => bytes(from).max(bytes(to)),
                });
                pending.push((f, Part::Expr(value), skipped));
            }
            E::Binary { op, lhs, rhs, .. } => {
                let divides = matches!(op, BinOp::Div | BinOp::Rem) && matches!(expr.ty, Ty::Int(_));
                if divides && !matches!(rhs.kind, E::Int(n) if n > 0) {
                    return None;
                }
                let shifts = divides && matches!(rhs.kind, E::Int(n) if n & (n - 1) == 0);
                // Texts are rarely equal in length, so `==` costs less than a branch for each. The order of
                // two texts is a call.
                callable.stop = callable.stop.max(match (lhs.ty, op) {
                    (Ty::Str, BinOp::Eq | BinOp::Ne) => Stop::Blocks,
                    (Ty::Str, _) => Stop::Elements,
                    // Vectors divide by a literal with a shift, or with a product of twice the width.
                    (Ty::Int(IntTy { bits: 64, .. }), _) if divides && !shifts => Stop::Blocks,
                    (Ty::Float(_), BinOp::Rem) => Stop::Elements,
                    _ => Stop::Vectors,
                });
                let chooses = matches!(op, BinOp::And | BinOp::Or);
                callable.chooses |= chooses;
                works(bytes(lhs.ty) * match (lhs.ty, op) {
                    _ if chooses => 0,
                    // No common processor has vectors which multiply 64 bits.
                    (Ty::Int(IntTy { bits: 64, .. }), BinOp::Mul) | (_, BinOp::Div | BinOp::Rem) if !shifts => 4,
                    _ => 1,
                });
                pending.extend([(f, Part::Expr(lhs), skipped), (f, Part::Expr(rhs), skipped || chooses)]);
            }
            E::IntArith { op, mode: hir::ArithMode::Saturating, lhs, rhs } => {
                // No processor has a product which stops at the largest number. The one of `i64` takes the most, and is
                // the only one for which a branch in front of it is worth it in every reduction.
                let long = *op == BinOp::Mul && matches!(expr.ty, Ty::Int(IntTy { bits: 64, signed: true }));
                callable.stop = callable.stop.max(if long { Stop::Blocks } else { Stop::Vectors });
                works(bytes(expr.ty) * if long { 4 } else { 1 });
                pending.extend([(f, Part::Expr(lhs), skipped), (f, Part::Expr(rhs), skipped)]);
            }
            E::MathOp { fn_, operands } => {
                works(operands.iter().map(|operand| bytes(operand.ty)).max()? * if *fn_ == M::Sqrt { 4 } else { 1 });
                callable.stop = callable.stop.max(match fn_ {
                    M::Abs | M::Min | M::Max | M::Sqrt | M::Floor | M::Ceil | M::Round | M::RoundEven | M::Trunc
                    | M::ToBits | M::IsFinite | M::IsNan | M::IsInfinite => Stop::Vectors,
                    // A vector only on some processors, and a product.
                    M::Fma => Stop::Blocks,
                    M::Pow if matches!(operands[1].kind, E::Float(two) if two == 2.0) => Stop::Blocks,
                    // A call.
                    _ => Stop::Elements,
                });
                pending.extend(operands.iter().map(|operand| (f, Part::Expr(operand), skipped)));
            }
            E::Len(text) if text.ty == Ty::Str => pending.push((f, Part::Expr(text), skipped)),
            E::StrPredicate { kind, haystack, needle } => {
                callable.stop = callable.stop.max(match kind {
                    hir::StrPredKind::StartsWith | hir::StrPredKind::EndsWith => Stop::Blocks,
                    _ => Stop::Elements,
                });
                pending.extend([(f, Part::Expr(haystack), skipped), (f, Part::Expr(needle), skipped)]);
            }
            E::Call { func, args, .. } => {
                pending.push((f, Part::Call(bodies.get(func.as_str())?), skipped));
                pending.extend(args.iter().map(|arg| (f, Part::Expr(arg), skipped)));
            }
            _ => return None,
        }
    }
    Some(callable)
}

/// `fn a, x { a + … }` and the like, where nothing else reads the accumulator, and no `return` leaves it out.
pub(super) fn gathers(f: &hir::Fn) -> bool {
    let Some(value) = f.body.value.as_deref().filter(|value| f.body.stmts.is_empty() && computed::only_value(value)) else {
        return false;
    };
    let E::Binary { op, lhs, rhs, .. } = &value.kind else { return false };
    let is_accumulator = |expr: &hir::Expr| matches!(expr.kind, E::Local(local) if Some(&local) == f.params.first());
    let mut reads = 0;
    let mut pending = vec![value];
    while let Some(expr) = pending.pop() {
        reads += u32::from(is_accumulator(expr));
        pending.extend(align_sema::direct_expr_children(expr));
    }
    let in_vectors = match (value.ty, op) {
        (Ty::Int(int), BinOp::Mul) => int.bits < 64,
        (Ty::Int(_), BinOp::Add | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor) => true,
        _ => false,
    };
    in_vectors && reads == 1 && (is_accumulator(lhs) || is_accumulator(rhs))
}

fn is_value(ty: Ty) -> bool {
    matches!(ty, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Str)
}

pub(super) fn bytes(ty: Ty) -> u32 {
    match ty {
        Ty::Int(int) => u32::from(int.bits) / 8,
        Ty::Float(float) => u32::from(float.bits) / 8,
        Ty::Bool => 1,
        Ty::Char => 4,
        _ => 16,
    }
}

/// How the loop of `any` or `all` may stop, if it may.
pub(super) fn stop(known: &align_hash::HashMap<String, Callable>, stages: &[hir::Stage], reducer: &ReducerSpec<'_>) -> Option<Stop> {
    let ReducerSpec::AnyAll { func, .. } = reducer else { return None };
    let &Callable { mut stop, mut work, .. } = known.get(*func)?;
    for stage in stages {
        match &stage.kind {
            hir::StageKind::Map { func, .. } | hir::StageKind::Where { func, .. } => {
                let callable = known.get(func)?;
                stop = stop.max(callable.stop);
                work += callable.work;
            }
            hir::StageKind::WhereStrContains { .. } => stop = Stop::Elements,
            hir::StageKind::WhereField { .. } | hir::StageKind::Project { .. } => {}
        }
    }
    if computed::rejects(stages) && !computed::is_masked(known, stages, Some(func)) {
        return Some(Stop::Elements);
    }
    Some(if stop == Stop::Vectors && work <= LITTLE { Stop::Again } else { stop })
}

/// Elements of a block. A large one has enough vectors that its test does not count, and few enough
/// that what is computed behind the deciding element does not either. An input which is shorter than
/// that is looked at in small ones. LLVM unrolls a loop over eight elements before it looks for vectors,
/// and then keeps the branches of a predicate with `&&` or `||`, hence the sixteen before it.
pub(super) fn blocks(element: Ty, stages: &[hir::Stage]) -> &'static [usize] {
    match stages.iter().map(|stage| bytes(stage.out_ty)).fold(bytes(element), u32::max) {
        1 => &[128, 16, 8],
        2..=4 => &[64, 16, 8],
        8 => &[16, 4],
        _ => &[16],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_calls_which_nobody_can_miss_are_left_out() {
        let cases = [
            ("fn f(x: i64) -> bool = x > 3 && x % 7 != 1", Some(Stop::Blocks)),
            ("fn f(x: i64) -> bool = x % 2 == 0 && x / 1024 != 1", Some(Stop::Vectors)),
            ("fn f(x: f64) -> bool = (x / 0.0).abs() >= 2.5 || !(x == x)", Some(Stop::Vectors)),
            ("fn f(x: u8) -> bool = (x as i64 + 1).saturating_add(5).min(9) == 7", Some(Stop::Vectors)),
            ("fn f(x: char) -> bool = x == 'a'", Some(Stop::Vectors)),
            ("fn f(x: i32) -> bool = x / 10 == 3 || x % 7 == 1", Some(Stop::Vectors)),
            ("fn f(x: f64) -> bool = x.sqrt().floor() == 2.0 || x.is_nan()", Some(Stop::Vectors)),
            ("fn f(x: i32) -> bool = x.saturating_add(9) == 7", Some(Stop::Vectors)),
            ("fn f(x: i32) -> bool = x.saturating_mul(9) == 7", Some(Stop::Vectors)),
            ("fn f(x: i64) -> bool = x.saturating_mul(9) == 7", Some(Stop::Blocks)),
            ("fn f(x: f64) -> bool = x % 2.0 == 1.0", Some(Stop::Elements)),
            ("fn f(x: f64) -> bool = x.exp() > 2.0", Some(Stop::Elements)),
            ("fn f(x: f64) -> bool = x.pow(3.0) > 2.0", Some(Stop::Elements)),
            ("fn f(x: f64) -> bool = x.pow(2.0) > 2.0 && fma(x, x, 1.0) < 9.0", Some(Stop::Blocks)),
            ("fn f(x: i64) -> bool {\n  mut y := x\n  return bump(y) && y > 4\n}\nfn bump(borrow mut y: i64) -> bool {\n  y = y + 1\n  return true\n}", None),
            ("fn f(x: i64) -> bool {\n  if x < 0 { return false }\n  y := x * x\n  return if y > 10 { y < 100 } else { true }\n}", Some(Stop::Vectors)),
            ("fn f(x: i64) -> bool {\n  mut y := x\n  if x < 0 { y = 0 - x }\n  return y > 4\n}", Some(Stop::Vectors)),
            ("fn f(r: Row) -> bool = r.on && r.score > 1.0", Some(Stop::Vectors)),
            ("fn f(x: i64) -> bool = double(x) > 3\nfn double(x: i64) -> i64 = x + x", Some(Stop::Vectors)),
            ("fn f(x: str) -> bool = x == \"a\" || x < \"b\"", Some(Stop::Elements)),
            ("fn f(r: Row) -> bool = r.name == \"a\"", Some(Stop::Blocks)),
            ("fn f(x: str) -> bool = x.starts_with(\"a\") && x.len() > 4", Some(Stop::Blocks)),
            ("fn f(x: str) -> bool = x.contains(\"a\")", Some(Stop::Elements)),
            // Long, and in vectors all the same.
            ("fn f(x: i64) -> bool = x+x*3+x*5+x*7+x*9+x*11+x*13+x*15+x*17+x*19+x*21 > 3", Some(Stop::Vectors)),
            // It may stop the program.
            ("fn f(x: i64) -> bool = 10 / x > 1", None),
            ("fn f(x: i64) -> bool = 10 % x > 1", None),
            ("fn f(x: i64) -> bool = [1, 2, 3][x] > 1", None),
            ("fn f(x: i64) -> bool { return half(x) > 1 }\nfn half(x: i64) -> i64 = 100 / x", None),
            // It may not end.
            ("fn f(x: i64) -> bool { loop { if x > 3 { break }\n }\n return true }", None),
            ("fn f(x: i64) -> bool = if x > 3 { true } else { f(x) }", None),
            // Somebody can see it.
            ("fn f(x: i64) -> bool {\n  print(x)\n  return x > 1\n}", None),
            ("fn f(x: i64) -> bool = said(x) > 1\nfn said(x: i64) -> i64 {\n  print(x)\n  return x\n}", None),
        ];
        for (source, wanted) in cases {
            let source = format!("Row {{ on: bool, score: f64, name: str }}\n{source}\nfn main() -> i32 = 0\n");
            let mut diagnostics = align_diag::Diagnostics::new();
            let tokens = align_lexer::tokenize(0, &source, &mut diagnostics);
            let file = align_parser::parse_file(tokens, &mut diagnostics);
            let hir = align_sema::check_file(&file, &mut diagnostics);
            assert!(!diagnostics.has_errors(), "{source}{:?}", diagnostics.iter().map(|d| &d.message).collect::<Vec<_>>());
            assert_eq!(callables(&hir).get("f").map(|callable| callable.stop), wanted, "{source}");
        }
    }
}
