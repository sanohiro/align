//! Plan 475. A loop has vectors only if its body is free of branches which LLVM cannot remove. It makes a
//! `switch` out of `&&` and `||` between comparisons of one value, and that is one. So a function gets a second
//! form for loops which could have vectors: it computes the right side of `&&` and `||` and both values of an
//! `if`, also where they are not needed. Other callers get the form with branches, which is the faster one there.

use super::*;
use early_exit::{Callable, Stop};
use hir::ExprKind as E;

/// The most that is computed without need, in bytes of operands. A register holds 16.
const SKIPPED: u32 = 128;

/// The functions which are lowered in the computed form.
#[derive(Default)]
pub(super) struct Forms {
    computed: align_hash::HashSet<String>,
    /// Those of them which somebody also calls in the other form. They exist twice.
    copied: align_hash::HashSet<String>,
}

impl Forms {
    pub(super) fn is_computed(&self, function: &str) -> bool {
        self.computed.contains(function) && !self.copied.contains(function)
    }

    /// The names of the second forms, and of what they are made of.
    pub(super) fn copies<'a>(&'a self, program: &'a hir::Program) -> impl Iterator<Item = (String, &'a hir::Fn)> {
        let copied = program.fns.iter().filter(|f| self.copied.contains(&f.name));
        copied.map(|f| (copy_name(&f.name), f))
    }

    pub(super) fn copy_of(&self, function: &str) -> Option<ProgramCall> {
        self.copied.contains(function).then(|| ProgramCall::from_validated(&copy_name(function)))
    }
}

fn copy_name(function: &str) -> String {
    // Not `f$computed`, which is the function `computed` of a module `f`.
    format!("{function}$$computed")
}

type Callables = align_hash::HashMap<String, Callable>;

/// Whether LLVM could give a loop over the elements vectors: all callables compute numbers, and nothing after a
/// `where` depends on which elements are left. `folds` is for reductions which can take any element without
/// changing the result.
pub(super) fn is_straight(callables: &Callables, stages: &[hir::Stage], terminal: Option<&str>, folds: bool) -> bool {
    let numbers = |func: &str| callables.get(func).is_some_and(|callable| callable.stop == Stop::Vectors);
    terminal.is_none_or(numbers)
        && stages.iter().all(|stage| match &stage.kind {
            hir::StageKind::Map { func, .. } => numbers(func),
            hir::StageKind::Where { func, .. } => folds && numbers(func),
            hir::StageKind::WhereField { .. } => folds,
            hir::StageKind::Project { .. } => true,
            hir::StageKind::WhereStrContains { .. } => false,
        })
}

/// Whether `reduce` with this callable can take any element without changing the result.
pub(super) fn gathers(callables: &Callables, reducer: &str) -> bool {
    callables.get(reducer).is_some_and(|callable| callable.gathers)
}

/// Whether a `where` leaves elements out.
pub(super) fn rejects(stages: &[hir::Stage]) -> bool {
    stages.iter().any(|stage| !matches!(stage.kind, hir::StageKind::Map { .. } | hir::StageKind::Project { .. }))
}

/// Whether the callables behind a `where` are called for rejected elements too, whose results are then left out.
/// With a branch instead, LLVM knows no minimum or maximum, adds floats up one after another behind it, and makes a
/// `switch` out of several comparisons of one value. None of these loops gets vectors.
pub(super) fn is_masked(callables: &Callables, stages: &[hir::Stage], terminal: Option<&str>) -> bool {
    let work = |func: &str| callables.get(func).map(|callable| callable.work);
    let (mut rejects, mut skipped) = (false, 0);
    for stage in stages {
        match &stage.kind {
            hir::StageKind::Map { func, .. } | hir::StageKind::Where { func, .. } => {
                let Some(work) = work(func) else { return false };
                skipped += if rejects { work } else { 0 };
                rejects |= matches!(stage.kind, hir::StageKind::Where { .. });
            }
            hir::StageKind::WhereField { .. } => rejects = true,
            _ => {}
        }
    }
    rejects && skipped + terminal.and_then(work).unwrap_or(0) <= SKIPPED
}

/// Who wants which form. A function which is not mentioned here has only the one with branches, which is right
/// for everybody.
pub(super) fn forms(program: &hir::Program, callables: &Callables, per_unit: bool) -> Forms {
    let has_choice = |func: &str| {
        callables.get(func).is_some_and(|callable| callable.stop == Stop::Vectors && callable.chooses && callable.skipped <= SKIPPED)
    };
    if !program.fns.iter().any(|f| has_choice(&f.name)) {
        return Forms::default();
    }
    let mut calls: align_hash::HashMap<&str, Vec<&str>> = align_hash::HashMap::default();
    let (mut wants_computed, mut wants_branching) = (Vec::new(), Vec::new());
    for f in &program.fns {
        if per_unit && (f.origin.is_exportable() || f.origin == hir::FnOrigin::ImportedInline) {
            wants_branching.push(f.name.as_str());
        }
        let chooses = has_choice(&f.name);
        align_sema::for_each_expr(&f.body, |expr| {
            // The last callable, and whether the order of the elements does not count. A loop which is not
            // mentioned has branches.
            let (source, stages, terminal, folds) = match &expr.kind {
                E::Call { func, .. } if chooses => return calls.entry(&f.name).or_default().push(func),
                E::Call { func, .. } | E::FnValue(func) | E::Closure { lifted: func, .. } => return wants_branching.push(func),
                E::ArraySum { source, stages, .. } | E::ArrayCount { source, stages } | E::ArrayMinMax { source, stages, .. } => {
                    (source, stages, None, Some(true))
                }
                E::ArrayAnyAll { source, stages, func, .. } => (source, stages, Some(func), Some(true)),
                E::ArrayReduce { source, stages, func, .. } => (source, stages, Some(func), Some(gathers(callables, func))),
                E::ArrayParMap { source, stages, func, .. } => (source, stages, Some(func), Some(false)),
                E::ArrayScan { source, stages, func, .. } | E::ArrayPartition { source, stages, func, .. } => {
                    (source, stages, Some(func), None)
                }
                E::ArrayToArray { source, stages, .. } | E::ArrayMapInto { source, stages, .. } | E::ArraySort { source, stages, .. } => {
                    (source, stages, None, Some(false))
                }
                E::ArraySortBy { source, stages, key_func: func, .. } | E::ArraySortCmp { source, stages, cmp_func: func, .. } => {
                    wants_branching.push(func);
                    // Splitting by pivots asks for one bit of each element. The insertion and the merges branch on it.
                    if matches!(expr.kind, E::ArraySortCmp { .. }) {
                        wants_computed.push(func.as_str());
                    }
                    (source, stages, None, Some(false))
                }
                _ => return,
            };
            let straight = !matches!(source.ty, Ty::JsonScanner(_))
                && folds.is_some_and(|folds| is_straight(callables, stages, terminal.map(String::as_str), folds));
            let wants = if straight { &mut wants_computed } else { &mut wants_branching };
            wants.extend(terminal.map(String::as_str));
            wants.extend(stages.iter().filter_map(|stage| match &stage.kind {
                hir::StageKind::Map { func, .. } | hir::StageKind::Where { func, .. } => Some(func.as_str()),
                _ => None,
            }));
        });
    }
    // What a function calls is wanted in its own form.
    let closed = |mut wants: Vec<_>| {
        let mut form = align_hash::HashSet::default();
        while let Some(func) = wants.pop() {
            if has_choice(func) && form.insert(func.to_string()) {
                wants.extend(calls.get(func).into_iter().flatten());
            }
        }
        form
    };
    let (computed, branching) = (closed(wants_computed), closed(wants_branching));
    Forms { copied: computed.intersection(&branching).cloned().collect(), computed }
}

/// What a pipeline calls for each element.
pub(super) fn callable(b: &Builder, func: &str, straight: bool) -> ProgramCall {
    let copy = if straight { b.ctx.computed_forms.copy_of(func) } else { None };
    copy.unwrap_or_else(|| ProgramCall::from_validated(func))
}

/// The values of an `if` which only chooses between two numbers.
pub(super) fn values<'a>(ty: Ty, then: &'a hir::Block, els: &'a hir::Block) -> Option<(&'a hir::Expr, &'a hir::Expr)> {
    matches!(ty, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char).then_some(())?;
    Some((value(then)?, value(els)?))
}

fn value(block: &hir::Block) -> Option<&hir::Expr> {
    block.value.as_deref().filter(|value| block.stmts.is_empty() && only_value(value))
}

/// Whether an expression has nothing but a value: no binding, no assignment and no `return`.
pub(super) fn only_value(expr: &hir::Expr) -> bool {
    match &expr.kind {
        E::Block(block) => value(block).is_some(),
        E::If { cond, then, els } => only_value(cond) && value(then).is_some() && value(els).is_some(),
        _ => align_sema::direct_expr_children(expr).into_iter().all(only_value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked(source: &str) -> hir::Program {
        let mut diagnostics = align_diag::Diagnostics::new();
        let tokens = align_lexer::tokenize(0, source, &mut diagnostics);
        let file = align_parser::parse_file(tokens, &mut diagnostics);
        let hir = align_sema::check_file(&file, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{source}{:?}", diagnostics.iter().map(|d| &d.message).collect::<Vec<_>>());
        hir
    }

    #[test]
    fn little_is_computed_for_rejected_elements() {
        let hir = checked(
            "Small { a: i64, b: i64, c: i64, d: i64, e: i64, f: i64 }\nLarge { a: i64, b: i64, c: i64, d: i64, e: i64, f: i64, rest: [i64; 20] }\n\
             fn keep(x: i64) -> bool = x > 9\nfn little(x: i64) -> i64 = x + 1\nfn much(x: i64) -> i64 = x*x*x*x*x*x\n\
             fn small(r: Small) -> i64 = r.a + r.b + r.c + r.d + r.e + r.f\nfn large(r: Large) -> i64 = r.a + r.b + r.c + r.d + r.e + r.f\n\
             fn called(r: Large) -> i64 = weigh(1, r)\nfn weigh(k: i64, r: Large) -> i64 = r.a + r.b + r.c + r.d + r.e + r.f + k\n\
             fn once(x: i64) -> i64 = (x as f64 * 1.5) as i32 as i64\nfn twice(x: i64) -> i64 = ((x as f64 * 1.5) as i32 as f64 * 0.7) as i32 as i64\n\
             fn even(x: i64) -> bool = x % 2 == 0\nfn far(x: i64) -> bool = much(x) > 9\n\
             fn add(a: i64, x: i64) -> i64 = a + x\nfn add_much(a: i64, x: i64) -> i64 = a + much(x)\nfn main() -> i32 = 0\n",
        );
        let callables = early_exit::callables(&hir);
        let stages = |names: &[&str]| -> Vec<hir::Stage> {
            let stage = |name: &&str| match *name {
                "keep" => hir::Stage { kind: hir::StageKind::Where { func: "keep".to_string(), captures: Vec::new() }, out_ty: i64_ty() },
                name => hir::Stage { kind: hir::StageKind::Map { func: name.to_string(), captures: Vec::new() }, out_ty: i64_ty() },
            };
            names.iter().map(stage).collect()
        };
        for (names, reducer, masked) in [
            (&["keep"][..], None, true),
            (&["keep", "little"], Some("add"), true),
            (&["much", "keep"], Some("add"), true),
            (&["keep", "much"], None, false),
            (&["keep", "much", "keep"], None, false),
            // Each number of a large record may be in another cache line.
            (&["keep", "small"], None, true),
            (&["keep", "large"], None, false),
            (&["keep", "called"], None, false),
            (&["keep", "once"], None, true),
            (&["keep", "twice"], None, false),
            (&["keep"], Some("add_much"), false),
            // Nothing is rejected, so there is nothing to leave out.
            (&["little"], Some("add_much"), false),
        ] {
            assert_eq!(is_masked(&callables, &stages(names), reducer), masked, "{names:?} {reducer:?}");
        }
        // `any` and `all` look at one element after the other then.
        for (names, func, stop) in [
            (&["keep"][..], "keep", Stop::Again),
            (&["keep"], "even", Stop::Vectors),
            (&["keep"], "far", Stop::Elements),
            (&["keep", "much"], "even", Stop::Elements),
            (&["much"], "even", Stop::Vectors),
            (&[], "far", Stop::Vectors),
        ] {
            let reducer = ReducerSpec::AnyAll { func, captures: &[], all: false };
            assert_eq!(early_exit::stop(&callables, &stages(names), &reducer), Some(stop), "{names:?} {func}");
        }
    }

    #[test]
    fn a_loop_which_could_have_vectors_gets_the_computed_form() {
        const F: &str = "fn f(x: i64) -> bool = x == 1 || x == 5 || x == 9";
        // Whether `f` is computed, and whether it exists in both forms.
        let cases = [
            (F, "xs.where(f).count()", (true, false)),
            (F, "xs.where(f).map(fn x { x * 3 }).sum()", (true, false)),
            (F, "if xs.any(f) { 1 } else { 0 }", (true, false)),
            (F, "xs.map(f).to_array().len()", (true, false)),
            (F, "xs.map(f).reduce(0, fn a, x { if x { a * 3 } else { a + 1 } })", (true, false)),
            (F, "xs.where(f).reduce(0, fn a, x { a + x })", (true, false)),
            (F, "xs.where(f).reduce(-1, fn a, x { x * 3 & a })", (true, false)),
            (F, "xs.where(f).min()", (true, false)),
            (F, "xs.par_map(f).len()", (true, false)),
            ("fn f(x: i64) -> bool = x as i32 / 10 == 3 || (x as f64).sqrt().floor() == 2.0 || (x as f64).is_nan()", "xs.where(f).count()", (true, false)),
            ("fn f(x: i64) -> bool = g(x) || x == 9\nfn g(x: i64) -> bool = x > 1 && x < 5", "xs.where(f).count()", (true, false)),
            ("fn f(x: i64) -> i64 {\n  hit := x == 1 || x == 5\n  return if hit { 0 } else { x }\n}", "xs.map(f).sum()", (true, false)),
            // Somebody else branches on it.
            (F, "xs.where(f).count() + (if f(xs.len()) { 1 } else { 0 })", (true, true)),
            (F, "xs.where(f).count() + xs.where(f).to_array().len()", (true, true)),
            (F, "xs.where(f).count() + xs.where(f).sort().len()", (true, true)),
            (F, "xs.where(f).count() + taken(f)", (true, true)),
            (F, "{ k := xs.len()\n  g := fn x: i64 { f(x) && x != k }\n  return xs.where(f).count() + (if g(3) { 1 } else { 0 }) }", (true, true)),
            (F, "xs.where(f).count() + xs.where(fn x { x / 3 == 2 && f(x) }).count()", (true, true)),
            (F, "{ (a, b) := xs.partition(f)\n  return xs.where(f).count() + a.len() - b.len() }", (true, true)),
            (F, "xs.where(f).count() + xs.sort_by(fn a, b { f(a) && !f(b) }).len()", (true, true)),
            (F, "xs.where(f).count() + xs.scan(0, fn a, x { if f(x) { a } else { a + x } }).sum()", (true, true)),
            // What follows depends on how many elements are left, or on the one before.
            (F, "xs.where(f).to_array().len()", (false, false)),
            (F, "xs.where(f).reduce(0, fn a, x { a * 3 + x })", (false, false)),
            (F, "xs.where(f).reduce(0, fn a, x { a + (x & a) })", (false, false)),
            (F, "xs.where(f).par_map(fn x { x + 3 }).len()", (false, false)),
            (F, "xs.scan(0, fn a, x { if f(x) { a } else { a + x } }).sum()", (false, false)),
            // Something else in the loop has no vectors.
            (F, "xs.where(f).where(fn x { xs[x] == 3 }).count()", (false, false)),
            // Nothing to choose, too much for nothing, not a number for every input, or a local which a call changes.
            ("fn f(x: i64) -> bool = x * x > 9", "xs.where(f).count()", (false, false)),
            ("fn f(x: i64) -> bool = x > 9 && x*x*x*5 + x*x*7 != 78", "xs.where(f).count()", (false, false)),
            ("fn f(x: i64) -> bool = x > 9 && 100 / x > 3", "xs.where(f).count()", (false, false)),
            ("fn f(x: i64) -> bool = (x as f64).exp() > 9.0 && x != 5", "xs.where(f).count()", (false, false)),
            (
                "fn f(x: i64) -> bool {\n  mut n := x\n  hit := x > 3 && bump(n)\n  return hit || n == 2\n}\nfn bump(borrow mut n: i64) -> bool {\n  n = n + 1\n  return n > 0\n}",
                "xs.where(f).count()",
                (false, false),
            ),
        ];
        for (function, value, wanted) in cases {
            let source = format!("{function}\nfn used(xs: slice<i64>) -> i64 = {value}\nfn taken(g: fn(i64) -> bool) -> i64 = if g(3) {{ 1 }} else {{ 0 }}\nfn main() -> i32 = 0\n");
            let hir = checked(&source);
            let forms = forms(&hir, &early_exit::callables(&hir), false);
            assert_eq!((forms.computed.contains("f"), forms.copy_of("f").is_some()), wanted, "{source}");
        }
    }
}
