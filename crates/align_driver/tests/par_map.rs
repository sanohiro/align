//! `par_map(f)` — apply a Pure function to each element, materializing an owned `array<R>`
//! (`draft.md` §11). The Pure requirement is enforced by effect/purity inference. Everything in front
//! of the terminal and the terminal itself is one function beside its caller, the kernel, which does a
//! part of the elements. The runtime calls it for one part after the other, on several threads if that
//! pays, and keeps the order. What a kernel cannot read in parts, such as `soa`, runs on one thread.
//! Move captures are rejected by ownership checks.

mod common;
#[cfg(unix)]
#[path = "helpers/owned_fixture.rs"]
mod owned_fixture;
use common::*;

fn lowercase_hex(value: &str) -> String {
    value
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn align_symbol(value: &str) -> String {
    format!("align_fn${}${}", value.len(), lowercase_hex(value))
}

/// The body of the kernel `name`, which is the loop over a part of the elements. When optimized it is
/// in the only function which calls it, the one which loads the captures.
fn parallel_kernel<'a>(ir: &'a str, name: &str) -> &'a str {
    let names = [format!("@\"{}\"(", align_symbol(name)), format!("@\"align_gen$clos${}$0\"(", lowercase_hex(name))];
    names.iter()
        .find_map(|name| ir.split("\ndefine ").find(|part| part.lines().next().is_some_and(|line| line.contains(name))))
        .and_then(|part| part.split_once("\n}\n"))
        .unwrap_or_else(|| panic!("no kernel {name}:\n{ir}"))
        .0
}

/// What each `par_map` of a printed program makes of its elements: `sum`, `all` or `kept`.
fn outputs(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|line| line.split_once(" = par_map ")?.1.split_once(") -> ")?.1.split([' ', ',']).next())
        .collect()
}

/// The callables which the kernel `name` has for an element, in order.
fn stages<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    text.split_once(&format!("\nfn {name}("))
        .and_then(|(_, rest)| rest.split_once("\n}\n"))
        .unwrap_or_else(|| panic!("no kernel {name}:\n{text}"))
        .0
        .lines()
        .filter_map(|line| line.split_once(" = call program ")?.1.split('(').next())
        .collect()
}

#[test]
fn par_map_pure_function() {
    if !backend_available() {
        return;
    }
    // par_map a pure function over an array, then sum: 2 + 4 + 6 = 12.
    let src = "fn dbl(x: i64) -> i64 = x * 2\nfn main() -> Result<(), Error> {\n  doubled := [1, 2, 3].par_map(dbl)\n  print(doubled.sum())\n  return Ok(())\n}\n";
    let out = build_and_run("pm-pure", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "12\n");
}

#[test]
fn par_map_bool_workers_convert_bytes_at_the_element_boundary() {
    let src = r#"
import core.json
fn flip(x: bool) -> bool = !x
fn keep(x: bool) -> bool = x
fn main() -> Result<(), Error> {
  mapped := [true, false, false].par_map(flip)
  selected := mapped.where(keep).par_map(flip)
  print(json.encode(mapped)?)
  print(json.encode(selected)?)
  return Ok(())
}
"#;
    let ir = emit_llvm(src);
    for (name, filters) in [("main$$range0", false), ("main$$range1", true)] {
        let kernel = parallel_kernel(&ir, name);
        let result = |part: &str| {
            kernel.lines()
                .find_map(|line| line.trim().split_once(part).map(|(name, _)| name))
                .unwrap_or_else(|| panic!("missing {part} in:\n{kernel}"))
        };
        let flag = result(&format!(" = trunc i8 {} to i1", result(" = load i8, ptr %slcidx, align 1")));
        let call = |name: &str| result(&format!(" = call zeroext i1 @\"{}\"(i1 zeroext {flag})", align_symbol(name)));
        let output = result(&format!(" = zext i1 {} to i8", call("flip")));
        assert!(kernel.contains(&format!("store i8 {output}, ptr %ptrstore, align 1")), "{kernel}");
        // A rejected element is written too, and the next one takes its place.
        assert_eq!(kernel.contains("= select i1 "), filters, "{kernel}");
        assert!(!filters || kernel.contains(&format!("= select i1 {}, i64 ", call("keep"))), "{kernel}");
    }
    #[cfg(unix)]
    if backend_available() {
        owned_fixture::run("par_map_bool_workers_convert_bytes_at_the_element_boundary", |_| {
            let out = build_and_run("pm-bool", src);
            assert!(out.status.success());
            assert_eq!(out.stdout, b"[false,true,true]\n[false,false]\n");
        });
    }
}

#[test]
fn par_map_capturing_lambda_uses_parallel_range_kernel() {
    if !backend_available() {
        return;
    }
    let src = "fn main() -> Result<(), Error> {\n  k := 10\n  ys := [1, 2, 3].par_map(fn x { x + k })\n  print(ys.sum())\n  return Ok(())\n}\n";
    let out = build_and_run("pm-capture", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "36\n");

    let ir = emit_llvm(src);
    let kernel = parallel_kernel(&ir, "main$$range0");
    assert!(kernel.contains("(ptr noalias writeonly captures(none) %0, i64 %1, i64 %2, ptr %3,"), "{kernel}");
    assert!(
        kernel.contains(&format!("call i64 @\"{}\"(i64 %slcload, i64 %load", align_symbol("main$lambda0"))),
        "the direct body call must receive the capture value:\n{kernel}"
    );

    // More elements than one call of the kernel takes: the context must remain valid for the others,
    // also if other threads run them.
    let large_src = "fn main() -> Result<(), Error> {\n  mut b: array_builder<i64> := array_builder()\n  mut i := 0\n  loop {\n    b.push(i)\n    i = i + 1\n    if i >= 65537 { break }\n  }\n  xs := b.build()\n  k := 10\n  ys := xs.par_map(fn x { x + k })\n  print(ys[0])\n  print(ys[65536])\n  return Ok(())\n}\n";
    let large = build_and_run("pm-capture-large", large_src);
    assert_eq!(large.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&large.stdout), "10\n65546\n");
}

#[test]
fn par_map_copy_array_capture_uses_the_context_abi() {
    if !backend_available() {
        return;
    }
    // Fixed arrays are Copy captures even though they are not range-element layouts. The capture
    // context must preserve the whole by-value array rather than applying the narrower element gate.
    let src = "fn main() -> Result<(), Error> {\n  offsets := [4, 5]\n  ys := [1, 2, 3].par_map(fn x { x + offsets[0] })\n  print(ys.sum())\n  return Ok(())\n}\n";
    let out = build_and_run("pm-copy-array-capture", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "18\n");
    let ir = emit_llvm(src);
    assert!(parallel_kernel(&ir, "main$$range0").lines().next().is_some_and(|line| line.contains("[2 x i64]")), "{ir}");
}

#[test]
fn par_map_borrowed_call_source_is_not_freed() {
    if !backend_available() {
        return;
    }
    // A function call returning `slice<T>` lends the caller's storage. The parallel path must not
    // classify every call expression as an owned temporary and free the stack-array pointer.
    let src = "fn whole(xs: slice<i64>) -> slice<i64> = xs\nfn twice(x: i64) -> i64 = x * 2\nfn main() -> Result<(), Error> {\n  a := [1, 2, 3]\n  out := whole(a).par_map(twice)\n  print(out.sum())\n  return Ok(())\n}\n";
    let out = build_and_run("pm-borrowed-call", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "12\n");

    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "m", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert!(!text.contains("drop_value"), "the borrowed par_map source must not be freed:\n{text}");
}

#[test]
fn par_map_inside_arena_frees_runtime_output() {
    if !backend_available() {
        return;
    }
    let src = "fn dbl(x: i64) -> i64 = x * 2\nfn main() -> Result<(), Error> {\n  arena {\n    ys := [1, 2, 3].par_map(dbl)\n    print(ys.sum())\n  }\n  return Ok(())\n}\n";
    let out = build_and_run("pm-arena-output", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "12\n");

    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "pm-arena-output", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert!(text.lines().any(|line| line.trim_start().starts_with("drop ")), "the malloc-backed par_map output must be dropped inside the arena:\n{text}");

    let ir = emit_llvm(src);
    assert!(ir.lines().any(|line| line.contains("call void @align_rt_free(")), "the par_map output must be freed through the runtime:\n{ir}");
}

#[test]
fn par_map_after_where() {
    if !backend_available() {
        return;
    }
    // Stable compaction preserves source order: keep >2, then *10 → [30, 40, 50].
    let src = "fn big(x: i64) -> bool = x > 2\nfn dec(x: i64) -> i64 = x * 10\nfn main() -> Result<(), Error> {\n  out := [1, 2, 3, 4, 5].where(big).par_map(dec)\n  print(out.sum())\n  return Ok(())\n}\n";
    let out = build_and_run("pm-where", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "120\n");

    let src = "fn big(x: i64) -> bool = x > 2\nfn dec(x: i64) -> i64 = x * 10\nfn main() -> Result<(), Error> {\n  out := [1, 2, 3, 4, 5].where(big).par_map(dec)\n  print(out.len())\n  print(out[0])\n  print(out[2])\n  return Ok(())\n}\n";
    let out = build_and_run("pm-where-order", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "3\n30\n50\n");
}

#[test]
fn par_map_over_struct_field() {
    if !backend_available() {
        return;
    }
    // par_map a struct-consuming pure function (multi-field) → array<i32>; sum = (10+5)+(20+7)=42.
    let src = "Emp { base: i32, bonus: i32 }\nfn net(e: Emp) -> i32 = e.base + e.bonus\nfn main() -> Result<(), Error> {\n  ns := [Emp{base: 10, bonus: 5}, Emp{base: 20, bonus: 7}].par_map(net)\n  print(ns.sum())\n  return Ok(())\n}\n";
    let out = build_and_run("pm-struct", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "42\n");

    let ir = emit_llvm(src);
    let kernel = parallel_kernel(&ir, "main$$range0");
    assert!(
        kernel.lines().any(|line| line.contains("call ") && line.contains(&format!("@\"{}\"(%Emp %", align_symbol("net")))),
        "the kernel must call the struct-consuming body directly:\n{kernel}"
    );
}

#[test]
fn par_map_over_dynamic_struct_array_uses_aos_stride_kernel() {
    if !backend_available() {
        return;
    }
    let src = "Emp { base: i32, bonus: i32 }\nfn net(e: Emp) -> i32 = e.base + e.bonus\nfn main() -> Result<(), Error> {\n  xs: array<Emp> := [Emp{base: 10, bonus: 5}, Emp{base: 20, bonus: 7}].to_array()\n  ys := xs.par_map(net)\n  print(ys.len())\n  print(ys[0])\n  print(ys[1])\n  return Ok(())\n}\n";
    let out = build_and_run("pm-dynamic-struct", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "2\n15\n27\n");

    let ir = emit_llvm(src);
    let kernel = parallel_kernel(&ir, "main$$range0");
    assert!(kernel.contains("getelementptr inbounds %Emp, ptr"), "{kernel}");
}

#[test]
fn par_map_over_padded_aos_uses_abi_stride() {
    if !backend_available() {
        return;
    }
    let src = "Row { active: bool, amount: i64 }\nfn amount(row: Row) -> i64 = row.amount\nfn main() -> Result<(), Error> {\n  rows: array<Row> := [Row{active: true, amount: 3}, Row{active: false, amount: 7}].to_array()\n  out := rows.par_map(amount)\n  print(out[0])\n  print(out[1])\n  return Ok(())\n}\n";
    let out = build_and_run("pm-padded-aos", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "3\n7\n");

    let ir = emit_llvm(src);
    let kernel = parallel_kernel(&ir, "main$$range0");
    assert!(kernel.contains("getelementptr inbounds %Row, ptr"), "the padded AoS input must use its ABI stride:\n{kernel}");
    assert!(
        ir.contains("call ptr @align_rt_alloc(i64 32)"),
        "the padded AoS source buffer must multiply its count by the 16-byte ABI row size:\n{ir}"
    );
}

#[test]
fn par_map_round_trips_json_aos_with_abi_stride() {
    if !backend_available() {
        return;
    }
    // JSON AoS decode/encode and the range kernel must agree on the ABI allocation size. The
    // natural field order gives this row a tail-padded 16-byte stride (bool + i64), while the
    // logical descriptor still reports fields in source order.
    let src = "import core.json\nRow { active: bool, amount: i64 }\nBatch { rows: array<Row> }\nfn amount(row: Row) -> i64 = row.amount\nfn main() -> Result<(), Error> {\n  rows: array<Row> := json.decode(\"[{\\\"active\\\":true,\\\"amount\\\":3},{\\\"active\\\":false,\\\"amount\\\":7}]\")?\n  batch: Batch := json.decode(\"{\\\"rows\\\":[{\\\"active\\\":true,\\\"amount\\\":3},{\\\"active\\\":false,\\\"amount\\\":7}]}\")?\n  out := rows.par_map(amount)\n  print(out[0])\n  print(out[1])\n  print(json.encode(batch)?)\n  return Ok(())\n}\n";
    let out = build_and_run("pm-json-aos", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "3\n7\n{\"rows\":[{\"active\":true,\"amount\":3},{\"active\":false,\"amount\":7}]}\n");
}

#[test]
fn par_map_rejects_move_aos_elements_before_codegen() {
    let src = "User { name: string, age: i32 }\nfn age(u: User) -> i32 = u.age\nfn main() -> i32 {\n  users := [User{name: \"a\".clone(), age: 7}]\n  out := users.par_map(age)\n  return out[0]\n}\n";
    assert!(check_errs("pm-move-struct", src), "par_map must reject a Move struct element by value");
    assert!(
        check_diagnostics("pm-move-struct", src).contains("cannot pass a Move element"),
        "the ownership diagnostic should explain why the AoS range ABI is unavailable"
    );
}

#[test]
fn par_map_rejects_owned_fixed_array_capture() {
    // Owned fixed strings are admitted by Plan164; parallel capture still cannot move them.
    let src = "fn main() -> Result<(), Error> {\n  names := [\"a\".clone(), \"b\".clone()]\n  ys := [1, 2].par_map(fn x { x + names.len() })\n  print(ys.sum())\n  return Ok(())\n}\n";
    assert!(check_errs("pm-array-string-capture", src), "par_map must reject an owned fixed array capture");
    let diagnostics = check_diagnostics("pm-array-string-capture", src);
    assert!(
        diagnostics.contains("cannot capture the owned value 'names'"),
        "the diagnostic should identify the owned fixed-array capture:\n{diagnostics}"
    );
}

#[test]
fn par_map_rejects_an_owned_local_capture() {
    // The same capture restriction applies to an individual owned string.
    let src = "fn main() -> Result<(), Error> {\n  name := \"a\".clone()\n  ys := [1, 2].par_map(fn x { x + name.len() })\n  print(ys.sum())\n  return Ok(())\n}\n";
    let diagnostics = check_diagnostics("pm-string-capture", src);
    assert!(
        diagnostics.contains("cannot capture the owned value 'name'"),
        "the ownership diagnostic should identify the owned local capture:\n{diagnostics}"
    );
}

#[test]
fn par_map_rejects_region_bearing_result() {
    let src = "fn identity(x: str) -> str = x\nfn main() -> i32 {\n  xs := [\"a\"].par_map(identity)\n  return xs.len() as i32\n}\n";
    assert!(check_errs("pm-region-result", src), "par_map must reject a borrowed str result");
    assert!(
        check_diagnostics("pm-region-result", src).contains("'par_map' result must be a primitive scalar"),
        "the diagnostic should explain the non-owning primitive result contract"
    );
}

#[test]
fn par_map_after_struct_map_keeps_struct_abi_in_the_range_kernel() {
    if !backend_available() {
        return;
    }
    let src = "Emp { base: i32, bonus: i32 }\nfn net(e: Emp) -> i32 = e.base + e.bonus\nfn twice(x: i32) -> i32 = x * 2\nfn main() -> Result<(), Error> {\n  out := [Emp{base: 10, bonus: 5}, Emp{base: 20, bonus: 7}].map(net).par_map(twice)\n  print(out.sum())\n  return Ok(())\n}\n";
    let out = build_and_run("pm-struct-map", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "84\n");

    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "pm-struct-map", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!(stages(&text, "main$$range0"), ["net", "twice"], "a struct map stage should stay in the kernel:\n{text}");

    let ir = emit_llvm(src);
    assert!(
        parallel_kernel(&ir, "main$$range0").contains(&format!("@\"{}\"(%Emp %", align_symbol("net"))),
        "the range kernel must call the aggregate map body directly:\n{ir}"
    );
}

#[test]
fn par_map_after_struct_projection_uses_range_kernel() {
    if !backend_available() {
        return;
    }
    let src = "Emp { active: bool, base: i32 }\nfn twice(x: i32) -> i32 = x * 2\nfn main() -> Result<(), Error> {\n  out := [Emp{active: true, base: 10}, Emp{active: false, base: 50}, Emp{active: true, base: 11}].base.par_map(twice)\n  print(out.len())\n  print(out[0])\n  print(out[2])\n  return Ok(())\n}\n";
    let out = build_and_run("pm-struct-project", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "3\n20\n22\n");

    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "pm-struct-project", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!((outputs(&text), stages(&text, "main$$range0")), (vec!["all"], vec!["twice"]), "{text}");

    let ir = emit_llvm(src);
    let kernel = parallel_kernel(&ir, "main$$range0");
    assert!(!kernel.contains("load %Emp"), "only the projected field must be read:\n{kernel}");
    assert!(kernel.contains(&format!("call i32 @\"{}\"(i32 ", align_symbol("twice"))) || kernel.contains(&format!("@\"{}\"(i32 signext %", align_symbol("twice"))),
        "the projected kernel must call the terminal body directly:\n{kernel}");
}

#[test]
fn par_map_after_struct_field_filter_uses_stable_compaction() {
    if !backend_available() {
        return;
    }
    let src = "Emp { active: bool, base: i32 }\nfn twice(x: i32) -> i32 = x * 2\nfn main() -> Result<(), Error> {\n  out := [Emp{active: true, base: 10}, Emp{active: false, base: 50}, Emp{active: true, base: 11}].where(.active).base.par_map(twice)\n  print(out.len())\n  print(out[0])\n  print(out[1])\n  return Ok(())\n}\n";
    let out = build_and_run("pm-struct-filter-project", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "2\n20\n22\n");

    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "pm-struct-filter-project", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!((outputs(&text), stages(&text, "main$$range0")), (vec!["kept"], vec!["twice"]), "{text}");

    let ir = emit_llvm(src);
    assert!(ir.contains("call { ptr, i64 } @align_rt_par_map_filter("), "{ir}");
}

#[test]
fn par_map_chained_into_reduction_fuses_intermediate() {
    if !backend_available() {
        return;
    }
    // A directly consumed integer `par_map(f).sum()` uses one partial per range instead of a full
    // transformed array followed by a serial reread. 2 + 4 + 6 = 12.
    let src = "fn dbl(x: i64) -> i64 = x * 2\nfn main() -> Result<(), Error> {\n  print([1, 2, 3].par_map(dbl).sum())\n  return Ok(())\n}\n";
    let out = build_and_run("pm-chain", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "12\n");
    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "m", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!(outputs(&text), ["sum"], "the fused chain must not materialize the map result:\n{text}");
}

#[test]
fn staged_integer_sum_kernels() {
    let src = r#"fn square(x:i64) -> i64 = x*x
fn inc(x:i64) -> i64 = x+1
fn even(x:i64) -> bool = x%2 == 0
pub fn mapped(xs:slice<i64>) -> i64 = xs.map(inc).par_map(square).sum()
pub fn filtered(xs:slice<i64>) -> i64 = xs.where(even).par_map(square).sum()
fn main() -> i32 = 0
"#;
    let mir = lower_to_mir(&check(&mut SourceMap::new(), "pm-staged-sum", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!(outputs(&text), ["sum", "sum"], "{text}");
    assert_eq!(text.matches(") -> sum, work=1").count(), 2, "{text}");
    assert_eq!(stages(&text, "mapped$$range0"), ["inc", "square"], "{text}");
    assert_eq!(stages(&text, "filtered$$range0"), ["even", "square"], "{text}");
    if !backend_available() {
        return;
    }
    let ir = emit_llvm(src);
    assert_eq!(ir.matches("call i64 @align_rt_par_map_reduce(").count(), 2, "{ir}");
    assert!(!ir.lines().any(|line| line.contains("call ")
        && (line.contains("@align_rt_par_map(") || line.contains("@align_rt_par_map_filter("))), "{ir}");
    let optimized = emit_llvm_optimized(src, &["mapped", "filtered"]);
    for name in ["mapped$$range0", "filtered$$range0"] {
        let kernel = parallel_kernel(&optimized, name);
        assert!(kernel.contains("vector.body") && !kernel.contains(" store ") && !kernel.contains(" call i64 @\"align"), "{kernel}");
    }
}

#[test]
fn staged_integer_sum_execution() {
    let src = r#"fn make() -> array<i64> = [-2,-1,0,1,2,3].to_array()
fn even(x:i64) -> bool = x%2 == 0
fn narrow(x:i64) -> i8 = x as i8
fn scaled(x:i8) -> i8 = x*2
fn sum(limit:i64, shift:i64, bias:i64) -> i64 =
  make().map(fn x { x+shift }).where(even).where(fn x { x>limit }).par_map(fn x { x*x+bias }).sum()
fn main() {
  print(sum(0,1,3))
  print(sum(99,1,3))
  mut empty: array_builder<i64> := array_builder()
  print(empty.build().where(even).par_map(narrow).sum())
  mut b: array_builder<i64> := array_builder()
  mut i := 0
  loop {
    b.push(i)
    i = i+1
    if i >= 65539 { break }
  }
  xs := b.build()
  print(xs.where(even).map(narrow).par_map(scaled).sum())
  print(xs.map(narrow).par_map(scaled).sum())
  print(xs.len())
}
"#;
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "pm-staged-run", src);
    assert!(!checked.diags.has_errors(), "{}", align_driver::format_diagnostics(&sm, &checked.diags));
    let mir = lower_to_mir(&checked.hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!(outputs(&text), ["sum"; 4], "{text}");
    let sum = mir.fns.iter().find(|f| f.name.as_str() == "sum").unwrap();
    let drops = sum.blocks.iter().flat_map(|b| &b.stmts).filter(|s| matches!(s, align_mir::Stmt::Drop(_)));
    assert_eq!(drops.count(), 2, "fresh source has a guarded exit and synchronous release:\n{text}");
    #[cfg(unix)]
    if backend_available() {
        owned_fixture::run("staged_integer_sum_execution", |_| {
            let out = build_and_run("pm-staged-run", src);
            assert!(out.status.success(), "{out:?}");
            assert_eq!(String::from_utf8_lossy(&out.stdout), "26\n0\n0\n4\n6\n65539\n");
        });
    }
}

#[test]
fn staged_integer_sums_need_no_array() {
    let src = r#"fn inc(x:i64) -> i64 = x+1
fn inv(x:i64) -> i64 = 10/x
fn nz(x:i64) -> bool = x!=0
fn check_div(x:i64) -> bool = 10%x == 0
fn helper(x:i64) -> i64 = inc(x)
fn fp(x:i64) -> f64 = x as f64
fn a(xs:slice<i64>) -> i64 = xs.where(nz).par_map(inv).sum()
fn b(xs:slice<i64>) -> i64 = xs.where(check_div).par_map(inc).sum()
fn c(xs:slice<i64>) -> i64 = xs.map(helper).par_map(inc).sum()
fn d(xs:slice<i64>) -> f64 = xs.map(inc).par_map(fp).sum()
fn e(xs:slice<i64>) -> i64 = xs.map(inc).par_map(inc).map(inc).sum()
fn f(xs:slice<i64>) -> i64 {
  ys := xs.where(nz).par_map(inc)
  return ys.sum()+ys.len()
}
fn g(xs:slice<i64>) -> i64 = xs.map(fn x { xs[x] }).par_map(inc).sum()
Row { live: bool, name: str, value: i64 }
fn h() -> i64 =
  [Row{live:true,name:"x",value:1}, Row{live:false,name:"y",value:10}, Row{live:true,name:"z",value:100}]
    .where(.live).value.par_map(inc).sum()
fn k(names:slice<str>) -> i64 = names.where(fn s { s.contains("a") }).par_map(fn s { s.len() }).sum()
fn main() {
  print(a([0,2]))
  print(b([1,3,5,10]))
  print(g([2,1,0]))
  print(h())
  print(k(["ab","b","cab"]))
}
"#;
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "pm-staged-exclusions", src);
    assert!(!checked.diags.has_errors(), "{}", align_driver::format_diagnostics(&sm, &checked.diags));
    let text = align_mir::print::program_to_string(&lower_to_mir(&checked.hir));
    // A sum of floats keeps its order, and the array of the others has another use.
    assert_eq!(outputs(&text), ["sum", "sum", "sum", "all", "all", "kept", "sum", "sum", "sum"], "{text}");
    #[cfg(unix)]
    if backend_available() {
        owned_fixture::run("staged_integer_sums_need_no_array", |_| {
            let out = build_and_run("pm-staged-exclusions", src);
            assert!(out.status.success(), "{out:?}");
            assert_eq!(String::from_utf8_lossy(&out.stdout), "5\n19\n6\n103\n5\n");
        });
    }
}

#[test]
fn staged_integer_sum_compilation_modes() {
    let library = "module ops\npub fn inc(x:i64) -> i64 = x+1\npub fn dup<T>(x:T) -> T = x\n";
    let main = r#"module main
import ops
fn square(x:i64) -> i64 = x*x
fn sum(x:i64) -> i64 = [x,x].map(fn y { y+1 }).par_map(square).sum()
fn main() {
  print(sum(ops.dup(2)))
  print([1,2].map(ops.inc).par_map(square).sum())
}
"#;
    let check_modes = || {
        let files = &[("ops.align", library), ("main.align", main)];
        let whole = whole_mir_multi("pm-sum-whole", files, "main.align");
        let per_unit = build_per_unit_multi("pm-sum-unit", files, "main.align");
        let entry = &per_unit.unit("main").mir;
        let per = align_mir::print::program_to_string(entry);
        assert_eq!(outputs(&whole), ["sum"; 2], "{whole}");
        // The interface says that the imported function is Pure, which is enough.
        assert_eq!(outputs(&per), ["sum"; 2], "{per}");
        #[cfg(unix)]
        if backend_available() {
            let a = build_and_run_multi("pm-sum-whole", files, "main.align");
            let b = per_unit.link_and_run();
            assert!(a.status.success() && b.status.success(), "{a:?} {b:?}");
            assert_eq!(a.stdout, b.stdout);
            assert_eq!(a.stdout, b"18\n13\n");
        }
    };
    #[cfg(unix)]
    owned_fixture::run("staged_integer_sum_compilation_modes", |_| check_modes());
    #[cfg(not(unix))]
    check_modes();
}

#[test]
fn par_map_reduction_preserves_integer_wrap() {
    if !backend_available() {
        return;
    }
    let src = "fn keep_i8(x: i8) -> i8 = x\nfn keep_u8(x: u8) -> u8 = x\nfn main() -> Result<(), Error> {\n  print([127, 1].par_map(keep_i8).sum())\n  print([200, 100].par_map(keep_u8).sum())\n  return Ok(())\n}\n";
    let out = build_and_run("pm-reduce-wrap", src);
    assert_eq!(out.status.code(), Some(0));
    // 128 in i8 is -128; 300 in u8 is 44. Both folds are modulo the result width.
    assert_eq!(String::from_utf8_lossy(&out.stdout), "-128\n44\n");
}

#[test]
fn par_map_reduction_captures_copy_context() {
    if !backend_available() {
        return;
    }
    let src = "fn main() -> Result<(), Error> {\n  k := 10\n  print([1, 2, 3].par_map(fn x { x + k }).sum())\n  return Ok(())\n}\n";
    let out = build_and_run("pm-reduce-capture", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "36\n");
}

#[test]
fn par_map_reduction_empty_input_returns_zero() {
    if !backend_available() {
        return;
    }
    let src = "fn dbl(x: i64) -> i64 = x * 2\nfn main() -> Result<(), Error> {\n  mut b: array_builder<i64> := array_builder()\n  xs := b.build()\n  print(xs.par_map(dbl).sum())\n  return Ok(())\n}\n";
    let out = build_and_run("pm-reduce-empty", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "0\n");
}

#[test]
fn par_map_reduction_range_kernel_returns_partials() {
    if !backend_available() {
        return;
    }
    let src = "fn dbl(x: i64) -> i64 = x * 2\npub fn run(xs: slice<i64>) -> i64 = xs.par_map(dbl).sum()\nfn main() -> i32 = 0\n";
    let ir = emit_llvm(src);
    let kernel = parallel_kernel(&ir, "run$$range0");
    assert!(
        kernel.contains(&format!("call i64 @\"{}\"(i64", align_symbol("dbl"))),
        "the reduction kernel must call the body directly:\n{kernel}"
    );
    assert!(kernel.contains(" = add i64") && kernel.contains("ret i64 %"), "the reduction kernel must return its partial:\n{kernel}");
}

#[test]
fn par_map_runtime_call_carries_static_body_work_weight() {
    if !backend_available() {
        return;
    }
    let src = r#"fn cheap(x: i64) -> i64 = x + 1
fn heavy(x: i64) -> i64 {
  mut a := x
  a = a * 2654435761
  a = a * a + 7
  a = a * 40503 - 99
  a = a * a + a
  return a ^ (a * 31 + 5)
}
fn unknown(x: i64) -> i64 {
  mut a := x
  loop {
    if a < 100 { break }
    a = a / 2
  }
  return a
}
fn endless(x: i64) -> i64 = if x < 1 { 0 } else { endless(x - 1) }
fn calls(x: i64) -> i64 = cheap(x) + unknown(x)
fn same(s: str) -> i64 = if s == "key" { 1 } else { 0 }
fn listed(x: i64) -> i64 {
  a := [x, x + 1, x + 2, x + 3, x + 4, x + 5, x + 6, x + 7, x + 8]
  return a[x & 7]
}
pub fn same_sum(xs: slice<str>) -> i64 = xs.par_map(same).sum()
pub fn listed_sum(xs: slice<i64>) -> i64 = xs.par_map(listed).sum()
pub fn unknown_sum(xs: slice<i64>) -> i64 = xs.par_map(unknown).sum()
pub fn endless_sum(xs: slice<i64>) -> i64 = xs.par_map(endless).sum()
pub fn calls_sum(xs: slice<i64>) -> i64 = xs.par_map(calls).sum()
pub fn stages_sum(xs: slice<i64>) -> i64 = xs.map(heavy).par_map(cheap).sum()
pub fn stages_unknown(xs: slice<i64>) -> i64 = xs.map(unknown).par_map(cheap).sum()
pub fn cheap_sum(xs: slice<i64>) -> i64 = xs.par_map(cheap).sum()
pub fn heavy_sum(xs: slice<i64>) -> i64 = xs.par_map(heavy).sum()
fn main() -> i32 = 0
"#;
    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "pm-work-weight", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    for (caller, weight) in [
        ("cheap_sum", 1),
        ("heavy_sum", 2),
        ("stages_sum", 2),
        // A loop, a recursion, and what calls or follows one have no known end.
        ("unknown_sum", 4),
        ("endless_sum", 4),
        ("calls_sum", 4),
        ("stages_unknown", 4),
        // A comparison takes as long as the texts are, and an array as many operations as it has elements.
        ("same_sum", 4),
        ("listed_sum", 2),
    ] {
        let node = text.lines().find(|line| line.contains(&format!(" = par_map {caller}$$range0("))).expect(caller);
        assert!(node.ends_with(&format!("work={weight}")), "{caller} should carry weight {weight}:\n{node}");
    }

    let ir = emit_llvm(src);
    let calls: Vec<&str> = ir.lines().filter(|line| line.contains("@align_rt_par_map_reduce(")).collect();
    assert!(calls.iter().any(|line| line.contains("i64 1, ptr")), "cheap reduction call must carry weight 1:\n{ir}");
    assert!(calls.iter().any(|line| line.contains("i64 2, ptr")), "heavy reduction call must carry weight 2:\n{ir}");
}

#[test]
fn chunks_par_map_chunk_function() {
    // `chunks(n).par_map(f)` derives each borrowed chunk view inside the range kernel.
    // [1..5].chunks(2) → [1,2],[3,4],[5]; chunk_sum → [3, 7, 5].
    let src = "fn chunk_sum(c: slice<i64>) -> i64 = c.sum()\nfn main() -> Result<(), Error> {\n  sums := [1, 2, 3, 4, 5].chunks(2).par_map(chunk_sum)\n  print(sums.len())\n  print(sums[0])\n  print(sums[2])\n  return Ok(())\n}\n";
    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "pm-chunks", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!((outputs(&text), stages(&text, "main$$range0")), (vec!["all"], vec!["chunk_sum"]), "{text}");
    assert!(!text.contains(" = chunks("), "the selected path must not construct chunk headers:\n{text}");
    if !backend_available() {
        return;
    }
    let out = build_and_run("pm-chunks", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "3\n3\n5\n");

    let ir = emit_llvm_optimized(src, &[]);
    assert!(!ir.contains("@align_rt_chunks("), "the selected path must not retain the runtime materializer:\n{ir}");
}

#[test]
fn virtual_chunks_empty_and_nonpositive_width_schedule_no_work() {
    let src = "fn chunk_sum(c: slice<i64>) -> i64 = c.sum()\nfn main() -> Result<(), Error> {\n  mut b: array_builder<i64> := array_builder()\n  empty := b.build()\n  zero := 0\n  negative := -1\n  huge := 9223372036854775807\n  a := [1, 2].chunks(zero).par_map(chunk_sum)\n  bsum := [1, 2].chunks(negative).par_map(chunk_sum).sum()\n  c := empty.chunks(1).par_map(chunk_sum)\n  d := [1, 2].chunks(huge).par_map(chunk_sum)\n  print(a.len())\n  print(bsum)\n  print(c.len())\n  print(d.len())\n  print(d[0])\n  return Ok(())\n}\n";
    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "pm-chunks-empty", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!(outputs(&text), ["all", "sum", "all", "all"], "{text}");
    assert!(!text.contains(" = chunks("), "no source may construct chunk headers:\n{text}");
    if !backend_available() {
        return;
    }
    let out = build_and_run("pm-chunks-empty", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "0\n0\n0\n1\n3\n");
}

#[test]
fn virtual_chunks_preserve_fresh_and_returned_base_ownership() {
    let src = "VALUES := [1, 2, 3, 4]\nfn make() -> array<i64> = [1, 2, 3, 4].to_array()\nfn borrow(xs: slice<i64>) -> slice<i64> = xs\nfn chunk_sum(xs: slice<i64>) -> i64 = xs.sum()\nfn fresh_materialize() -> i64 {\n  ys := make().chunks(2).par_map(chunk_sum)\n  return ys.sum()\n}\nfn fresh_reduce() -> i64 = make().chunks(2).par_map(chunk_sum).sum()\nfn named_reduce() -> i64 {\n  xs := make()\n  return xs.chunks(2).par_map(chunk_sum).sum()\n}\nfn arena_reduce() -> i64 = arena {\n  xs := [1, 2, 3, 4].to_array()\n  xs.chunks(2).par_map(chunk_sum).sum()\n}\nfn static_reduce() -> i64 = VALUES.chunks(2).par_map(chunk_sum).sum()\nfn returned_borrow(xs: slice<i64>) -> i64 = borrow(xs).chunks(2).par_map(chunk_sum).sum()\nfn main() -> Result<(), Error> {\n  print(fresh_materialize())\n  print(fresh_reduce())\n  print(named_reduce())\n  print(arena_reduce())\n  print(static_reduce())\n  print(returned_borrow(VALUES))\n  return Ok(())\n}\n";
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "pm-chunks-base-ownership", src);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let mir = lower_to_mir(&checked.hir);
    let text = align_mir::print::program_to_string(&mir);
    // A fresh returned owner has one call-success drop edge plus the existing guarded exit edge;
    // the materializing function also drops its owned result. The shared live flag makes the two
    // source-owner sites mutually exclusive at runtime. A returned borrowed slice adds no Drop.
    for (name, expected_drop_sites) in [
        ("fresh_materialize", 3),
        ("fresh_reduce", 2),
        ("returned_borrow", 0),
    ] {
        let function = mir
            .fns
            .iter()
            .find(|function| function.name.as_str() == name)
            .unwrap_or_else(|| panic!("missing ownership fixture function `{name}`"));
        let drops = function
            .blocks
            .iter()
            .flat_map(|block| &block.stmts)
            .filter(|statement| matches!(statement, align_mir::Stmt::Drop(_)))
            .count();
        assert_eq!(drops, expected_drop_sites, "{name} guarded owner/drop topology:\n{text}");
    }
    assert_eq!(outputs(&text).len(), 6, "every direct base form must run on several threads:\n{text}");
    assert!(!text.contains(" = chunks("), "no ownership class may reintroduce the header materializer:\n{text}");
    if !backend_available() {
        return;
    }
    let out = build_and_run("pm-chunks-base-ownership", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "10\n10\n10\n10\n10\n10\n");
}

#[test]
fn virtual_chunks_imported_generic_callable_matches_whole_and_per_unit() {
    let library = "module chunks\nfn size<T>(xs: slice<T>) -> i64 = xs.len()\npub fn size_i64(xs: slice<i64>) -> i64 = size(xs)\n";
    let main = "module main\nimport chunks\nfn main() -> Result<(), Error> {\n  print([1, 2, 3, 4, 5].chunks(2).par_map(chunks.size_i64).sum())\n  return Ok(())\n}\n";
    let files = &[("chunks.align", library), ("main.align", main)];
    let whole_mir = whole_mir_multi("pm-chunks-generic-whole", files, "main.align");
    assert_eq!(outputs(&whole_mir), ["sum"], "{whole_mir}");
    let per_unit = build_per_unit_multi("pm-chunks-generic-per-unit", files, "main.align");
    let per_unit_mir = align_mir::print::program_to_string(&per_unit.unit("main").mir);
    assert_eq!(outputs(&per_unit_mir), ["sum"], "{per_unit_mir}");
    assert!(!whole_mir.contains(" = chunks(") && !per_unit_mir.contains(" = chunks("), "{whole_mir}\n{per_unit_mir}");
    if !backend_available() {
        return;
    }
    let whole = build_and_run_multi("pm-chunks-generic-whole", files, "main.align");
    let per = per_unit.link_and_run();
    assert_eq!(whole.status.code(), Some(0));
    assert_eq!(per.status.code(), Some(0));
    assert_eq!(whole.stdout, per.stdout);
    assert_eq!(String::from_utf8_lossy(&whole.stdout), "5\n");
}

#[test]
fn chunks_par_map_materialization_crosses_runtime_floor() {
    // Keep the output-materializing path separate from the reduction test: 65,537 one-element
    // virtual chunks take several ranges while deriving borrowed views and writing an owned result.
    let src = "fn chunk_sum(c: slice<i64>) -> i64 = c.sum()\nfn main() -> Result<(), Error> {\n  mut b: array_builder<i64> := array_builder()\n  mut i := 0\n  loop {\n    b.push(i)\n    i = i + 1\n    if i >= 65537 { break }\n  }\n  xs := b.build()\n  sums := xs.chunks(1).par_map(chunk_sum)\n  print(sums.len())\n  print(sums[0])\n  print(sums[65536])\n  return Ok(())\n}\n";
    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "pm-chunks-large", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!(outputs(&text), ["all"], "{text}");
    assert!(!text.contains(" = chunks("), "large chunks map must not materialize input headers:\n{text}");
    if !backend_available() {
        return;
    }
    let out = build_and_run("pm-chunks-large", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "65537\n0\n65536\n");
}

#[test]
fn chunks_par_map_then_reduce() {
    // Chunk-parallel sums, then a final reduction over the per-chunk results: 3+7+11 = 21.
    let src = "fn chunk_sum(c: slice<i64>) -> i64 = c.sum()\nfn main() -> Result<(), Error> {\n  total := [1, 2, 3, 4, 5, 6].chunks(2).par_map(chunk_sum).sum()\n  print(total)\n  return Ok(())\n}\n";
    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "pm-chunks-reduce", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!(outputs(&text), ["sum"], "direct chunk sum must not materialize per-chunk results:\n{text}");
    if !backend_available() {
        return;
    }
    let out = build_and_run("pm-chunks-reduce", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "21\n");
}

#[cfg(unix)]
#[test]
fn chunks_par_map_slice_sums_wrap_across_ranges_and_short_tails() {
    // 65,538 logical chunks, with two elements in the last one.
    let src = r#"fn sig(xs: slice<i8>) -> i8 = xs.sum()
fn uns(xs: slice<u8>) -> u8 = xs.sum()
fn main() -> Result<(), Error> {
  mut a: array_builder<i8> := array_builder()
  mut b: array_builder<u8> := array_builder()
  mut i := 0
  loop {
    a.push(127)
    b.push(255)
    i = i + 1
    if i >= 196613 { break }
  }
  xs := a.build()
  ys := b.build()
  print(xs.chunks(3).par_map(sig).sum())
  print(ys.chunks(3).par_map(uns).sum())
  print(ys.chunks(9223372036854775807).par_map(uns).sum())
  print(xs.chunks(0).par_map(sig).sum())
  return Ok(())
}
"#;
    if !backend_available() {
        return;
    }
    owned_fixture::run("chunks_par_map_slice_sums_wrap_across_ranges_and_short_tails", |_| {
        let out = build_and_run("pm-chunks-sum-tail", src);
        assert!(out.status.success(), "{out:?}");
        // 196,613 is 5 modulo 256.
        assert_eq!(String::from_utf8_lossy(&out.stdout), "123\n251\n251\n0\n");
    });
}

#[test]
fn chunks_par_map_reduction_crosses_runtime_floor() {
    // 65,537 one-element chunks cross the caller-only floor, so this exercises virtual slice-view
    // derivation on worker ranges as well as the direct chunk reduction. The sum is 0..=65,536.
    let src = "fn chunk_sum(c: slice<i64>) -> i64 = c.sum()\nfn main() -> Result<(), Error> {\n  mut b: array_builder<i64> := array_builder()\n  mut i := 0\n  loop {\n    b.push(i)\n    i = i + 1\n    if i >= 65537 { break }\n  }\n  xs := b.build()\n  total := xs.chunks(1).par_map(chunk_sum).sum()\n  print(total)\n  return Ok(())\n}\n";
    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "pm-chunks-reduce-large", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!(outputs(&text), ["sum"], "{text}");
    assert!(!text.contains(" = chunks("), "large chunk reduction must not materialize input headers:\n{text}");
    if !backend_available() {
        return;
    }
    let out = build_and_run("pm-chunks-reduce-large", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "2147516416\n");
}

#[test]
fn chunks_par_map_filter_preserves_slice_inputs() {
    let src = "fn keep(c: slice<i64>) -> bool = c.len() == 2\nfn chunk_sum(c: slice<i64>) -> i64 = c.sum()\nfn main() -> Result<(), Error> {\n  sums := [1, 2, 3, 4, 5].chunks(2).where(keep).par_map(chunk_sum)\n  print(sums.len())\n  print(sums[0])\n  print(sums[1])\n  return Ok(())\n}\n";
    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "pm-chunks-filter", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!((outputs(&text), stages(&text, "main$$range0")), (vec!["kept"], vec!["keep", "chunk_sum"]), "{text}");
    assert!(!text.contains(" = chunks("), "a filter must not construct chunk headers:\n{text}");
    if !backend_available() {
        return;
    }
    let out = build_and_run("pm-chunks-filter", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "2\n3\n7\n");
}

#[test]
fn chunks_par_map_rejects_slice_result() {
    let src = "fn identity(c: slice<i64>) -> slice<i64> = c\nfn main() -> Result<(), Error> {\n  sums := [1, 2, 3].chunks(1).par_map(identity)\n  print(sums.len())\n  return Ok(())\n}\n";
    assert!(check_errs("pm-chunks-slice-result", src), "par_map must reject a borrowed slice result");
    assert!(
        check_diagnostics("pm-chunks-slice-result", src).contains("'par_map' result must be a primitive scalar"),
        "the rejection should name the result contract"
    );
}

#[test]
fn chunks_par_map_reduction_preserves_integer_wrap_across_workers() {
    let src = "fn keep(c: slice<i8>) -> i8 = c[0]\nfn main() -> Result<(), Error> {\n  mut b: array_builder<i8> := array_builder()\n  mut i := 0\n  loop {\n    b.push(127)\n    i = i + 1\n    if i >= 65537 { break }\n  }\n  xs := b.build()\n  total := xs.chunks(1).par_map(keep).sum()\n  print(total)\n  return Ok(())\n}\n";
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "pm-chunks-reduce-wrap", src);
    assert!(!checked.diags.has_errors(), "unexpected errors:\n{}", align_driver::format_diagnostics(&sm, &checked.diags));
    let mir = lower_to_mir(&checked.hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!(outputs(&text), ["sum"], "{text}");
    if !backend_available() {
        return;
    }
    let out = build_and_run("pm-chunks-reduce-wrap", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "127\n");
}

#[test]
fn chunks_par_map_inside_arena_uses_no_chunk_buffer() {
    if !backend_available() {
        return;
    }
    // The direct stage-free range reduction derives slice views in its kernel, so no heap-backed
    // chunk-header array exists to release before `arena_end`. (1+2)+(3+4) = 10.
    let src = "fn chunk_sum(c: slice<i64>) -> i64 = c.sum()\nfn main() -> Result<(), Error> {\n  arena {\n    total := [1, 2, 3, 4].chunks(2).par_map(chunk_sum).sum()\n    print(total)\n  }\n  return Ok(())\n}\n";
    let out = build_and_run("pm-chunks-arena", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "10\n");
    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "m", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!(outputs(&text), ["sum"], "{text}");
    assert!(!text.contains(" = chunks("), "the virtual source must not construct chunk headers:\n{text}");
    let ir = emit_llvm(src);
    assert!(
        !ir.contains("call { ptr, i64 } @align_rt_chunks("),
        "the virtual source must not call the materializer:\n{ir}"
    );
}

#[test]
fn chunks_par_map_impure_rejected() {
    // The Pure requirement still applies to a chunk-consuming function.
    let src = "fn noisy(c: slice<i64>) -> i64 {\n  print(c.len())\n  return c.sum()\n}\nfn main() -> Result<(), Error> {\n  s := [1, 2].chunks(1).par_map(noisy)\n  print(s.len())\n  return Ok(())\n}\n";
    assert!(check_errs("pm-chunks-impure", src));
}

#[test]
fn chunks_par_map_view_write_rejected() {
    // `out` is not part of the function-value type, so the Pure check must inspect the body rather
    // than relying on the callable signature. Writing a chunk's slice would race across ranges and
    // also contradict the generated kernel's readonly context/input contract.
    let src = "fn touches(out c: slice<i64>) -> i64 {\n  c[0] = 99\n  return c.len()\n}\nfn main() -> Result<(), Error> {\n  s := [1, 2].chunks(1).par_map(touches)\n  print(s.len())\n  return Ok(())\n}\n";
    assert!(check_errs("pm-chunks-view-write", src));
}

#[test]
fn chunks_par_map_bulk_view_writes_rejected() {
    let cases = [
        (
            "vec-store",
            "fn touches(out c: slice<i64>) -> i64 {\n  v: vec2<i64> := [1, 2]\n  c.store(0, v)\n  return c[0]\n}\nfn main() -> Result<(), Error> {\n  s := [1, 2].chunks(1).par_map(touches)\n  print(s.len())\n  return Ok(())\n}\n",
        ),
        (
            "map-into",
            "fn inc(x: i64) -> i64 = x + 1\nfn touches(out c: slice<i64>) -> i64 {\n  [1].map(inc).map_into(c)\n  return c[0]\n}\nfn main() -> Result<(), Error> {\n  s := [1, 2].chunks(1).par_map(touches)\n  print(s.len())\n  return Ok(())\n}\n",
        ),
    ];
    for (name, src) in cases {
        assert!(check_errs(&format!("pm-chunks-{name}"), src), "{name} must be impure");
    }
}

#[test]
fn par_map_takes_parallel_path_and_is_correct() {
    if !backend_available() {
        return;
    }
    // A direct (no prior stages) array source runs in parallel (runtime work-split). Correctness
    // across thread boundaries: dbl over [1..12] → sum 156, first 2, last 24.
    let src = "fn dbl(x: i64) -> i64 = x * 2\nfn main() -> Result<(), Error> {\n  xs := [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12].par_map(dbl)\n  print(xs.sum())\n  print(xs[0])\n  print(xs[11])\n  return Ok(())\n}\n";
    let out = build_and_run("pm-parallel", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "156\n2\n24\n");
    // The direct par_map lowers to the parallel runtime path (not the sequential collect loop).
    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "m", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!(outputs(&text), ["all"], "a direct par_map should take the parallel path:\n{text}");
}

#[test]
fn par_map_range_kernel_owns_the_direct_element_loop() {
    if !backend_available() {
        return;
    }
    let src = "fn dbl(x: i64) -> i64 = x * 2\nfn main() -> i32 {\n  ys := [1, 2, 3].par_map(dbl)\n  return ys[0] as i32\n}\n";
    let ir = emit_llvm(src);
    let kernel = parallel_kernel(&ir, "main$$range0");
    assert!(kernel.contains("(ptr noalias writeonly captures(none) %0, i64 %1, i64 %2, ptr %3,"), "{kernel}");
    assert!(kernel.contains("getelementptr inbounds i64"), "range kernel needs typed element GEPs:\n{kernel}");
    assert!(
        kernel.contains(&format!("call i64 @\"{}\"(i64", align_symbol("dbl"))),
        "the element loop must call its known body directly:\n{kernel}"
    );
    assert!(!kernel.contains("call i64 %"), "the element loop must not retain an indirect per-element callback:\n{kernel}");
}

#[test]
fn cheap_par_map_range_kernel_vectorizes_after_specialization() {
    if !backend_available() {
        return;
    }
    let src = "fn dbl(x: i64) -> i64 = x * 2\npub fn run(xs: slice<i64>) -> array<i64> = xs.par_map(dbl)\nfn main() -> i32 = 0\n";
    let ir = emit_llvm_optimized(src, &["run"]);
    let kernel = parallel_kernel(&ir, "run$$range0");

    assert!(
        kernel.contains("vector.body") && kernel.contains("load <") && kernel.contains("store <"),
        "a cheap arithmetic range kernel should expose a vectorized loop to LLVM:\n{kernel}"
    );
    assert!(
        !kernel.contains(&format!("call i64 @\"{}\"", align_symbol("dbl")))
            && !kernel
                .lines()
                .any(|line| line.trim_start().starts_with("call ") && line.contains(" %")),
        "the optimized hot loop must inline the body and contain no per-element call:\n{kernel}"
    );
}

#[test]
fn par_map_after_length_preserving_maps_uses_one_range_kernel() {
    if !backend_available() {
        return;
    }
    let src = "fn add_one(x: i64) -> i64 = x + 1\nfn triple(x: i64) -> i64 = x * 3\nfn finish(x: i64) -> i64 = x - 1\nfn main() -> Result<(), Error> {\n  out := [1, 2, 3].map(add_one).map(triple).par_map(finish)\n  print(out.sum())\n  return Ok(())\n}\n";
    let out = build_and_run("pm-staged-map", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "24\n");

    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "pm-staged-map", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!(outputs(&text), ["all"], "{text}");
    assert_eq!(stages(&text, "main$$range0"), ["add_one", "triple", "finish"], "the map chain should be one kernel:\n{text}");
}

#[test]
fn staged_par_map_captures_share_one_immutable_context() {
    if !backend_available() {
        return;
    }
    let src = "fn triple(x: i64) -> i64 = x * 3\nfn main() -> Result<(), Error> {\n  add := 1\n  bias := 2\n  out := [1, 2, 3].map(fn x { x + add }).map(triple).par_map(fn x { x + bias })\n  print(out.sum())\n  return Ok(())\n}\n";
    let out = build_and_run("pm-staged-captures", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "33\n");
}

#[test]
fn par_map_after_multiple_filters_uses_one_stable_parallel_node() {
    if !backend_available() {
        return;
    }
    // Both filters run in source order, and only the survivors reach the terminal map: [2, 4] → [6, 12].
    let src = "fn positive(x: i64) -> bool = x > 0\nfn even(x: i64) -> bool = x % 2 == 0\nfn dec(x: i64) -> i64 = x * 3\nfn main() -> Result<(), Error> {\n  out := [-2, -1, 0, 1, 2, 3, 4].where(positive).where(even).par_map(dec)\n  print(out.sum())\n  print(out.len())\n  print(out[0])\n  print(out[1])\n  return Ok(())\n}\n";
    let out = build_and_run("pm-multi-where", src);
    assert_eq!(out.status.code(), Some(0), "stdout={} stderr={}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "18\n2\n6\n12\n");
    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "m", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!(outputs(&text), ["kept"], "{text}");
    assert_eq!(stages(&text, "main$$range0"), ["positive", "even", "dec"], "filters should be in one kernel:\n{text}");
}

#[test]
fn par_map_after_string_contains_filter_uses_stable_compaction() {
    if !backend_available() {
        return;
    }
    let src = "fn main() -> Result<(), Error> {\n  out := [\"alpha\", \"beta\", \"alphabet\", \"gamma\"].where(fn s { s.contains(\"alpha\") }).par_map(fn s { s.len() })\n  print(out.len())\n  print(out[0])\n  print(out[1])\n  return Ok(())\n}\n";
    let out = build_and_run("pm-string-contains", src);
    assert_eq!(out.status.code(), Some(0), "stdout={} stderr={}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "2\n5\n8\n");

    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "pm-string-contains", src).hir);
    let text = align_mir::print::program_to_string(&mir);
    assert_eq!(outputs(&text), ["kept"], "{text}");

    // The needle is the same for all elements, so what is known about it is found out once in a part.
    let ir = emit_llvm(src);
    let kernel = parallel_kernel(&ir, "main$$range0");
    assert!(kernel.contains("@align_rt_str_"), "string filter kernel should use the existing string ABI:\n{kernel}");
}

#[test]
fn impure_where_stage_rejected_before_parallel_widening() {
    let src = "fn noisy(x: i64) -> bool {\n  print(x)\n  return x > 0\n}\nfn finish(x: i64) -> i64 = x * 2\nfn main() -> Result<(), Error> {\n  ys := [1, 2].where(noisy).par_map(finish)\n  print(ys.sum())\n  return Ok(())\n}\n";
    assert!(check_errs("pm-where-impure", src));
}

#[test]
fn par_map_rejects_mutable_slice_alias_in_where() {
    // The slice descriptor is Copy, so a lambda can capture an alias of mutable array storage. A
    // local `mut` rebind of that descriptor must still be treated as a caller-view write, not as
    // private scalar state; the widened where count/scatter kernels would otherwise race and rerun
    // the store.
    let src = "fn main() -> Result<(), Error> {\n  mut xs := [1, 2, 3, 4]\n  view: slice<i64> := xs\n  ys := xs.where(fn x {\n    mut v: slice<i64> := view\n    v[0] = x\n    return true\n  }).par_map(fn x { x })\n  print(ys.len())\n  return Ok(())\n}\n";
    assert!(check_errs("pm-where-view-write", src));
}

#[test]
fn par_map_filter_empty_result_is_a_valid_owned_array() {
    if !backend_available() {
        return;
    }
    let src = "fn never(x: i64) -> bool = x < 0\nfn finish(x: i64) -> i64 = x * 2\nfn main() -> Result<(), Error> {\n  out := [1, 2, 3].where(never).par_map(finish)\n  print(out.len())\n  print(out.sum())\n  return Ok(())\n}\n";
    let out = build_and_run("pm-where-empty", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "0\n0\n");
}

#[test]
fn par_map_filter_captures_share_the_context_record() {
    if !backend_available() {
        return;
    }
    let src = "fn main() -> Result<(), Error> {\n  limit := 1\n  bias := 10\n  out := [0, 1, 2, 3].where(fn x { x > limit }).par_map(fn x { x + bias })\n  print(out.len())\n  print(out[0])\n  print(out[1])\n  return Ok(())\n}\n";
    let out = build_and_run("pm-where-capture", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "2\n12\n13\n");
}

/// Several threads give what one gives: for no elements, for fewer than one part has, and for many parts. The sizes make the
/// last part and the last chunk short.
#[cfg(unix)]
#[test]
fn par_map_gives_what_one_thread_gives() {
    let pipelines = [
        ("xs", "f"),
        ("xs.where(fn x { x % 3 != k })", "fn x { x * k - 7 }"),
        ("xs.where(fn x { x > k })", "fn x { x as i32 }"),
        ("xs.where(fn x { x < 0 })", "f"),
        ("xs.map(fn x { x + k }).where(fn x { x % 5 == 1 || x % 7 == 2 }).map(f)", "fn x { x as u8 }"),
        ("xs.where(fn x { x % 2 == 0 })", "fn x { x > k }"),
        ("xs", "fn x { x as f64 / 3.0 }"),
        ("rows.where(.on).where(fn r { r.id > k })", "fn r { r.id * r.weight }"),
        ("rows.weight.where(fn w { w != 2 })", "fn w { w + k }"),
        ("rows.where(fn r { r.name.contains(needle) })", "fn r { r.name.len() + r.id }"),
        ("xs.chunks(7)", "fn c { c.sum() + c.len() }"),
        ("xs.chunks(k)", "fn c { c[0] * 3 + c.len() }"),
        ("xs.chunks(1024)", "fn c { c.max() }"),
        ("xs.chunks(5).where(fn c { c[0] % 2 == 0 })", "fn c { c[c.len() - 1] }"),
        ("xs.chunks(9).map(fn c { c.sum() }).where(fn s { s % 4 != 0 })", "f"),
        ("xs.map(fn x { x * 2 }).to_array().chunks(k + 6)", "fn c { c.sum() }"),
    ];
    let mut source = String::from(
        "Row { on: bool, id: i64, name: str, weight: i64 }\nfn f(x: i64) -> i64 = x * 31 + 5\n",
    );
    let mut calls = String::new();
    for (n, (from, f)) in pipelines.iter().enumerate() {
        source.push_str(&format!(
            "fn p{n}(xs: slice<i64>, borrow rows: array<Row>, k: i64, needle: str) -> bool {{\n  \
             one := {from}.map({f}).to_array()\n  all := {from}.par_map({f})\n  \
             if one.len() != all.len() {{ return false }}\n  mut i := 0\n  loop {{\n    \
             if i >= one.len() {{ break true }}\n    if one[i] != all[i] {{ break false }}\n    i = i + 1\n  }}\n}}\n"
        ));
        // A sum of floats has the order of the source on one thread only.
        if !f.contains("f64") && !f.contains("x > k") {
            source.push_str(&format!(
                "fn s{n}(xs: slice<i64>, borrow rows: array<Row>, k: i64, needle: str) -> bool = {from}.map({f}).sum() == {from}.par_map({f}).sum()\n"
            ));
            calls.push_str(&format!("  if !s{n}(xs, rows, k, \"b\") {{ print(\"sum {n}\") }}\n"));
        }
        calls.push_str(&format!("  if !p{n}(xs, rows, k, \"b\") {{ print(\"array {n}\") }}\n"));
    }
    source.push_str(&format!(
        "fn check(size: i64, k: i64) {{\n  mut numbers: array_builder<i64> := array_builder()\n  \
         mut i := 0\n  loop {{\n    if i >= size {{ break }}\n    numbers.push(i * 7919 % 1009)\n    i = i + 1\n  }}\n  \
         owned := numbers.build()\n  xs: slice<i64> := owned\n  \
         rows := xs.map(fn n {{ Row {{ on: n % 3 != 0, id: n, name: if n % 4 == 0 {{ \"abc\" }} else {{ \"xyzw\" }}, weight: n % 5 }} }}).to_array()\n{calls}}}\n\
         fn main() {{\n  check(0, 3)\n  check(1, 1)\n  check(2, 3)\n  check(1023, 4)\n  check(70001, 3)\n  check(262147, 11)\n  print(\"done\")\n}}\n"
    ));
    let checked = check(&mut SourceMap::new(), "pm-same", &source);
    assert!(!checked.diags.has_errors(), "{}\n{source}", check_diagnostics("pm-same", &source));
    let text = align_mir::print::program_to_string(&lower_to_mir(&checked.hir));
    // Every one of them runs on several threads, and none builds the headers of its chunks.
    assert_eq!(outputs(&text).len(), 2 * pipelines.len() - 2, "{text}");
    assert!(!text.contains(" = chunks("), "{text}");
    if !backend_available() {
        return;
    }
    owned_fixture::run("par_map_gives_what_one_thread_gives", |_| {
        let out = build_and_run("pm-same", &source);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "done\n");
    });
}

/// The kernel is lowered as the loop of one thread is, so what is behind a `where` has vectors there too.
#[test]
fn par_map_behind_a_filter_has_vectors() {
    if !backend_available() {
        return;
    }
    let src = "pub fn vowels(xs: slice<u8>) -> i64 = xs.where(fn c { c == 97 || c == 101 || c == 105 || c == 111 || c == 117 }).par_map(fn c { 1 as i64 }).sum()\n\
        pub fn chunked(xs: slice<i64>) -> i64 = xs.chunks(16).par_map(fn c { c.sum() * 3 }).sum()\n\
        pub fn weighed(xs: slice<i32>, k: i32) -> i32 = xs.where(fn x { x > k }).par_map(fn x { x + k }).sum()\nfn main() -> i32 = 0\n";
    let ir = emit_llvm_optimized(src, &["vowels", "chunked", "weighed"]);
    for name in ["vowels$$range0", "chunked$$range0", "weighed$$range0"] {
        let kernel = parallel_kernel(&ir, name);
        assert!(kernel.contains(" = load <"), "{kernel}");
        assert!(!kernel.contains(" call i64 @\"align") && !kernel.contains(" call zeroext i1 @\"align"), "{kernel}");
    }
}

// --- purity (Pure requirement) ---

#[test]
fn impure_named_map_stage_rejected_before_parallel_widening() {
    let src = "fn noisy(x: i64) -> i64 {\n  print(x)\n  return x\n}\nfn finish(x: i64) -> i64 = x * 2\nfn main() -> Result<(), Error> {\n  ys := [1, 2].map(noisy).par_map(finish)\n  print(ys.sum())\n  return Ok(())\n}\n";
    assert!(check_errs("pm-staged-impure-named", src));
}

#[test]
fn impure_capturing_map_stage_rejected_before_parallel_widening() {
    let src = "fn main() -> Result<(), Error> {\n  k := 10\n  ys := [1, 2].map(fn x {\n    print(x)\n    return x + k\n  }).par_map(fn x { x * 2 })\n  print(ys.sum())\n  return Ok(())\n}\n";
    assert!(check_errs("pm-staged-impure-capture", src));
}

#[test]
fn par_map_impure_function_rejected() {
    // A function that prints has a side effect — rejected by the Pure requirement.
    let src = "fn noisy(x: i64) -> i64 {\n  print(x)\n  return x\n}\nfn main() -> Result<(), Error> {\n  ys := [1, 2].par_map(noisy)\n  print(ys.sum())\n  return Ok(())\n}\n";
    assert!(check_errs("pm-impure", src));
}

#[test]
fn par_map_transitively_impure_rejected() {
    // Purity is transitive: `mid` calls `leaf` which prints, so `mid` is impure too.
    let src = "fn leaf(x: i64) -> i64 {\n  print(x)\n  return x\n}\nfn mid(x: i64) -> i64 = leaf(x) + 1\nfn main() -> Result<(), Error> {\n  ys := [1, 2].par_map(mid)\n  print(ys.sum())\n  return Ok(())\n}\n";
    assert!(check_errs("pm-trans", src));
}

#[test]
fn par_map_calling_pure_helper_ok() {
    if !backend_available() {
        return;
    }
    // A pure function that calls another pure function is still Pure — accepted.
    let src = "fn inc(x: i64) -> i64 = x + 1\nfn step(x: i64) -> i64 = inc(x) * 2\nfn main() -> Result<(), Error> {\n  ys := [1, 2, 3].par_map(step)\n  print(ys.sum())\n  return Ok(())\n}\n";
    let out = build_and_run("pm-purehelper", src);
    assert_eq!(out.status.code(), Some(0));
    // (1+1)*2 + (2+1)*2 + (3+1)*2 = 4 + 6 + 8 = 18
    assert_eq!(String::from_utf8_lossy(&out.stdout), "18\n");
}
