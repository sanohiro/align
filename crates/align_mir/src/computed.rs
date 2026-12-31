//! Plan 475. A loop has vectors only if its body is free of branches which LLVM cannot remove. It makes a
//! `switch` out of `&&` and `||` between comparisons of one value, and that is one. So a function gets a second
//! form for loops which could have vectors: it computes the right side of `&&` and `||` and both values of an
//! `if`, also where they are not needed. Other callers get the form with branches, which is the faster one there.

use super::*;
use early_exit::{Callable, Stop};
use hir::ExprKind as E;

/// The most that is computed without need, in bytes of operands. A register holds 16.
const SKIPPED: u32 = 128;
/// The largest element which is written although it may not be kept, in bytes.
const WRITTEN: u32 = 64;
/// The most numbers and pointers in such an element. Each is loaded and stored for itself.
const PARTS: u32 = 8;
/// The most work of a loop in which counting takes as long, in bytes of operands.
const SHORT: u32 = 128;
/// The most columns from which a row is put together although it may not be kept.
const COLUMNS: usize = 6;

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

/// Whether a loop writes every element behind the kept ones, and only the end asks whether it is one. A branch which
/// nobody can foresee takes longer than that. Behind the first `where` nobody may tell that a callable was called.
/// `folds` is for `scan`, where each element waits for the one before, also for a rejected one. With a branch it does not,
/// so what makes it wait has to be quick: one operation on integers.
pub(super) fn appends(
    callables: &Callables,
    structs: &[hir::StructDef],
    source: Ty,
    stages: &[hir::Stage],
    terminal: Option<&str>,
    folds: bool,
    element: Ty,
) -> bool {
    let columns = match (source, element) {
        (Ty::Soa(id), Ty::Struct(_)) => structs.get(id as usize).map_or(usize::MAX, |row| row.fields.len()),
        _ => 0,
    };
    rejects(stages)
        && columns <= COLUMNS
        && (!folds || terminal.is_some_and(|func| gathers(callables, func)))
        && is_cheap(callables, structs, stages, terminal, element, 1)
}

/// Whether counting takes as long as the work in a loop which appends numbers. LLVM unrolls it only if it stores what it
/// has loaded or the first operation on that, or for some processors. A callable which nobody knows may be long, have a
/// loop, or end the program: then the count stays in each round, and only the code grows.
pub(super) fn is_short(callables: &Callables, stages: &[hir::Stage], terminal: Option<&str>, element: Ty) -> bool {
    let work = |func: &str| callables.get(func).filter(|callable| callable.stop <= Stop::Blocks).map(|callable| callable.work);
    let work = stages.iter().try_fold(0, |sum, stage| match &stage.kind {
        hir::StageKind::Map { func, .. } | hir::StageKind::Where { func, .. } => Some(sum + work(func)?),
        hir::StageKind::WhereStrContains { .. } => None,
        hir::StageKind::WhereField { .. } | hir::StageKind::Project { .. } => Some(sum),
    }).zip(terminal.map_or(Some(0), work));
    work.is_some_and(|(stages, last)| stages + last <= SHORT) && matches!(element, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char)
}

/// The same for `partition`, which writes every element into both arrays.
pub(super) fn splits(
    callables: &Callables,
    structs: &[hir::StructDef],
    stages: &[hir::Stage],
    predicate: &str,
    element: Ty,
) -> bool {
    is_cheap(callables, structs, stages, Some(predicate), element, 2)
}

/// Whether what is behind the first `where` is little work for a rejected element, and so is writing it `times` times.
fn is_cheap(
    callables: &Callables,
    structs: &[hir::StructDef],
    stages: &[hir::Stage],
    terminal: Option<&str>,
    element: Ty,
    times: u32,
) -> bool {
    let work = |func: &str| callables.get(func).filter(|callable| callable.stop <= Stop::Blocks).map(|callable| callable.work);
    let mut behind = stages.iter().skip_while(|stage| !rejects(std::slice::from_ref(stage))).skip(1);
    let skipped = behind.try_fold(0, |sum, stage| match &stage.kind {
        hir::StageKind::Map { func, .. } | hir::StageKind::Where { func, .. } => Some(sum + work(func)?),
        hir::StageKind::WhereStrContains { .. } => None,
        hir::StageKind::WhereField { .. } | hir::StageKind::Project { .. } => Some(sum),
    });
    let last = if rejects(stages) { terminal.map_or(Some(0), work) } else { Some(0) };
    skipped.zip(last).is_some_and(|(skipped, last)| skipped + last <= SKIPPED)
        && parts(element, structs).is_some_and(|parts| {
            parts <= PARTS / times && align_sema::ty_abi_layout(element, structs, &[], &[], &[]).0 <= u64::from(WRITTEN / times)
        })
}

/// The numbers and pointers in a value which is only copied.
fn parts(ty: Ty, structs: &[hir::StructDef]) -> Option<u32> {
    match ty {
        Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char => Some(1),
        Ty::Str => Some(2),
        Ty::Struct(id) => structs.get(id as usize)?.fields.iter().try_fold(0u32, |sum, field| sum.checked_add(parts(field.ty, structs)?)),
        Ty::Array(element, count) => parts(align_sema::scalar_to_ty(element), structs)?.checked_mul(count),
        _ => None,
    }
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
    let in_ranges = |source, stages: &[hir::Stage]| {
        align_sema::par_map_parallelizable(source, stages, &program.structs, &program.tuples, &program.enums, &program.tagged_types)
    };
    let mut calls: align_hash::HashMap<&str, Vec<&str>> = align_hash::HashMap::default();
    let (mut wants_computed, mut wants_branching) = (Vec::new(), Vec::new());
    for f in &program.fns {
        if per_unit && (f.origin.is_exportable() || f.origin == hir::FnOrigin::ImportedInline) {
            wants_branching.push(f.name.as_str());
        }
        let chooses = has_choice(&f.name);
        let mut summed: Option<*const hir::Expr> = None;
        align_sema::for_each_expr(&f.body, |expr| {
            // The last callable, and whether the order of the elements does not count. A loop which is not
            // mentioned has branches.
            let (source, stages, terminal, folds) = match &expr.kind {
                E::Call { func, .. } if chooses => return calls.entry(&f.name).or_default().push(func),
                E::Call { func, .. } | E::FnValue(func) | E::Closure { lifted: func, .. } => return wants_branching.push(func),
                // The threads add up without the array, and the callable is the last stage (`par_kernel`).
                E::ArraySum { source: mapped, stages: none, .. }
                    if none.is_empty()
                        && let E::ArrayParMap { source, stages, func, elem: Ty::Int(_), .. } = &mapped.kind
                        && in_ranges(source.ty, stages) =>
                {
                    summed = Some(&raw const **mapped);
                    (source, stages, Some(func), Some(true))
                }
                E::ArrayParMap { .. } if summed == Some(&raw const *expr) => return,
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
            let terminal = terminal.map(String::as_str);
            let straight = !matches!(source.ty, Ty::JsonScanner(_))
                && (folds.is_some_and(|folds| is_straight(callables, stages, terminal, folds))
                    || match &expr.kind {
                        E::ArrayPartition { func, elem, .. } => splits(callables, &program.structs, stages, func, *elem),
                        E::ArrayToArray { .. } | E::ArrayParMap { .. } | E::ArrayScan { .. } | E::ArraySort { .. }
                        | E::ArraySortBy { .. } | E::ArraySortCmp { .. } => {
                            let folds = matches!(expr.kind, E::ArrayScan { .. });
                            appends(callables, &program.structs, source.ty, stages, terminal, folds, element_ty(expr.ty, expr.ty))
                        }
                        _ => false,
                    });
            let wants = if straight { &mut wants_computed } else { &mut wants_branching };
            wants.extend(terminal);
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
    fn a_small_element_is_written_although_it_may_be_rejected() {
        let hir = checked(
            "Small { a: i64, b: str, c: i32, d: [i64; 4] }\nLarge { a: Small, b: i64 }\nOwned { a: i64, b: string }\n\
             Six { a: i8, b: i8, c: i8, d: i8, e: i8, f: i8 }\nNine { a: Six, b: i8, c: i8, d: i8 }\nPadded { a: Pad, b: Pad, c: Pad, d: Pad }\nPad { a: i64, b: bool }\nLarger { a: Padded, b: Pad }\nSeven { a: i8, b: i8, c: i8, d: i8, e: i8, f: i8, g: i8 }\n\
             fn keep(x: i64) -> bool = x > 9\nfn little(x: i64) -> i64 = x + 1\nfn much(x: i64) -> i64 = x*x*x*x*x*x\nfn fails(x: i64) -> i64 = 9 / x\n\
             fn add(a: i64, x: i64) -> i64 = a + x\nfn least(a: i64, x: i64) -> i64 = a.min(x)\nfn add_twice(a: i64, x: i64) -> i64 = a * 2 + x\nfn add_float(a: f64, x: f64) -> f64 = a + x\n\
             fn even(x: i64) -> bool = x % 2 == 0\nfn is_word(x: str) -> bool = x == \"word\"\nfn has_word(x: str) -> bool = x.contains(\"word\")\nfn main() -> i32 = 0\n",
        );
        let id = |name: &str| hir.structs.iter().position(|s| s.name.ends_with(name)).unwrap() as u32;
        let record = |name: &str| Ty::Struct(id(name));
        let callables = early_exit::callables(&hir);
        let stages = |names: &[&str]| -> Vec<hir::Stage> {
            let stage = |name: &&str| {
                let func = name.to_string();
                let kind = match *name {
                    "field" => hir::StageKind::WhereField { field: 0 },
                    "keep" | "even" | "is_word" | "has_word" => hir::StageKind::Where { func, captures: Vec::new() },
                    _ => hir::StageKind::Map { func, captures: Vec::new() },
                };
                hir::Stage { kind, out_ty: i64_ty() }
            };
            names.iter().map(stage).collect()
        };
        let array = Ty::Slice(align_sema::Scalar::Int(IntTy { bits: 64, signed: true }));
        for (source, names, terminal, element, wanted) in [
            (array, &["keep"][..], None, i64_ty(), true),
            (array, &["little"], None, i64_ty(), false),
            // Whatever is in front of the first `where`, and that itself, is computed for every element.
            (array, &["fails", "has_word", "is_word"], None, Ty::Str, true),
            (array, &["keep", "has_word"], None, Ty::Str, false),
            (array, &["keep", "little", "even"], Some("little"), i64_ty(), true),
            (array, &["keep", "much"], None, i64_ty(), false),
            (array, &["keep"], Some("fails"), i64_ty(), false),
            (array, &["field"], None, record("Small"), true),
            (array, &["field"], None, record("Large"), false),
            (array, &["field"], None, record("Owned"), false),
            (array, &["field"], None, record("Nine"), false),
            (array, &["field"], None, record("Padded"), true),
            (array, &["field"], None, record("Larger"), false),
            (Ty::Soa(id("Six")), &["field"], None, record("Six"), true),
            (Ty::Soa(id("Seven")), &["field"], None, record("Seven"), false),
            (Ty::Soa(id("Seven")), &["field"], None, i64_ty(), true),
        ] {
            let appends = appends(&callables, &hir.structs, source, &stages(names), terminal, false, element);
            assert_eq!(appends, wanted, "{names:?} {terminal:?} {element:?}");
        }
        for (reducer, element, wanted) in [
            ("add", i64_ty(), true),
            ("least", i64_ty(), false),
            ("add_twice", i64_ty(), false),
            ("add_float", Ty::Float(align_sema::FloatTy { bits: 64 }), false),
        ] {
            let appends = appends(&callables, &hir.structs, array, &stages(&["keep"]), Some(reducer), true, element);
            assert_eq!(appends, wanted, "{reducer}");
        }
        for (names, predicate, element, wanted) in [
            (&[][..], "has_word", Ty::Str, true),
            (&["keep"], "even", i64_ty(), true),
            (&["keep"], "has_word", Ty::Str, false),
            (&[], "keep", record("Small"), false),
        ] {
            assert_eq!(splits(&callables, &hir.structs, &stages(names), predicate, element), wanted, "{names:?} {predicate}");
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
            (F, "xs.where(f).count() + xs.where(f).reduce(0, fn a, x { a * 3 + x })", (true, true)),
            (F, "xs.where(f).count() + taken(f)", (true, true)),
            (F, "{ k := xs.len()\n  g := fn x: i64 { f(x) && x != k }\n  return xs.where(f).count() + (if g(3) { 1 } else { 0 }) }", (true, true)),
            (F, "xs.where(f).count() + xs.where(fn x { x / 3 == 2 && f(x) }).count()", (true, true)),
            (F, "{ (a, b) := xs.partition(f)\n  return a.len() - b.len() }", (true, false)),
            (F, "xs.where(f).count() + xs.sort_by(fn a, b { f(a) && !f(b) }).len()", (true, true)),
            (F, "xs.where(f).count() + xs.scan(0, fn a, x { if f(x) { a } else { a + x } }).sum()", (true, true)),
            // The end of the new array asks, and no branch.
            (F, "xs.where(f).to_array().len()", (true, false)),
            (F, "xs.where(f).sort()[0]", (true, false)),
            (F, "xs.where(f).scan(0, fn a, x { a + x * 3 }).len()", (true, false)),
            (F, "xs.where(f).scan(0, fn a, x { a * 3 + x }).len()", (false, false)),
            // Several threads run the loops which one of them would. Their sum is a fold with one more stage.
            (F, "xs.where(f).par_map(fn x { x + 3 }).len()", (true, false)),
            (F, "xs.where(f).par_map(fn x { 100 / x }).len()", (false, false)),
            (F, "xs.where(f).par_map(fn x { x + 3 }).sum()", (true, false)),
            (F, "xs.where(f).par_map(fn x { 100 / x }).sum()", (false, false)),
            (F, "xs.par_map(fn x { if f(x) { x } else { 1 } }).sum()", (true, false)),
            (F, "{ rows := xs.map(fn x { Row { id: x, on: x > 3 } }).to_array()\n  return arena {\n    columns := rows.to_soa()\n    columns.id.where(f).par_map(fn x { x + 3 }).len()\n  } }", (true, false)),
            (F, "xs.where(f).map(fn x { 100 / x }).to_array().len()", (false, false)),
            // What follows depends on how many elements are left, or on the one before.
            (F, "xs.where(f).reduce(0, fn a, x { a * 3 + x })", (false, false)),
            (F, "xs.where(f).reduce(0, fn a, x { a + (x & a) })", (false, false)),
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
            let source = format!("Row {{ id: i64, on: bool }}\n{function}\nfn used(xs: slice<i64>) -> i64 = {value}\nfn taken(g: fn(i64) -> bool) -> i64 = if g(3) {{ 1 }} else {{ 0 }}\nfn main() -> i32 = 0\n");
            let hir = checked(&source);
            let forms = forms(&hir, &early_exit::callables(&hir), false);
            assert_eq!((forms.computed.contains("f"), forms.copy_of("f").is_some()), wanted, "{source}");
        }
    }
}
