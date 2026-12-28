//! First-class function values (slice ①): a top-level function used as a value is a function
//! pointer (`Ty::Fn`), and calling such a local is an indirect call. Non-capturing only — no
//! environment yet (lambda-as-value and captures are later slices).

mod common;
#[cfg(unix)]
#[path = "helpers/owned_fixture.rs"]
mod owned_fixture;
use common::*;

#[test]
fn named_fn_as_value_and_call() {
    if !backend_available() {
        return;
    }
    let src = "fn double(x: i32) -> i32 = x * 2\n\nfn main() -> Result<(), Error> {\n  f := double\n  print(f(5))\n  print(f(21))\n  return Ok(())\n}\n";
    let out = build_and_run("fv-basic", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "10\n42\n");
}

#[test]
fn reassign_fn_value_same_signature() {
    if !backend_available() {
        return;
    }
    // add and sub share a signature → the same Ty::Fn → a `mut` fn value can hold either.
    let src = "fn add(a: i64, b: i64) -> i64 = a + b\nfn sub(a: i64, b: i64) -> i64 = a - b\n\nfn main() -> Result<(), Error> {\n  mut op := add\n  print(op(10, 3))\n  op = sub\n  print(op(10, 3))\n  return Ok(())\n}\n";
    let out = build_and_run("fv-reassign", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "13\n7\n");
}

#[test]
fn dynamically_selected_unit_fn_value_uses_the_selected_target() {
    if !backend_available() {
        return;
    }
    // Keep both targets live through optimization: the selected function depends on runtime argv.
    // Unit-returning fn-value thunks use LLVM `void`, so the indirect call must use the same ABI.
    let src = "fn first() { print(1) }\nfn second() { print(2) }\n\nfn main(args: array<str>) -> Result<(), Error> {\n  mut f := first\n  if args.len() > 1 { f = second }\n  f()\n  return Ok(())\n}\n";
    let first = build_and_run_args("fv-unit-dynamic-first", src, &[]);
    assert_eq!(first.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&first.stdout), "1\n");

    let second = build_and_run_args("fv-unit-dynamic-second", src, &["choose-second"]);
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&second.stdout), "2\n");
}

#[test]
fn higher_order_named_fn() {
    if !backend_available() {
        return;
    }
    // A fn-typed parameter (`fn(i64) -> i64`) receiving a named function.
    let src = "fn apply(f: fn(i64) -> i64, x: i64) -> i64 = f(x)\nfn dbl(n: i64) -> i64 = n * 2\n\nfn main() -> Result<(), Error> {\n  print(apply(dbl, 21))\n  return Ok(())\n}\n";
    let out = build_and_run("fv-hof", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "42\n");
}

#[test]
fn higher_order_capturing_closure() {
    if !backend_available() {
        return;
    }
    // A capturing closure passed to a HOF — its env lives in the caller's frame, alive for the call.
    let src = "fn apply(f: fn(i64) -> i64, x: i64) -> i64 = f(x)\n\nfn main() -> Result<(), Error> {\n  k: i64 := 100\n  print(apply(fn n: i64 { n + k }, 5))\n  return Ok(())\n}\n";
    let out = build_and_run("fv-hof-cap", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "105\n");
}

#[test]
fn returning_fn_value_rejected() {
    // A returned function value would carry a frame-local env out of the frame — rejected for now.
    assert!(check_errs(
        "fv-ret",
        "fn pick() -> fn(i64) -> i64 = dbl\nfn dbl(n: i64) -> i64 = n * 2\nfn main() -> i32 { return 0 }\n"
    ));
}

#[test]
fn lambda_returning_fn_value_rejected() {
    // A stage/value lambda whose body yields a function value would let a frame-local closure
    // env escape via the lift — rejected in lift_lambda (mirrors the top-level return check).
    assert!(check_errs(
        "fv-lam-ret",
        "fn main() -> Result<(), Error> {\n  print([1,2,3].map(fn x: i64 { fn y: i64 { x + y } }).sum())\n  return Ok(())\n}\n"
    ));
}

#[test]
fn arg_type_mismatch_rejected() {
    // Calling a fn value with the wrong argument type is a type error.
    assert!(check_errs(
        "fv-argty",
        "fn takes_float(x: f64) -> f64 = x\n\nfn main() -> i32 {\n  f := takes_float\n  if f(1) > 0.0 { return 1 }\n  return 0\n}\n"
    ));
}

#[test]
fn lambda_as_value_and_call() {
    if !backend_available() {
        return;
    }
    // A lambda used as a value (typed params) is lifted to a function pointer (slice ②a).
    let src = "fn main() -> Result<(), Error> {\n  f := fn x: i32 { x * 2 }\n  print(f(5))\n  g := fn a: i64, b: i64 { a + b }\n  print(g(10, 32))\n  return Ok(())\n}\n";
    let out = build_and_run("fv-lambda", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "10\n42\n");
}

#[test]
fn untyped_lambda_param_rejected_as_value() {
    // A lambda value has no use site to infer from, so params need explicit types.
    assert!(check_errs(
        "fv-untyped",
        "fn main() -> Result<(), Error> {\n  f := fn x { x * 2 }\n  print(f(5))\n  return Ok(())\n}\n"
    ));
}

#[test]
fn capturing_closure_value_and_call() {
    if !backend_available() {
        return;
    }
    // A capturing lambda copies the captured value into a frame-local env (slice ②b-2).
    let src = "fn main() -> Result<(), Error> {\n  k: i32 := 100\n  f := fn x: i32 { x + k }\n  print(f(5))\n  print(f(20))\n  return Ok(())\n}\n";
    let out = build_and_run("fv-capture", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "105\n120\n");
}

#[test]
fn closure_multiple_captures() {
    if !backend_available() {
        return;
    }
    // Two captures (a, b) + two explicit params: (x+y)*a - b.
    let src = "fn main() -> Result<(), Error> {\n  a: i64 := 10\n  b: i64 := 3\n  g := fn x: i64, y: i64 { (x + y) * a - b }\n  print(g(1, 2))\n  return Ok(())\n}\n";
    let out = build_and_run("fv-multicap", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "27\n");
}

#[test]
fn non_scalar_signature_rejected_as_value() {
    // Borrowed slices are now valid parameters for package callbacks, but returning one through a
    // function value remains deferred until function values carry a return-region contract.
    assert!(check_errs(
        "fv-nonscalar",
        "fn view(xs: slice<i64>) -> slice<i64> = xs\n\nfn main() -> i32 {\n  f := view\n  return 0\n}\n"
    ));
}

// ── F1①: function-value struct fields (the pkg.web `Route.handler` gate) ──────────────────────

#[test]
fn fn_value_struct_field_stored_and_called() {
    if !backend_available() {
        return;
    }
    // A `Ty::Fn` field on a struct: build the struct with a named function, read the field back,
    // and indirect-call it (`r.handler(arg)`). This is the shape `pkg.web`'s `Route` needs.
    let src = "fn h(x: i64) -> i64 = x + 100\n\nRoute { pattern: str, handler: fn(i64) -> i64 }\n\nfn main() -> Result<(), Error> {\n  r := Route { pattern: \"/a\", handler: h }\n  print(r.handler(5))\n  return Ok(())\n}\n";
    let out = build_and_run("fv-field", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "105\n");
}

#[test]
fn fn_value_struct_field_array_dispatch() {
    if !backend_available() {
        return;
    }
    // An `array<Route>` dispatched by index — the router acceptance shape: each element carries a
    // distinct handler, called through the field after an indexed read.
    let src = concat!(
        "fn list_models(n: i64) -> i64 = n + 100\n",
        "fn get_model(n: i64) -> i64 = n + 200\n\n",
        "Route { pattern: str, handler: fn(i64) -> i64 }\n\n",
        "fn main() -> Result<(), Error> {\n",
        "  routes := [\n",
        "    Route { pattern: \"/models\", handler: list_models },\n",
        "    Route { pattern: \"/models/:id\", handler: get_model },\n",
        "  ]\n",
        "  mut i := 0\n",
        "  loop {\n",
        "    if i >= routes.len() { break }\n",
        "    r := routes[i]\n",
        "    print(r.handler(i))\n",
        "    i = i + 1\n",
        "  }\n",
        "  return Ok(())\n",
        "}\n",
    );
    let out = build_and_run("fv-field-array", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "100\n201\n");
}

#[test]
fn fn_value_struct_field_wrong_arity_rejected() {
    // Calling a fn-typed field with the wrong argument count is a clean type error, not a panic.
    assert!(check_errs(
        "fv-field-arity",
        "fn h(x: i64) -> i64 = x\nR { f: fn(i64) -> i64 }\nfn main() -> Result<(), Error> {\n  r := R { f: h }\n  print(r.f(1, 2))\n  return Ok(())\n}\n"
    ));
}

#[test]
fn non_fn_struct_field_called_rejected() {
    // A non-function field called as `r.field(args)` still reports "unknown method", unchanged.
    assert!(check_errs(
        "fv-field-nonfn",
        "R { x: i64 }\nfn main() -> Result<(), Error> {\n  r := R { x: 1 }\n  print(r.x(1))\n  return Ok(())\n}\n"
    ));
}

#[test]
fn capturing_closure_in_a_struct_field_cannot_escape_the_frame() {
    // SOUNDNESS: a fn-value field holding a *capturing* closure may not escape — its `env_ptr` is on
    // this frame, so returning the struct would use-after-free the freed env. `region_of(Closure)`
    // classifies a capturing closure as `Frame` (even capturing only `Static` values), so the escape
    // check rejects returning `R { f: fn x { x + base } }`. Before the fix this compiled and returned
    // garbage (the same root cause as the enum fn-payload escape). A non-capturing named fn stays legal.
    assert!(
        check_errs(
            "fv-field-capescape",
            "R { f: fn(i64) -> i64 }\nfn make(base: i64) -> R = R { f: fn x: i64 { x + base } }\nfn main() -> i32 = 0\n"
        ),
        "returning a struct whose fn field is a frame-capturing closure must be rejected (UAF)"
    );
}

#[test]
fn capturing_closure_call_after_owner_invalidation_rejected() {
    // SOUNDNESS: binding a closure records its capture roots, so reassigning the owner of a
    // captured view must invalidate the fn value itself; the later indirect call is then a read
    // of an invalidated borrow rather than a silent stale-view use.
    let diagnostics = check_diagnostics(
        "fv-capture-stale-owner",
        "fn main() -> i32 {\n  mut owned := \"captured\".clone()\n  view: str := owned\n  f := fn unused: i64 { view }\n  owned = \"replacement\".clone()\n  result := f(0)\n  return result.len() as i32\n}\n",
    );
    assert!(
        diagnostics.contains("use of invalidated borrow 'f'"),
        "calling a capturing closure after its captured owner was reassigned must reject:\n{diagnostics}",
    );
}

#[test]
fn fn_field_beside_owned_field_drops_cleanly() {
    if !backend_available() {
        return;
    }
    // A **Move** struct (it owns a `string`) that also carries a fn-value field and a scalar: the fn
    // field is Copy and owns nothing, so `drop_struct_fields` must free only the `string` and skip
    // the fn field. Call the fn field, read the scalar, then let the struct drop at scope exit — a
    // clean exit (0) proves the drop freed exactly once (no double-free / leak on the fn field).
    let src = concat!(
        "fn a(n: i64) -> i64 = n + 1\n",
        "Holder { name: string, handler: fn(i64) -> i64, age: i64 }\n",
        "fn main() -> Result<(), Error> {\n",
        "  h := Holder { name: \"hi\".clone(), handler: a, age: 7 }\n",
        "  print(h.handler(41))\n",
        "  print(h.age)\n",
        "  return Ok(())\n",
        "}\n",
    );
    let out = build_and_run("fv-field-owned-drop", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "42\n7\n");
}

#[test]
fn owned_local_moved_through_an_indirect_call_no_double_free() {
    if !backend_available() {
        return;
    }
    // A by-value owned argument is MOVED into the callee through an INDIRECT call too, so the
    // caller's source local must be nulled — otherwise the caller's exit Drop and the callee's both
    // free the same buffer. An inline temporary was always safe (no source local to null); a BOUND
    // local was double-freed. Here the callee additionally moves the handle out of its parameter,
    // the pkg.web responder shape. A clean exit proves each buffer is freed exactly once.
    let src = concat!(
        "H { buf: buffer, tag: i64 }\n",
        "R { handler: fn(H) -> i64 }\n",
        "fn take(h: H) -> i64 {\n",
        "  b := h.buf\n",
        "  return h.tag\n",
        "}\n",
        "fn main() -> Result<(), Error> {\n",
        "  rs := [R { handler: take }]\n",
        "  r := rs[0]\n",
        "  c := H { buf: buffer(32), tag: 7 }\n",
        "  print(r.handler(c))\n",
        "  return Ok(())\n",
        "}\n",
    );
    let out = build_and_run("fv-indirect-move", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "7\n");
}

#[test]
fn fn_value_with_a_result_return() {
    if !backend_available() {
        return;
    }
    // A function value may return `Result<T, E>` — the shape every fallible callback has. Both a
    // fn-value LOCAL (unwrapped with `?`) and a fn-value struct FIELD (matched) carry it, which is
    // what makes `pkg.web`'s designed `Route.handler: fn(Ctx) -> Result<(), Error>` expressible.
    let src = concat!(
        "fn ok_fn(x: i64) -> Result<(), Error> = Ok(())\n",
        "fn fail_fn(x: i64) -> Result<(), Error> = Err(Error.Invalid)\n",
        "R { h: fn(i64) -> Result<(), Error> }\n",
        "fn main() -> Result<(), Error> {\n",
        "  f := ok_fn\n",
        "  f(1)?\n",
        "  print(1)\n",
        "  r := R { h: fail_fn }\n",
        "  match r.h(2) {\n",
        "    Ok(_) => print(99),\n",
        "    Err(_) => print(2),\n",
        "  }\n",
        "  return Ok(())\n",
        "}\n",
    );
    let out = build_and_run("fv-result-ret", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1\n2\n");
}

#[test]
fn fn_value_with_a_slice_return_still_rejected() {
    // The widening is exactly "scalars + Result", not "any type": a view return through a fn value
    // has no tested ABI or region story, so it stays rejected.
    assert!(check_errs(
        "fv-slice-ret",
        "fn view(xs: slice<i64>) -> slice<i64> = xs\nfn main() -> i32 {\n  f := view\n  return 0\n}\n"
    ));
}

/// A closure capturing `slice<fn(..)>` — the shape `pkg.web.group_with` is built from. Its element
/// has no primitive scalar mapping, so the MIR body validator's own Copy model rejected the capture
/// while sema accepted it, silently dropping every function in the unit.
#[test]
fn a_captured_function_value_slice_lowers() {
    if !backend_available() {
        return;
    }
    // A closure capturing `slice<fn(..)>` — the shape `pkg.web.group_with` is built from.
    // Its element has no primitive scalar mapping, so the MIR body validator used to reject
    // the capture while sema accepted it, silently dropping every function in the unit.
    let src = "\
fn apply_all(fs: slice<fn(i64) -> i64>, xs: slice<i64>) -> array<i64> =
  xs.map(fn x { x + fs.len() }).to_array()
fn double(v: i64) -> i64 = v * 2
fn main() -> Result<(), Error> {
  fs := [double]
  xs := [1, 2, 3]
  print(apply_all(fs[..], xs[..]).sum())
  return Ok(())
}
";
    let out = build_and_run("owd-fn-slice-capture", src);
    assert_eq!(out.status.code(), Some(0));
    // (1+1) + (2+1) + (3+1) = 9
    assert_eq!(String::from_utf8_lossy(&out.stdout), "9\n");
}

// The callback identity must reach the loop before the two paths join.
const LOOP_CHOICE: &str = r#"
fn square(x: i64) -> i64 = x * x
fn inc(x: i64) -> i64 = x + 1
fn apply(xs: slice<i64>, f: fn(i64) -> i64) -> i64 {
  mut n := 0
  mut i := 0
  loop {
    if i >= xs.len() { break }
    n = n + f(xs[i])
    i = i + 1
  }
  return n
}
pub fn choose(xs: slice<i64>, mode: i64) -> i64 {
  f: fn(i64) -> i64 := if mode == 0 { square } else { inc }
  return apply(xs, f)
}
"#;

fn choice_with(from: &str, to: &str) -> String {
    assert_eq!(LOOP_CHOICE.matches(from).count(), 1, "{from}");
    let source = LOOP_CHOICE.replacen(from, to, 1);
    assert_ne!(source, LOOP_CHOICE);
    source
}

fn observed_choice() -> String {
    choice_with("if mode == 0", "if select_mode(mode)")
        + "\nfn select_mode(m: i64) -> bool { print(m); return m == 0 }\n"
}

#[test]
fn loop_choice_shapes() {
    let cases = [
        (LOOP_CHOICE.to_owned(), 2),
        (choice_with("return apply", "apply"), 2),
        (choice_with("  f: fn", "  mut f: fn"), 1),
        (choice_with("{ square }", "{ fn x: i64 { x + mode } }"), 1),
        (choice_with("{ square }", "{ print(mode); square }"), 1),
        (choice_with("{ square }", "{ inc }"), 1),
        (choice_with("x * x", "x / x"), 1),
        (choice_with("x * x", "x+x+x+x+x+x+x+x+x"), 1),
        (choice_with("f(xs[i])", "f(f(xs[i]))"), 1),
        (choice_with("n = n + f", "loop { break }; n = n + f"), 1),
        (
            choice_with("return apply(xs, f)", "g := f; return apply(xs, g)"),
            1,
        ),
        (observed_choice(), 2),
        (
            choice_with("n + f", &format!("n{} + f", " + i".repeat(24))),
            1,
        ),
        (
            choice_with("return apply(xs, f)", "return apply(xs, f) + apply(xs, f)"),
            2,
        ),
    ];
    for (source, expected) in cases {
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, "loop-choice", &source);
        assert!(
            !checked.diags.has_errors(),
            "{source}\n{}",
            align_driver::format_diagnostics(&sm, &checked.diags)
        );
        for mir in [
            lower_to_mir(&checked.hir),
            lower_to_mir_per_unit(&checked.hir),
        ] {
            let caller = mir
                .fns
                .iter()
                .find(|f| f.name.as_str() == "choose")
                .expect("caller");
            let body = align_mir::print::function_to_string(caller);
            assert_eq!(
                body.matches("call program apply(").count(),
                expected,
                "{source}\n{body}"
            );
        }
    }
}

#[test]
fn loop_choice_requires_bodies() {
    #[cfg(unix)]
    owned_fixture::run("loop_choice_requires_bodies", |_| {
        loop_choice_requires_bodies_in()
    });
    #[cfg(not(unix))]
    loop_choice_requires_bodies_in();
}

fn loop_choice_requires_bodies_in() {
    let src = choice_with("return apply(", "return iterate.apply(");
    let (targets, rest) = src.split_once("fn apply").expect("helper");
    let (helper, selector) = rest.split_once("pub fn choose").expect("caller");
    let dep = format!("module iterate\npub fn apply{helper}");
    let caller = format!("module main\nimport iterate\n{targets}pub fn choose{selector}");
    let project = build_per_unit_multi(
        "loop-choice-import",
        &[("iterate.align", &dep), ("main.align", &caller)],
        "main.align",
    );
    let body = align_mir::print::program_to_string(&project.unit("main").mir);
    assert_eq!(
        body.matches("call program iterate$apply(").count(),
        1,
        "{body}"
    );
}

#[test]
fn loop_choice_optimized() {
    if !backend_available() {
        return;
    }
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "loop-choice-opt", LOOP_CHOICE);
    for mir in [
        lower_to_mir(&checked.hir),
        lower_to_mir_per_unit(&checked.hir),
    ] {
        let ir = emit_llvm_ir(
            &mir,
            BuildTarget::Baseline,
            Profile::Release,
            true,
            &["choose".into()],
            false,
        )
        .expect("optimized choice");
        assert!(ir.contains("mul ") && ir.contains("add "), "{ir}");
        assert!(
            !ir.contains("call i64 %") && !ir.contains("align_gen$fnval"),
            "{ir}"
        );
    }
}

#[test]
fn loop_choice_execution() {
    #[cfg(unix)]
    owned_fixture::run("loop_choice_execution", |_| loop_choice_execution_in());
    #[cfg(not(unix))]
    loop_choice_execution_in();
}

fn loop_choice_execution_in() {
    if !backend_available() {
        return;
    }
    let mut src = observed_choice();
    src.push_str(
        r#"
fn main() -> i32 {
  data := [3, -4, 5]
  print(choose(data[..], 0))
  print(choose(data[..], 1))
  print(choose(data[0..0], 2))
  return 0
}
"#,
    );
    let out = build_and_run("loop-choice-run", &src);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "0\n50\n1\n7\n2\n0\n");
}
