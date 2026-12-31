//! Plan 487. The kernel of a `par_map` runs the elements from `start` to `end`. It is a function of this unit, lowered from
//! the pipeline as one thread runs it, so it has everything which the loops of one thread have: vectors, lanes, no branch
//! behind a `where`, and rounds of several elements.

use super::*;
use hir::ExprKind as E;

/// The parameters of each kernel: where the results go, and the elements. Behind them stands what it captures, with the
/// source first.
const OUT: Slot = 0;
const START: Slot = 1;
const END: Slot = 2;
const CAPTURED: Slot = 3;

/// What the caller evaluates once and all threads read.
#[derive(Default)]
struct Captured {
    values: Vec<Operand>,
    types: Vec<Ty>,
}

impl Captured {
    /// The parameter of the kernel which has the value.
    fn add(&mut self, value: Operand, ty: Ty, span: Span) -> hir::Expr {
        self.values.push(value);
        self.types.push(ty);
        local(CAPTURED + self.values.len() as Slot - 1, ty, span)
    }

    /// The same value inside the kernel, unless the evaluation leaves the function. LLVM should know a literal there too.
    fn evaluate(&mut self, b: &mut Builder, value: &hir::Expr) -> Option<hir::Expr> {
        let lowered = lower_expr(b, value);
        lowering_continues(b).then_some(())?;
        Some(match value.kind {
            E::Int(_) | E::Float(_) | E::Bool(_) | E::Char(_) | E::Str(_) => value.clone(),
            _ => self.add(lowered, value.ty, value.span),
        })
    }

    fn evaluate_all(&mut self, b: &mut Builder, values: &[hir::Expr]) -> Option<Vec<hir::Expr>> {
        values.iter().map(|value| self.evaluate(b, value)).collect()
    }
}

/// The source of the pipeline.
struct Source {
    /// The view whose elements the kernel reads, a parameter of it.
    view: hir::Expr,
    /// How many elements of the view make one of the pipeline, for `chunks`.
    width: Option<hir::Expr>,
    count: Operand,
    /// Who keeps the elements, if the caller has to free them afterwards.
    owner: Option<Operand>,
}

/// Lower `par_map(f)`, or its sum if the plan says so. Everything is evaluated in the order of the source text.
pub(super) fn lower(b: &mut Builder, e: &hir::Expr, plan: PlanDecision) -> Operand {
    let E::ArrayParMap { source, stages, func, captures, elem } = &e.kind else {
        b.terminate(Term::Unreachable);
        return terminated_operand();
    };
    let mut captured = Captured::default();
    let Some(input) = lower_source(b, source, &mut captured) else { return Operand::Const(Const::Unit) };
    let mut inner = Vec::with_capacity(stages.len() + 1);
    for stage in stages {
        // `lower_expr` knows an expression by its address, so it has to see the ones of the program and no copies.
        let kind = match &stage.kind {
            hir::StageKind::Map { func, captures } => captured
                .evaluate_all(b, captures)
                .map(|captures| hir::StageKind::Map { func: func.clone(), captures }),
            hir::StageKind::Where { func, captures } => captured
                .evaluate_all(b, captures)
                .map(|captures| hir::StageKind::Where { func: func.clone(), captures }),
            hir::StageKind::WhereStrContains { needle } => {
                captured.evaluate(b, needle).map(|needle| hir::StageKind::WhereStrContains { needle })
            }
            kind @ (hir::StageKind::WhereField { .. } | hir::StageKind::Project { .. }) => Some(kind.clone()),
        };
        let Some(kind) = kind else { return Operand::Const(Const::Unit) };
        inner.push(hir::Stage { kind, out_ty: stage.out_ty });
    }
    let Some(captures) = captured.evaluate_all(b, captures) else { return Operand::Const(Const::Unit) };
    b.record_plan(e, plan);

    let output = match plan.strategy {
        PlanStrategy::RangeReduce => ParMapOutput::Sum,
        _ if computed::rejects(stages) => ParMapOutput::Kept(*elem),
        _ => ParMapOutput::All(*elem),
    };
    let last = hir::Stage { kind: hir::StageKind::Map { func: func.clone(), captures }, out_ty: *elem };
    let kernel = kernel(b, e.span, source, &input, inner, last, output, &captured.types);
    let result = b.fresh_value(match output {
        ParMapOutput::Sum => i64_ty(),
        _ => e.ty,
    });
    b.push(Stmt::Let(result, Rvalue::ParMap {
        kernel,
        captures: captured.values,
        capture_tys: captured.types,
        count: input.count,
        output,
        work_weight: PAR_MAP_UNKNOWN_WORK,
    }));
    if let Some(owner) = &input.owner {
        drop_borrow_owners(b, owner);
    }
    match output {
        ParMapOutput::Sum => cast(b, Operand::Value(result), i64_ty(), *elem),
        _ => Operand::Value(result),
    }
}

fn lower_source(b: &mut Builder, source: &hir::Expr, captured: &mut Captured) -> Option<Source> {
    if let E::ArrayChunks { source: base, n, elem } = &source.kind {
        let base = lower_chunks_source(b, base, *elem);
        lowering_continues(b).then_some(())?;
        let view = captured.add(base.clone(), Ty::Slice(scalar_of(*elem)), source.span);
        let width = captured.evaluate(b, n)?;
        let count = match &width.kind {
            E::Int(width) => Operand::Const(Const::Int(*width, i64_ty())),
            _ => captured.values[captured.values.len() - 1].clone(),
        };
        let ChunksPlan::VirtualRangeViews(plan) = chunks_plan(ChunksConsumer::Parallel) else { return None };
        b.record_plan(source, plan);
        let len = length(b, &base);
        let count = lower_chunks_count(b, len, count);
        return Some(Source { view, width: Some(width), count, owner: Some(base) });
    }
    let needs_drop = pipeline_source_needs_drop(b, source, b.arenas.is_empty());
    let (value, ty) = match source.ty {
        Ty::Slice(_) | Ty::DynSliceArray(_) => (lower_borrowed_owned(b, source), source.ty),
        Ty::DynArray(element) => (lower_borrowed_owned(b, source), Ty::Slice(element)),
        Ty::DynStructArray(id, align_sema::Layout::Aos) => (lower_borrowed_owned(b, source), Ty::Slice(Scalar::Struct(id))),
        _ => {
            let (slot, path, count) = array_source_slot(b, source);
            lowering_continues(b).then_some(())?;
            let ty = Ty::Slice(scalar_of(element_ty(source.ty, source.ty)));
            let view = b.fresh_value(ty);
            b.push(Stmt::Let(view, fixed_slice_rvalue(slot, path, count)));
            (Operand::Value(view), ty)
        }
    };
    lowering_continues(b).then_some(())?;
    let view = if source.ty == ty { value.clone() } else { lower_view_retype(b, value.clone(), ty) };
    let count = length(b, &view);
    Some(Source { view: captured.add(view, ty, source.span), width: None, count, owner: needs_drop.then_some(value) })
}

/// Lower the kernel beside the function which `b` lowers. `last` is the stage of `par_map` itself.
#[allow(clippy::too_many_arguments)]
fn kernel(
    b: &mut Builder,
    span: Span,
    source: &hir::Expr,
    input: &Source,
    mut stages: Vec<hir::Stage>,
    last: hir::Stage,
    output: ParMapOutput,
    captured: &[Ty],
) -> ProgramCall {
    let out = match output {
        ParMapOutput::Sum => Ty::Raw,
        ParMapOutput::All(elem) | ParMapOutput::Kept(elem) => Ty::Box(scalar_of(elem)),
    };
    let mut params = vec![out, i64_ty(), i64_ty()];
    params.extend_from_slice(captured);
    let mut k = b.beside(&params, i64_ty());
    k.set_span(span);
    let elements = elements(&mut k, source, input);
    let result = match output {
        ParMapOutput::Sum => {
            let elem = last.out_ty;
            stages.push(last);
            let sum = E::ArraySum { source: Box::new(elements), stages, float_mode: hir::FloatMode::default() };
            let sum = lower_expr(&mut k, &hir::Expr { kind: sum, ty: elem, span });
            cast(&mut k, sum, elem, i64_ty())
        }
        ParMapOutput::All(elem) | ParMapOutput::Kept(elem) => {
            let hir::StageKind::Map { func, captures } = &last.kind else { unreachable!("`par_map` maps") };
            let out = load_slot(&mut k, OUT, out);
            let plan = CollectPlanInputs { terminal: &elements, terminal_captures: &[], chunks_consumer: ChunksConsumer::Pipeline };
            lower_array_collect(&mut k, &elements, &stages, elem, CollectKind::Map { func, captures, out: Some(out) }, plan).0
        }
    };
    let name = ProgramCall::from_validated(&format!("{}$$range{}", b.ctx.name, b.ctx.kernels.len()));
    k.emit_exit_cleanup();
    k.terminate_return(Some(result), None, i64_ty());
    let modes = vec![align_ast::ParamMode::ByValue; params.len()];
    let kernel = k.into_function(name.clone(), (0..params.len() as Slot).collect(), modes);
    b.ctx.kernels.push(kernel);
    name
}

/// The elements from `start` to `end`, as the source of the pipeline in the kernel.
fn elements(k: &mut Builder, source: &hir::Expr, input: &Source) -> hir::Expr {
    let part = input.view.ty;
    let elem = match part {
        Ty::DynSliceArray(element) => Ty::Slice(align_sema::prim_to_scalar(element)),
        _ => element_ty(part, part),
    };
    let base = lower_expr(k, &input.view);
    let (start, end) = (load_slot(k, START, i64_ty()), load_slot(k, END, i64_ty()));
    let (first, len) = match &input.width {
        None => {
            let len = sort_int(k, BinOp::Sub, end, start.clone());
            (start, len)
        }
        // The range is not empty, so its last chunk begins inside the view and no product is too large.
        Some(width) => {
            let width = lower_expr(k, width);
            let first = sort_int(k, BinOp::Mul, start, width.clone());
            let last = sort_int(k, BinOp::Sub, end, index_const(1));
            let last = sort_int(k, BinOp::Mul, last, width.clone());
            let all = length(k, &base);
            let left = sort_int(k, BinOp::Sub, all, last.clone());
            let short = k.fresh_value(Ty::Bool);
            k.push(Stmt::Let(short, Rvalue::Bin(BinOp::Lt, left.clone(), width.clone())));
            let tail = k.fresh_value(i64_ty());
            k.push(Stmt::Let(tail, Rvalue::Select { cond: Operand::Value(short), a: left, b: width }));
            let before = sort_int(k, BinOp::Sub, last, first.clone());
            (first, sort_int(k, BinOp::Add, before, Operand::Value(tail)))
        }
    };
    let view = k.fresh_value(part);
    k.push(Stmt::Let(view, Rvalue::SubSlice { base, start: first, len, elem }));
    let slot = k.new_slot(part);
    k.push(Stmt::Store(slot, Operand::Value(view)));
    let part = local(slot, part, source.span);
    match (&source.kind, &input.width) {
        (E::ArrayChunks { elem, .. }, Some(width)) => hir::Expr {
            kind: E::ArrayChunks { source: Box::new(part), n: Box::new(width.clone()), elem: *elem },
            ty: source.ty,
            span: source.span,
        },
        _ => part,
    }
}

fn local(slot: Slot, ty: Ty, span: Span) -> hir::Expr {
    hir::Expr { kind: E::Local(slot), ty, span }
}

fn length(b: &mut Builder, view: &Operand) -> Operand {
    let len = b.fresh_value(i64_ty());
    b.push(Stmt::Let(len, Rvalue::SliceLen(view.clone())));
    Operand::Value(len)
}

fn cast(b: &mut Builder, operand: Operand, from: Ty, to: Ty) -> Operand {
    if from == to {
        return operand;
    }
    let value = b.fresh_value(to);
    b.push(Stmt::Let(value, Rvalue::Cast { operand, from, to }));
    Operand::Value(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lowered(source: &str) -> Program {
        let mut diagnostics = align_diag::Diagnostics::new();
        let tokens = align_lexer::tokenize(0, source, &mut diagnostics);
        let file = align_parser::parse_file(tokens, &mut diagnostics);
        let program = align_sema::check_file(&file, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{source}");
        lower_program(&program)
    }

    fn requests(f: &Function) -> Vec<(&ProgramCall, &[Ty], ParMapOutput, u8)> {
        f.blocks.iter().flat_map(|block| &block.stmts).filter_map(|stmt| match stmt {
            Stmt::Let(_, Rvalue::ParMap { kernel, capture_tys, output, work_weight, .. }) => {
                Some((kernel, capture_tys.as_slice(), *output, *work_weight))
            }
            _ => None,
        }).collect()
    }

    #[test]
    fn a_kernel_is_a_function_beside_its_caller() {
        let i64s = Ty::Slice(Scalar::Int(IntTy { bits: 64, signed: true }));
        let numbers = Ty::Int(IntTy { bits: 64, signed: true });
        for (value, captured, output, weight) in [
            ("xs.par_map(fn x { x + 1 }).len()", &[i64s][..], ParMapOutput::All(numbers), 1),
            ("xs.par_map(fn x { x + k }).sum()", &[i64s, numbers], ParMapOutput::Sum, 1),
            ("xs.where(fn x { x > k }).par_map(fn x { x + j }).len()", &[i64s, numbers, numbers], ParMapOutput::Kept(numbers), 1),
            // The kernel repeats a literal, so LLVM knows the width of the chunks there too.
            ("xs.chunks(4).par_map(fn c { c.len() }).sum()", &[i64s], ParMapOutput::Sum, 1),
            ("xs.chunks(k).par_map(fn c { c.len() }).sum()", &[i64s, numbers], ParMapOutput::Sum, 1),
            // One flat sum, in which nobody is called for a chunk.
            ("xs.chunks(4).par_map(fn c { c.sum() }).sum()", &[i64s], ParMapOutput::Sum, PAR_MAP_UNKNOWN_WORK),
        ] {
            let program = lowered(&format!("fn f(xs: slice<i64>, k: i64, j: i64) -> i64 = {value}\nfn main() -> i32 = 0\n"));
            let caller = program.fns.iter().position(|f| f.name.as_str() == "f").unwrap();
            let [(name, types, made, work)] = requests(&program.fns[caller])[..] else { panic!("{value}") };
            assert_eq!((types, made, work), (captured, output, weight), "{value}");
            let kernel = &program.fns[caller + 1];
            assert_eq!((&kernel.name, name.as_str()), (name, "f$$range0"), "{value}");
            assert!(!kernel.exportable && !kernel.available_externally && kernel.ret == numbers, "{value}");
            assert_eq!(kernel.params.len(), 3 + captured.len(), "{value}");
        }
    }

    /// Each stage gets its own value, in the order of the source text, and the caller evaluates it once.
    #[test]
    fn the_caller_evaluates_each_capture_once() {
        let stages: String = (1..9).map(|n| format!(".map(fn x {{ x * v{n} }}).where(fn x {{ x > w{n} }})")).collect();
        let params: String = (1..9).map(|n| format!(", v{n}: i64, w{n}: i64")).collect();
        let program = lowered(&format!("fn f(xs: slice<i64>{params}) -> i64 = xs{stages}.par_map(fn x {{ x + v3 }}).sum()\nfn main() -> i32 = 0\n"));
        let stmts = || program.fns[0].blocks.iter().flat_map(|block| &block.stmts);
        let captures = stmts().find_map(|stmt| match stmt {
            Stmt::Let(_, Rvalue::ParMap { captures, .. }) => Some(captures),
            _ => None,
        });
        let slots: Vec<_> = captures.unwrap().iter().map(|capture| {
            let loaded = stmts().find_map(|stmt| match stmt {
                Stmt::Let(value, Rvalue::Load(slot)) if matches!(capture, Operand::Value(used) if used == value) => Some(*slot),
                _ => None,
            });
            loaded.expect("a parameter")
        }).collect();
        assert_eq!(slots, (0..17).chain([5]).collect::<Vec<Slot>>());
    }

    /// Two in one function, the second with an array of its own, and one in what the elements of that call.
    #[test]
    fn each_par_map_has_its_own_kernel() {
        let program = lowered(
            "fn some(n: i64) -> i64 = [n, 2].par_map(fn x { x * 3 }).sum()\n\
             fn two(xs: slice<i64>) -> i64 = xs.par_map(fn x { x + 1 }).sum() + xs.map(fn x { x * 2 }).to_array().par_map(some).sum()\n\
             fn main() -> i32 = 0\n",
        );
        let mut kernels: Vec<_> = program.fns.iter().flat_map(requests).map(|(name, ..)| name.as_str()).collect();
        kernels.sort_unstable();
        assert_eq!(kernels, ["some$$range0", "two$$range0", "two$$range1"]);
        for name in kernels {
            assert_eq!(program.fns.iter().filter(|f| f.name.as_str() == name).count(), 1, "{name}");
        }
        let two = program.fns.iter().find(|f| f.name.as_str() == "two").unwrap();
        let stmts: Vec<_> = two.blocks.iter().flat_map(|block| &block.stmts).collect();
        let last = stmts.iter().rposition(|stmt| matches!(stmt, Stmt::Let(_, Rvalue::ParMap { .. }))).unwrap();
        assert!(stmts[last..].iter().any(|stmt| matches!(stmt, Stmt::Drop(_))), "the array is freed when all threads are done");
        assert!(!stmts[..last].iter().any(|stmt| matches!(stmt, Stmt::Drop(_))));
    }
}
