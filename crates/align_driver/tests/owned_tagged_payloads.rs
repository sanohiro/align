//! L1a/L1b: the canonical recursive Drop plan and direct Move tagged payloads.
//!
//! Runtime cases intentionally exercise ownership transfers and replacement. A stale alias
//! double-frees and aborts; a missing transfer corrupts the observed payload. Allocation/free
//! parity is measured by `bench/owned_tagged_payload`.

mod common;
use common::*;
#[cfg(unix)]
#[path = "helpers/owned_fixture.rs"]
mod owned_fixture;

const DECL: &str = "Item { detail: Option<string>, n: i64 }\n";

#[test]
#[cfg(unix)]
fn conditional_options_reuse_the_join_slot_across_loop_iterations() {
    if !backend_available() {
        return;
    }
    owned_fixture::run(
        "conditional_options_reuse_the_join_slot_across_loop_iterations",
        |_| {
            let provider = r#"module probe
pub fn score(text: str, raw: slice<u8>) -> i64 {
  mut total: i64 := 0
  mut i: i64 := 0
  empty: slice<u32> := []
  loop {
    if i == 4 { break }
    even := i % 2 == 0
    needle := if even { "a" } else { "!" }
    total = total + (text.find(needle) else -5)
    total = total + (text.rfind(needle) else -5)
    small: i8 := if even { 4 } else { 127 }
    total = total + (small.checked_add(1) else -5) as i64
    end := if even { raw.len() } else { raw.len() - 1 }
    words: slice<u32> := raw[..end].view_le() else empty
    if words.len() != 0 { total = total + words[0] as i64 }
    i = i + 1
  }
  return total
}
"#;
            let consumer = r#"module main
import probe
fn main() -> i32 {
  mut data := buffer(0)
  data.put_u32_le(9)
  // Two successful first/last searches contribute 8, four misses -20,
  // alternating checked results cancel, and two typed views contribute 18.
  if probe.score("ababa", data.bytes()) != 6 { return 1 }
  return 0
}
"#;
            let files = [("probe.align", provider), ("main.align", consumer)];
            let whole = build_and_run_multi("conditional-option-loop-whole", &files, "main.align");
            assert_eq!(
                whole.status.code(),
                Some(0),
                "{}",
                String::from_utf8_lossy(&whole.stderr)
            );
            let units = build_per_unit_multi("conditional-option-loop-units", &files, "main.align");
            let output = units.link_and_run();
            assert_eq!(
                output.status.code(),
                Some(0),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        },
    );
}

fn mir_text(src: &str) -> String {
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "owned-tagged-payload.align", src);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    align_mir::print::program_to_string(&lower_to_mir(&checked.hir))
}

#[test]
fn option_string_field_constructs_none_and_some() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Item { detail: Option<string>, n: i64 }\n",
        "fn main() -> i32 {\n",
        "  a := Item { detail: None, n: 3 }\n",
        "  b := Item { detail: Some(\"hello\".clone()), n: 4 }\n",
        "  s := b.detail else { return 90 }\n",
        "  return (a.n + b.n + s.len()) as i32\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("owned-option-field-basic", src).status.code(),
        Some(12)
    );
}

#[test]
fn whole_struct_return_and_pass_transfer_one_owner() {
    if !backend_available() {
        return;
    }
    let src = format!(
        "{DECL}\
         fn make(some: bool) -> Item {{\n\
           if some {{ return Item {{ detail: Some(\"abc\".clone()), n: 5 }} }}\n\
           return Item {{ detail: None, n: 7 }}\n\
         }}\n\
         fn take(v: Item) -> i64 {{\n\
           s := v.detail else {{ return v.n }}\n\
           return v.n + s.len()\n\
         }}\n\
         fn main() -> i32 {{ return (take(make(true)) + take(make(false))) as i32 }}\n"
    );
    assert_eq!(
        build_and_run("owned-option-field-transfer", &src)
            .status
            .code(),
        Some(15)
    );
}

#[test]
fn whole_struct_replacement_covers_all_tag_transitions() {
    if !backend_available() {
        return;
    }
    let src = format!(
        "{DECL}\
         fn main() -> i32 {{\n\
           mut v := Item {{ detail: Some(\"old\".clone()), n: 1 }}\n\
           v = Item {{ detail: Some(\"newer\".clone()), n: 2 }}\n\
           v = Item {{ detail: None, n: 3 }}\n\
           v = Item {{ detail: Some(\"final\".clone()), n: 4 }}\n\
           s := v.detail else {{ return 90 }}\n\
           return (v.n + s.len()) as i32\n\
         }}\n"
    );
    assert_eq!(
        build_and_run("owned-option-field-reassign", &src)
            .status
            .code(),
        Some(9)
    );
}

#[test]
fn field_replacement_covers_all_tag_transitions() {
    if !backend_available() {
        return;
    }
    let src = format!(
        "{DECL}\
         fn main() -> i32 {{\n\
           mut v := Item {{ detail: Some(\"old\".clone()), n: 7 }}\n\
           v.detail = Some(\"newer\".clone())\n\
           v.detail = None\n\
           v.detail = Some(\"final\".clone())\n\
           s := v.detail else {{ return 90 }}\n\
           return (v.n + s.len()) as i32\n\
         }}\n"
    );
    let mir = mir_text(&src);
    assert_eq!(
        mir.matches("drop_value").count(),
        3,
        "each old tagged field must be dropped before replacement:\n{mir}"
    );
    let ir = emit_llvm(&src);
    assert!(
        ir.matches("dropoptissome").count() >= 4,
        "replacement and final struct Drop must all test the tag:\n{ir}"
    );
    assert_eq!(
        build_and_run("owned-option-field-replace", &src)
            .status
            .code(),
        Some(12)
    );
}

#[test]
fn arena_owned_field_replacement_does_not_drop_the_old_leaf_individually() {
    let src = format!(
        "{DECL}\
         fn main() -> i32 {{\n\
           mut v := Item {{ detail: Some(\"old\".clone()), n: 7 }}\n\
           v.detail = Some(\"new\".clone())\n\
           return v.n as i32\n\
         }}\n"
    );
    let mut sm = SourceMap::new();
    let mut checked = check(&mut sm, "arena-owned-field-replace.align", &src);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );

    // The public language has no arena-backed `string` producer yet: `.clone()` is deliberately
    // free-standing. Override the analysis facts on this already-checked HIR to exercise the MIR
    // provenance path that future arena-backed owned leaves use. Both the aggregate and replacement
    // are marked arena-owned, so the old field must be left for ArenaEnd rather than DropValue.
    let main = checked
        .hir
        .fns
        .iter_mut()
        .find(|f| f.name.as_str() == "main")
        .expect("main function");
    main.drop_individual_locals.clear();
    for individual in main.drop_individual_exprs.values_mut() {
        *individual = false;
    }
    let mir = align_mir::print::program_to_string(&lower_to_mir(&checked.hir));
    assert!(
        !mir.contains("drop_value"),
        "arena-owned field replacement must not individually free its old leaf:\n{mir}"
    );
}

#[test]
fn fixed_array_option_string_field_replacement_is_rejected() {
    let cases = [
        (
            "owned-option-fixed-array-field-inline.align",
            concat!(
                "Item { detail: Option<string>, n: i64 }\n",
                "fn main() -> i32 {\n",
                "  mut items := [Item { detail: Some(\"old\".clone()), n: 1 }]\n",
                "  items[0].detail = Some(\"new\".clone())\n",
                "  return 0\n",
                "}\n",
            ),
        ),
        (
            "owned-option-fixed-array-field-bound.align",
            concat!(
                "Item { detail: Option<string>, n: i64 }\n",
                "fn main() -> i32 {\n",
                "  mut items := [Item { detail: Some(\"old\".clone()), n: 1 }]\n",
                "  value := Some(\"new\".clone())\n",
                "  items[0].detail = value\n",
                "  return 0\n",
                "}\n",
            ),
        ),
    ];
    for (name, src) in cases {
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, name, src);
        let rendered = align_driver::format_diagnostics(&sm, &checked.diags);
        assert!(
            checked.diags.has_errors(),
            "tagged fixed-array field replacement must remain rejected: {name}"
        );
        assert!(
            rendered.contains(
                "element-field assignment of Option<string> into a fixed struct array is not supported yet"
            ),
            "diagnostic must name the unsupported ownership shape in {name}:\n{rendered}"
        );
    }
}

#[test]
fn fixed_array_option_string_whole_element_replacement_is_supported() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Item { detail: Option<string>, n: i64 }\n",
        "fn main() -> i32 {\n",
        "  mut items := [Item { detail: Some(\"old\".clone()), n: 1 }]\n",
        "  value := Item { detail: Some(\"newer\".clone()), n: 7 }\n",
        "  items[0] = value\n",
        "  return items[0].n as i32\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("owned-option-fixed-array-whole-element", src)
            .status
            .code(),
        Some(7)
    );
}

#[test]
fn fixed_array_option_string_whole_element_replacement_consumes_source() {
    let src = concat!(
        "Item { detail: Option<string>, n: i64 }\n",
        "fn main() -> i32 {\n",
        "  mut items := [Item { detail: Some(\"old\".clone()), n: 1 }]\n",
        "  value := Item { detail: Some(\"newer\".clone()), n: 7 }\n",
        "  items[0] = value\n",
        "  return value.n as i32\n",
        "}\n",
    );
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "owned-option-fixed-array-whole-element-move.align", src);
    let rendered = align_driver::format_diagnostics(&sm, &checked.diags);
    assert!(
        checked.diags.has_errors(),
        "whole-element replacement must consume a Move-struct source"
    );
    assert!(
        rendered.contains("use of moved value 'value'"),
        "diagnostic must identify the consumed source:\n{rendered}"
    );
}

#[test]
fn field_self_assignment_preserves_value_and_ownership() {
    if !backend_available() {
        return;
    }
    let src = format!(
        "{DECL}\
         fn pass(detail: Option<string>) -> Option<string> = detail\n\
         fn main() -> i32 {{\n\
           mut v := Item {{ detail: Some(\"hello\".clone()), n: 7 }}\n\
           v.detail = v.detail\n\
           v.detail = {{ v.detail }}\n\
           v.detail = pass(v.detail)\n\
           s := v.detail else {{ return 90 }}\n\
           return (v.n + s.len()) as i32\n\
         }}\n"
    );
    let mir = mir_text(&src);
    assert_eq!(
        mir.matches("drop_value").count(),
        2,
        "wrapped transfers must path-locally zero then drop the old destination:\n{mir}"
    );
    assert_eq!(
        build_and_run("owned-option-field-self-assign", &src)
            .status
            .code(),
        Some(12)
    );
}

#[test]
fn field_self_assignment_preserves_existing_borrows() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "User { name: string }\n",
        "fn main() -> i32 {\n",
        "  mut user := User { name: \"hello\".clone() }\n",
        "  view: str := user.name\n",
        "  user.name = user.name\n",
        "  return view.len() as i32\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("owned-field-self-assign-borrow", src)
            .status
            .code(),
        Some(5)
    );
}

#[test]
fn conditional_field_replacement_drops_old_only_on_live_paths() {
    if !backend_available() {
        return;
    }
    let src = format!(
        "{DECL}\
         fn main() -> i32 {{\n\
           mut a := Item {{ detail: Some(\"hello\".clone()), n: 0 }}\n\
           a.detail = if true {{ a.detail }} else {{ Some(\"new\".clone()) }}\n\
           mut b := Item {{ detail: Some(\"hello\".clone()), n: 0 }}\n\
           b.detail = if false {{ b.detail }} else {{ Some(\"new\".clone()) }}\n\
           x := a.detail else {{ return 90 }}\n\
           y := b.detail else {{ return 91 }}\n\
           return (x.len() + y.len()) as i32\n\
         }}\n"
    );
    let mir = mir_text(&src);
    assert_eq!(
        mir.matches("drop_value").count(),
        2,
        "each joined replacement must drop its path-local old destination:\n{mir}"
    );
    assert_eq!(
        build_and_run("owned-option-field-conditional-replace", &src)
            .status
            .code(),
        Some(8)
    );
}

#[test]
fn match_and_loop_field_replacement_keep_path_local_ownership() {
    if !backend_available() {
        return;
    }
    let src = format!(
        "{DECL}\
         Choice {{ Reuse, Fresh }}\n\
         fn main() -> i32 {{\n\
           mut a := Item {{ detail: Some(\"hello\".clone()), n: 0 }}\n\
           a.detail = match Choice.Reuse {{\n\
             Reuse => a.detail\n\
             Fresh => Some(\"new\".clone())\n\
           }}\n\
           mut b := Item {{ detail: Some(\"hello\".clone()), n: 0 }}\n\
           b.detail = match Choice.Fresh {{\n\
             Reuse => b.detail\n\
             Fresh => Some(\"new\".clone())\n\
           }}\n\
           mut c := Item {{ detail: Some(\"hello\".clone()), n: 0 }}\n\
           c.detail = loop {{\n\
             if true {{ break c.detail }}\n\
             break Some(\"new\".clone())\n\
           }}\n\
           mut d := Item {{ detail: Some(\"hello\".clone()), n: 0 }}\n\
           d.detail = loop {{\n\
             if false {{ break d.detail }}\n\
             break Some(\"new\".clone())\n\
           }}\n\
           w := a.detail else {{ return 90 }}\n\
           x := b.detail else {{ return 91 }}\n\
           y := c.detail else {{ return 92 }}\n\
           z := d.detail else {{ return 93 }}\n\
           return (w.len() + x.len() + y.len() + z.len()) as i32\n\
         }}\n"
    );
    let mir = mir_text(&src);
    assert_eq!(
        mir.matches("drop_value").count(),
        4,
        "match and loop joins must each drop their path-local old destination:\n{mir}"
    );
    assert_eq!(
        build_and_run("owned-option-field-match-loop-replace", &src)
            .status
            .code(),
        Some(16)
    );
}

#[test]
fn if_match_and_loop_edges_keep_one_live_payload() {
    if !backend_available() {
        return;
    }
    let src = format!(
        "{DECL}\
         fn choose(some: bool) -> Item {{\n\
           v := if some {{ Item {{ detail: Some(\"edge\".clone()), n: 2 }} }} else {{ Item {{ detail: None, n: 3 }} }}\n\
           return v\n\
         }}\n\
         fn main() -> i32 {{\n\
           mut v := choose(false)\n\
           mut i := 0\n\
           loop {{\n\
             if i >= 3 {{ break }}\n\
             v = choose(i == 2)\n\
             i = i + 1\n\
           }}\n\
           n := match v.detail {{ Some(s) => s.len(), None => 90 }}\n\
           return (v.n + n) as i32\n\
         }}\n"
    );
    assert_eq!(
        build_and_run("owned-option-field-edges", &src)
            .status
            .code(),
        Some(6)
    );
}

#[test]
fn matching_an_owned_field_marks_that_field_moved() {
    let src = concat!(
        "Item { detail: Option<string>, n: i64 }\n",
        "fn main() -> i32 {\n",
        "  v := Item { detail: Some(\"owned\".clone()), n: 4 }\n",
        "  n := match v.detail { Some(s) => s.len(), None => 0 }\n",
        "  again := v.detail\n",
        "  return (n + v.n) as i32\n",
        "}\n",
    );
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "matched-owned-field-move.align", src);
    let rendered = align_driver::format_diagnostics(&sm, &checked.diags);
    assert!(
        checked.diags.has_errors(),
        "matching Some(string) must consume the field"
    );
    assert!(
        rendered.contains("use of moved field 'detail' of 'v'"),
        "diagnostic must identify the consumed field:\n{rendered}"
    );
}

#[test]
fn matching_a_block_wrapped_owned_field_marks_that_field_moved() {
    let src = concat!(
        "Item { detail: Option<string>, n: i64 }\n",
        "fn main() -> i32 {\n",
        "  v := Item { detail: Some(\"owned\".clone()), n: 4 }\n",
        "  n := match { v.detail } { Some(s) => s.len(), None => 0 }\n",
        "  again := v.detail\n",
        "  return (n + v.n) as i32\n",
        "}\n",
    );
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "matched-block-owned-field-move.align", src);
    let rendered = align_driver::format_diagnostics(&sm, &checked.diags);
    assert!(
        checked.diags.has_errors(),
        "matching a wrapped Some(string) must consume the source field"
    );
    assert!(
        rendered.contains("use of moved field 'detail' of 'v'"),
        "diagnostic must identify the wrapped consumed field:\n{rendered}"
    );
}

#[test]
fn matching_wrapped_owned_sources_tracks_local_and_conditional_moves() {
    let cases = [
        (
            "matched-block-owned-local-move.align",
            concat!(
                "fn main() -> i32 {\n",
                "  detail := Some(\"owned\".clone())\n",
                "  n := match { detail } { Some(s) => s.len(), None => 0 }\n",
                "  again := detail\n",
                "  return n as i32\n",
                "}\n",
            ),
            "use of moved value 'detail'",
        ),
        (
            "matched-conditional-owned-field-move.align",
            concat!(
                "Item { detail: Option<string>, n: i64 }\n",
                "fn no_detail() -> Option<string> = None\n",
                "fn main() -> i32 {\n",
                "  v := Item { detail: Some(\"owned\".clone()), n: 4 }\n",
                "  n := match if v.n > 0 { v.detail } else { no_detail() } { Some(s) => s.len(), None => 0 }\n",
                "  again := v.detail\n",
                "  return n as i32\n",
                "}\n",
            ),
            "use of moved field 'detail' of 'v'",
        ),
        (
            "matched-scrutinee-evaluation-move.align",
            concat!(
                "Item { detail: Option<string>, n: i64 }\n",
                "fn take(s: string) -> i64 = s.len()\n",
                "fn main() -> i32 {\n",
                "  owned := \"side effect\".clone()\n",
                "  v := Item { detail: None, n: 4 }\n",
                "  n := match { used := take(owned); v.detail } { Some(s) => { return 90 }, None => 0 }\n",
                "  again := owned\n",
                "  return (n + v.n) as i32\n",
                "}\n",
            ),
            "use of moved value 'owned'",
        ),
    ];
    for (name, src, expected) in cases {
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, name, src);
        let rendered = align_driver::format_diagnostics(&sm, &checked.diags);
        assert!(
            checked.diags.has_errors(),
            "matching a wrapped owned source must consume it: {name}"
        );
        assert!(
            rendered.contains(expected),
            "diagnostic must identify the wrapped consumed source in {name}:\n{rendered}"
        );
    }
}

#[test]
fn match_binding_uses_post_evaluation_borrow_roots() {
    let src = concat!(
        "fn take(s: string) -> i64 = s.len()\n",
        "fn main() -> i32 {\n",
        "  first := \"first\".clone()\n",
        "  second := \"second\".clone()\n",
        "  mut view: str := first\n",
        "  n := match { view = second; Some(view) } {\n",
        "    Some(s) => { used := take(second); print(s); s.len() }\n",
        "    None => 0\n",
        "  }\n",
        "  return n as i32\n",
        "}\n",
    );
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "match-post-evaluation-borrow.align", src);
    let rendered = align_driver::format_diagnostics(&sm, &checked.diags);
    assert!(
        checked.diags.has_errors(),
        "the arm binding must borrow the source selected while evaluating the scrutinee"
    );
    assert!(
        rendered.contains("use of invalidated borrow 's': its source 'second' was moved"),
        "diagnostic must name the post-evaluation owner:\n{rendered}"
    );
}

#[test]
fn nested_outer_struct_uses_the_same_recursive_plan() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Inner { detail: Option<string> }\n",
        "Outer { inner: Inner, n: i64 }\n",
        "fn main() -> i32 {\n",
        "  o := Outer { inner: Inner { detail: Some(\"nested\".clone()) }, n: 2 }\n",
        "  s := o.inner.detail else { return 90 }\n",
        "  return (o.n + s.len()) as i32\n",
        "}\n",
    );
    // Deep partial moves remain explicitly deferred in L1a.
    assert!(check_errs("owned-option-field-deep-partial", src));

    let supported = concat!(
        "Inner { detail: Option<string> }\n",
        "Outer { inner: Inner, n: i64 }\n",
        "fn size(o: Outer) -> i64 = o.n\n",
        "fn main() -> i32 {\n",
        "  o := Outer { inner: Inner { detail: Some(\"nested\".clone()) }, n: 8 }\n",
        "  return size(o) as i32\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("owned-option-field-nested", supported)
            .status
            .code(),
        Some(8)
    );
}

#[test]
fn early_try_drops_already_initialized_owned_fields() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Pair { first: string, detail: Option<string> }\n",
        "fn maybe(fail: bool) -> Result<string, Error> {\n",
        "  if fail { return Err(error(17)) }\n",
        "  return Ok(\"ok\".clone())\n",
        "}\n",
        "fn build(fail: bool) -> Result<i64, Error> {\n",
        "  p := Pair { first: \"first\".clone(), detail: Some(maybe(fail)?) }\n",
        "  return Ok(p.first.len())\n",
        "}\n",
        "fn main() -> Result<(), Error> {\n",
        "  print(build(true)?)\n",
        "  return Ok(())\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("owned-option-field-early-try", src)
            .status
            .code(),
        Some(17)
    );
}

#[test]
fn option_move_struct_field_constructs_extracts_and_drops() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Inner { name: string }\n",
        "Outer { value: Option<Inner> }\n",
        "fn main() -> i32 {\n",
        "  outer := Outer { value: Some(Inner { name: \"owned\".clone() }) }\n",
        "  inner := outer.value else { return 90 }\n",
        "  return inner.name.len() as i32\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("option-move-struct", src).status.code(),
        Some(5)
    );
}

#[test]
fn option_struct_recursively_drops_a_move_sum_field() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Inner { content: Content }\n",
        "Content { Empty, Data(array<i64>) }\n",
        "Outer { value: Option<Inner> }\n",
        "fn main() -> i32 {\n",
        "  outer := Outer { value: Some(Inner { content: Content.Data([1, 2, 3].to_array()) }) }\n",
        "  inner := outer.value else { return 90 }\n",
        "  return match inner.content { Empty => 91, Data(values) => values.len() as i32 }\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("option-enum-move-struct", src)
            .status
            .code(),
        Some(3)
    );
}

#[test]
fn retained_result_with_recursive_move_payload_is_supported() {
    for (name, src) in [
        (
            "fs-read-dir-retained-result.align",
            concat!(
                "import std.fs\n",
                "fn main() -> i32 {\n",
                "  result := fs.read_dir(\".\")\n",
                "  return 0\n",
                "}\n",
            ),
        ),
        (
            "dns-resolve-retained-result.align",
            concat!(
                "import std.net\n",
                "fn main() -> i32 {\n",
                "  result := dns.resolve(\"localhost\")\n",
                "  return 0\n",
                "}\n",
            ),
        ),
        (
            "option-string-array.align",
            concat!(
                "fn main() -> i32 {\n",
                "  value: Option<array<string>> := None\n",
                "  return 0\n",
                "}\n",
            ),
        ),
        (
            "user-result-move-enum.align",
            concat!(
                "Part { kind: str }\n",
                "Content { Text(str), Parts(array<Part>) }\n",
                "fn main() -> i32 {\n",
                "  result: Result<Content, Error> := Ok(Content.Parts([Part { kind: \"owned\" }].to_array()))\n",
                "  return 0\n",
                "}\n",
            ),
        ),
        (
            "json-result-move-enum.align",
            concat!(
                "import core.json\n",
                "Part { kind: str }\n",
                "Content { Text(str), Parts(array<Part>) }\n",
                "fn main() -> i32 {\n",
                "  result: Result<Content, Error> := json.decode(\"[]\")\n",
                "  return 0\n",
                "}\n",
            ),
        ),
        (
            "json-result-move-struct-array.align",
            concat!(
                "import core.json\n",
                "Part { kind: str }\n",
                "Content { Text(str), Parts(array<Part>) }\n",
                "Message { content: Content }\n",
                "fn main() -> i32 {\n",
                "  result: Result<array<Message>, Error> := json.decode(\"[]\")\n",
                "  return 0\n",
                "}\n",
            ),
        ),
        (
            "http-result-response-array.align",
            concat!(
                "import std.http\n",
                "fn main() -> i32 {\n",
                "  urls := [\"http://x/\"]\n",
                "  cl := http.client()\n",
                "  result := cl.get_many(urls, 1)\n",
                "  return 0\n",
                "}\n",
            ),
        ),
    ] {
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, name, src);
        assert!(
            !checked.diags.has_errors(),
            "retaining a recursive Move tagged payload must be supported in {name}:\n{}",
            align_driver::format_diagnostics(&sm, &checked.diags)
        );
    }
}

#[test]
fn recursive_move_tagged_payloads_are_supported_in_signatures() {
    for (name, src) in [
        (
            "result-move-enum-param.align",
            concat!(
                "Part { kind: str }\n",
                "Content { Text(str), Parts(array<Part>) }\n",
                "fn discard(value: Result<Content, Error>) -> i32 = 0\n",
                "fn main() -> i32 = 0\n",
            ),
        ),
        (
            "option-move-enum-param.align",
            concat!(
                "Part { kind: str }\n",
                "Content { Text(str), Parts(array<Part>) }\n",
                "fn discard(value: Option<Content>) -> i32 = 0\n",
                "fn main() -> i32 = 0\n",
            ),
        ),
        (
            "result-move-struct-array-param.align",
            concat!(
                "Part { kind: str }\n",
                "Content { Text(str), Parts(array<Part>) }\n",
                "Message { content: Content }\n",
                "fn discard(value: Result<array<Message>, Error>) -> i32 = 0\n",
                "fn main() -> i32 = 0\n",
            ),
        ),
    ] {
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, name, src);
        assert!(
            !checked.diags.has_errors(),
            "recursive tagged cleanup must be accepted at the declared type boundary:\n{}",
            align_driver::format_diagnostics(&sm, &checked.diags)
        );
    }
}

#[test]
fn immediate_try_may_consume_a_recursive_move_result() {
    let src = concat!(
        "import core.json\n",
        "Part { kind: str }\n",
        "Content { Text(str), Parts(array<Part>) }\n",
        "fn decode() -> Result<(), Error> {\n",
        "  content: Content := json.decode(\"[]\")?\n",
        "  return Ok(())\n",
        "}\n",
        "fn main() -> i32 = 0\n",
    );
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "immediate-try-move-enum.align", src);
    assert!(
        !checked.diags.has_errors(),
        "an immediate `?` owns the decoded payload without retaining its tagged Result:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
}

#[test]
fn try_cannot_propagate_an_arena_owned_shallow_move_error() {
    for (name, body) in [
        (
            "direct-arena-error.align",
            "    value: i64 := Err([1, 2].to_array())?\n",
        ),
        (
            "bound-arena-error.align",
            concat!(
                "    result: Result<i64, array<i64>> := Err([1, 2].to_array())\n",
                "    value := result?\n",
            ),
        ),
    ] {
        let src = format!(
            "fn relay() -> Result<i64, array<i64>> {{\n  arena {{\n{body}    return Ok(value)\n  }}\n}}\nfn main() -> i32 = 0\n"
        );
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, name, &src);
        let rendered = align_driver::format_diagnostics(&sm, &checked.diags);
        assert!(
            checked.diags.has_errors(),
            "an arena-owned error cannot survive the implicit return edge of `?`: {name}"
        );
        assert!(
            rendered.contains("cannot propagate an arena-owned error through `?`"),
            "diagnostic must identify the implicit escape:\n{rendered}"
        );
    }
}

#[test]
fn try_cannot_propagate_an_arena_owned_recursive_move_error() {
    let src = concat!(
        "OwnedError { Values(array<i64>) }\n",
        "fn relay() -> Result<i64, OwnedError> {\n",
        "  arena {\n",
        "    value: i64 := Err(OwnedError.Values([1, 2].to_array()))?\n",
        "    return Ok(value)\n",
        "  }\n",
        "}\n",
        "fn main() -> i32 = 0\n",
    );
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "arena-recursive-error.align", src);
    let rendered = align_driver::format_diagnostics(&sm, &checked.diags);
    assert!(
        checked.diags.has_errors(),
        "an arena-owned recursive error cannot survive the implicit return edge of `?`"
    );
    assert!(
        rendered.contains("cannot propagate an arena-owned error through `?`"),
        "diagnostic must identify the recursive implicit escape:\n{rendered}"
    );
}

#[test]
fn try_cannot_propagate_a_borrowed_error() {
    for (name, body) in [
        (
            "direct-borrowed-error.align",
            "  value: i64 := Err(view)?\n",
        ),
        (
            "bound-borrowed-error.align",
            concat!(
                "  result: Result<i64, str> := Err(view)\n",
                "  value := result?\n",
            ),
        ),
    ] {
        let src = format!(
            "fn relay() -> Result<i64, str> {{\n  storage := \"boom\".clone()\n  view: str := storage\n{body}  return Ok(value)\n}}\nfn main() -> i32 = 0\n"
        );
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, name, &src);
        let rendered = align_driver::format_diagnostics(&sm, &checked.diags);
        assert!(
            checked.diags.has_errors(),
            "a borrowed error cannot survive the implicit return edge of `?`: {name}"
        );
        assert!(
            rendered.contains("cannot return a view that borrows local storage"),
            "diagnostic must identify the dangling implicit return:\n{rendered}"
        );
    }
}

#[test]
fn try_may_propagate_a_free_standing_error_from_inside_an_arena() {
    let src = concat!(
        "fn relay() -> Result<i64, string> {\n",
        "  arena {\n",
        "    value: i64 := Err(\"boom\".clone())?\n",
        "    return Ok(value)\n",
        "  }\n",
        "}\n",
        "fn main() -> i32 = 0\n",
    );
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "free-standing-arena-error.align", src);
    assert!(
        !checked.diags.has_errors(),
        "`string.clone()` is free-standing even when called inside an arena:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
}

#[test]
fn try_propagates_a_recursive_move_error_payload() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Part { kind: str }\n",
        "Content { Text(str), Parts(array<Part>) }\n",
        "fn base() -> Result<i64, Error> = Err(error(1))\n",
        "fn own_error(e: Error) -> Content = Content.Parts([Part { kind: \"owned\" }].to_array())\n",
        "fn relay() -> Result<(), Content> {\n",
        "  value := base().map_err(own_error)?\n",
        "  return Ok(())\n",
        "}\n",
        "fn main() -> i32 = match relay() {\n",
        "  Ok(value) => 90,\n",
        "  Err(content) => match content {\n",
        "    Text(value) => 91,\n",
        "    Parts(parts) => parts.len() as i32,\n",
        "  },\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("try-move-error", src).status.code(),
        Some(1)
    );
}

#[test]
fn try_transfers_a_bound_shallow_move_error_payload() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "fn fail() -> Result<i64, string> = Err(\"boom\".clone())\n",
        "fn relay() -> Result<i64, string> {\n",
        "  result := fail()\n",
        "  value := result?\n",
        "  return Ok(value)\n",
        "}\n",
        "fn main() -> i32 = match relay() {\n",
        "  Ok(value) => value as i32,\n",
        "  Err(message) => message.len() as i32,\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("try-bound-move-error", src).status.code(),
        Some(4)
    );
}

#[test]
fn native_db_error_payloads_close_direct_tagged_edges() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "NativeError { code: Option<string>, message: string }\n",
        "DbError { Native(NativeError), Decode(string) }\n",
        "Output { text: Option<string> }\n",
        "fn run(mode: i64) -> Result<Output, DbError> {\n",
        "  if mode == 0 { return Ok(Output { text: None }) }\n",
        "  if mode == 1 { return Ok(Output { text: Some(\"ok\".clone()) }) }\n",
        "  if mode == 2 {\n",
        "    return Err(DbError.Native(NativeError { code: Some(\"7\".clone()), message: \"native\".clone() }))\n",
        "  }\n",
        "  return Err(DbError.Decode(\"decode\".clone()))\n",
        "}\n",
        "fn score(result: Result<Output, DbError>) -> i64 = match result {\n",
        "  Ok(output) => match output.text { None => 1, Some(value) => 2 },\n",
        "  Err(err) => match err { Native(value) => 3, Decode(message) => 4 },\n",
        "}\n",
        "fn main() -> i32 {\n",
        "  return (score(run(0)) + score(run(1)) + score(run(2)) + score(run(3))) as i32\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("native-db-error-shape", src).status.code(),
        Some(10)
    );
}

#[test]
fn recursive_move_results_replace_and_join_with_one_live_owner() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "DbError { Decode(string), Other }\n",
        "fn run(mode: i64) -> Result<i64, DbError> {\n",
        "  if mode == 0 { return Ok(5) }\n",
        "  if mode == 1 { return Err(DbError.Decode(\"old\".clone())) }\n",
        "  return Err(DbError.Decode(\"joined\".clone()))\n",
        "}\n",
        "fn main() -> i32 {\n",
        "  mut first := run(1)\n",
        "  first = if true { run(2) } else { run(0) }\n",
        "  mut second := run(1)\n",
        "  second = loop {\n",
        "    if true { break run(2) }\n",
        "    break run(0)\n",
        "  }\n",
        "  a := match first { Ok(value) => value, Err(err) => match err { Decode(message) => message.len(), Other => 90 } }\n",
        "  b := match second { Ok(value) => value, Err(err) => match err { Decode(message) => message.len(), Other => 91 } }\n",
        "  return (a + b) as i32\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("recursive-move-result-joins", src)
            .status
            .code(),
        Some(12)
    );
}

#[test]
fn multiple_move_payloads_construct_bind_and_drop() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "PairError { Both(string, string), One(string), Empty }\n",
        "fn main() -> i32 {\n",
        "  pair := PairError.Both(\"left\".clone(), \"right\".clone())\n",
        "  return match pair {\n",
        "    Both(left, right) => (left.len() + right.len()) as i32\n",
        "    One(value) => value.len() as i32\n",
        "    Empty => 90\n",
        "  }\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("multiple-move-payload-bind", src)
            .status
            .code(),
        Some(9)
    );
}

#[test]
fn multiple_move_payload_construction_consumes_every_source() {
    for source in ["left", "right"] {
        let src = format!(
            "PairError {{ Both(string, string), Empty }}\n\
             fn main() -> i32 {{\n\
               left := \"left\".clone()\n\
               right := \"right\".clone()\n\
               error := PairError.Both(left, right)\n\
               return {source}.len() as i32\n\
             }}\n"
        );
        let mut sm = SourceMap::new();
        let checked = check(
            &mut sm,
            &format!("multiple-move-payload-consume-{source}.align"),
            &src,
        );
        let rendered = align_driver::format_diagnostics(&sm, &checked.diags);
        assert!(checked.diags.has_errors());
        assert!(
            rendered.contains(&format!("use of moved value '{source}'")),
            "each payload source must be consumed:\n{rendered}"
        );
    }
}

#[test]
fn multiple_move_payload_construction_keeps_earlier_owner_on_early_exit() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "PairError { Both(string, string), Empty }\n",
        "fn fail() -> Result<string, string> = Err(\"later\".clone())\n",
        "fn build() -> Result<PairError, string> {\n",
        "  pair := PairError.Both(\"first\".clone(), fail()?)\n",
        "  return Ok(pair)\n",
        "}\n",
        "fn build_return() -> Result<PairError, string> {\n",
        "  pair := PairError.Both(\"first\".clone(), { return Err(\"later\".clone()) })\n",
        "  return Ok(pair)\n",
        "}\n",
        "fn score(result: Result<PairError, string>) -> i32 = match result {\n",
        "  Ok(pair) => 90\n",
        "  Err(message) => message.len() as i32\n",
        "}\n",
        "fn main() -> i32 = score(build()) + score(build_return())\n",
    );
    assert_eq!(
        build_and_run("multiple-move-payload-early-exit", src)
            .status
            .code(),
        Some(10)
    );
}

#[test]
fn multiple_move_payloads_require_one_allocation_mode() {
    if backend_available() {
        let uniform = concat!(
            "PairError { Both(array<i64>, array<i64>), Empty }\n",
            "fn main() -> i32 {\n",
            "  return arena {\n",
            "    pair := PairError.Both([1, 2].to_array(), [3, 4, 5].to_array())\n",
            "    match pair { Both(left, right) => (left.len() + right.len()) as i32, Empty => 90 }\n",
            "  }\n",
            "}\n",
        );
        assert_eq!(
            build_and_run("multiple-move-payload-arena", uniform)
                .status
                .code(),
            Some(5)
        );
    }

    let mixed = concat!(
        "PairError { Both(array<i64>, array<i64>), Empty }\n",
        "fn heap_value() -> array<i64> = [1, 2].to_array()\n",
        "fn main() -> i32 {\n",
        "  return arena {\n",
        "    pair := PairError.Both(heap_value(), [3, 4, 5].to_array())\n",
        "    match pair { Both(left, right) => (left.len() + right.len()) as i32, Empty => 90 }\n",
        "  }\n",
        "}\n",
    );
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "multiple-move-payload-mixed.align", mixed);
    let rendered = align_driver::format_diagnostics(&sm, &checked.diags);
    assert!(checked.diags.has_errors());
    assert!(
        rendered.contains("cannot mix free-standing and arena-owned"),
        "mixed ownership diagnostic must be deterministic:\n{rendered}"
    );

    let path_dependent = concat!(
        "PairError { Both(array<i64>, array<i64>), Empty }\n",
        "fn heap_value() -> array<i64> = [1, 2].to_array()\n",
        "fn run(use_arena: bool) -> i32 {\n",
        "  return arena {\n",
        "    mut selected := heap_value()\n",
        "    if use_arena { selected = [3, 4].to_array() }\n",
        "    pair := PairError.Both(selected, [5].to_array())\n",
        "    match pair { Both(left, right) => (left.len() + right.len()) as i32, Empty => 90 }\n",
        "  }\n",
        "}\n",
        "fn main() -> i32 = run(false)\n",
    );
    let mut sm = SourceMap::new();
    let checked = check(
        &mut sm,
        "multiple-move-payload-path-dependent.align",
        path_dependent,
    );
    let rendered = align_driver::format_diagnostics(&sm, &checked.diags);
    assert!(checked.diags.has_errors());
    assert!(
        rendered.contains("cannot mix free-standing and arena-owned"),
        "path-dependent ownership must fail closed:\n{rendered}"
    );
}

#[test]
fn multiple_move_payloads_drop_through_wildcard_and_or_patterns() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "PairError { Both(string, string), One(string), Empty }\n",
        "fn main() -> i32 {\n",
        "  wildcard := match PairError.Both(\"left\".clone(), \"right\".clone()) { _ => 3 }\n",
        "  grouped := match PairError.Both(\"a\".clone(), \"b\".clone()) {\n",
        "    Both | One => 4\n",
        "    Empty => 90\n",
        "  }\n",
        "  return wildcard + grouped\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("multiple-move-payload-discard", src)
            .status
            .code(),
        Some(7)
    );
}

#[test]
fn generic_sum_allows_multiple_move_payloads_after_substitution() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Pair<T> { Both(T, T), Empty }\n",
        "fn main() -> i32 {\n",
        "  pair := Pair.Both(\"left\".clone(), \"right\".clone())\n",
        "  return match pair { Both(left, right) => (left.len() + right.len()) as i32, Empty => 90 }\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("generic-multiple-move-payload", src)
            .status
            .code(),
        Some(9)
    );
}

#[test]
fn else_drops_a_recursive_move_error_before_fallback() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "NativeError { code: Option<string>, message: string }\n",
        "DbError { Native(NativeError), Decode(string) }\n",
        "fn fail() -> Result<i64, DbError> = Err(DbError.Native(NativeError {\n",
        "  code: Some(\"7\".clone()),\n",
        "  message: \"native\".clone(),\n",
        "}))\n",
        "fn main() -> i32 {\n",
        "  value := fail() else { return 7 }\n",
        "  return value as i32\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("else-drop-recursive-error", src)
            .status
            .code(),
        Some(7)
    );
}

#[test]
fn map_err_transfers_a_recursive_move_error() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "DbError { Decode(string), Other }\n",
        "fn fail() -> Result<i64, string> = Err(\"decode\".clone())\n",
        "fn wrap(message: string) -> DbError = DbError.Decode(message)\n",
        "fn main() -> i32 = match fail().map_err(wrap) {\n",
        "  Ok(value) => 90,\n",
        "  Err(err) => match err { Decode(message) => message.len() as i32, Other => 91 },\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("map-err-recursive-error", src)
            .status
            .code(),
        Some(6)
    );
}

#[test]
fn recursive_inline_sum_layouts_are_rejected() {
    for (name, src) in [
        (
            "direct-recursive-sum.align",
            "Cycle { Again(Cycle), End }\nfn main() -> i32 = 0\n",
        ),
        (
            "mutual-recursive-sum.align",
            "Left { RightValue(Right) }\nRight { LeftValue(Left) }\nfn main() -> i32 = 0\n",
        ),
        (
            "optional-recursive-sum-field.align",
            "Node { next: Option<Link> }\nLink { NodeValue(Node), End }\nfn main() -> i32 = 0\n",
        ),
        (
            "nested-tagged-recursive-struct-field.align",
            "Node { next: Option<Result<Node, bool>> }\nfn main() -> i32 = 0\n",
        ),
        (
            "nested-tagged-recursive-sum-field.align",
            "Node { next: Option<Result<Link, bool>> }\nLink { NodeValue(Node), End }\nfn main() -> i32 = 0\n",
        ),
    ] {
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, name, src);
        let rendered = align_driver::format_diagnostics(&sm, &checked.diags);
        assert!(
            checked.diags.has_errors(),
            "inline recursive tagged layout must be rejected: {name}"
        );
        assert!(
            rendered.contains("recursive"),
            "diagnostic must identify the recursive layout in {name}:\n{rendered}"
        );
    }
}

#[test]
fn nested_tagged_payload_executes_exact_pkg_db_shape() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Output { text: string, note: Option<string> }\n",
        "NativeError { code: Option<string>, message: string }\n",
        "DbError { Native(NativeError), Decode(string) }\n",
        "fn run(mode: i32) -> Result<Option<Output>, DbError> {\n",
        "  if mode == 0 { return Ok(None) }\n",
        "  if mode == 1 {\n",
        "    return Ok(Some(Output { text: \"row\".clone(), note: Some(\"note\".clone()) }))\n",
        "  }\n",
        "  if mode == 2 { return Err(DbError.Decode(\"decode\".clone())) }\n",
        "  return Err(DbError.Native(NativeError {\n",
        "    code: Some(\"7\".clone()),\n",
        "    message: \"native\".clone(),\n",
        "  }))\n",
        "}\n",
        "fn score(result: Result<Option<Output>, DbError>) -> i32 = match result {\n",
        "  Ok(value) => match value {\n",
        "    Some(output) => output.text.len() as i32 + match output.note {\n",
        "      Some(note) => note.len() as i32,\n",
        "      None => 0,\n",
        "    },\n",
        "    None => 2,\n",
        "  },\n",
        "  Err(error) => match error {\n",
        "    Native(value) => value.message.len() as i32 + match value.code {\n",
        "      Some(code) => code.len() as i32,\n",
        "      None => 0,\n",
        "    },\n",
        "    Decode(message) => message.len() as i32,\n",
        "  },\n",
        "}\n",
        "fn main() -> i32 = score(run(0)) + score(run(1)) + score(run(2)) + score(run(3))\n",
    );
    let ir = emit_llvm(src);
    assert!(
        ir.contains("%align.tagged."),
        "nested Option/Result payloads must use identified tagged LLVM types:\n{ir}"
    );
    assert!(
        ir.contains("%align.tagged.0 = type { i8, { [0 x { %Output }], [5 x <8 x i8>] } }")
            && ir.contains("dropoptissome"),
        "nested layout and recursive Option Drop must preserve their tags:\n{ir}"
    );
    assert_eq!(
        build_and_run("nested-tagged-payload", src).status.code(),
        Some(22)
    );
}

#[test]
fn nested_pkg_db_shape_preserves_transfer_and_replacement_rules() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Output { text: string, note: Option<string> }\n",
        "DbError { Decode(string) }\n",
        "fn run(mode: i32) -> Result<Option<Output>, DbError> {\n",
        "  if mode == 0 { return Ok(None) }\n",
        "  if mode == 1 {\n",
        "    return Ok(Some(Output { text: \"row\".clone(), note: Some(\"note\".clone()) }))\n",
        "  }\n",
        "  return Err(DbError.Decode(\"decode\".clone()))\n",
        "}\n",
        "fn score(result: Result<Option<Output>, DbError>) -> i32 = match result {\n",
        "  Ok(value) => match value {\n",
        "    Some(output) => output.text.len() as i32 + match output.note {\n",
        "      Some(note) => note.len() as i32,\n",
        "      None => 0,\n",
        "    },\n",
        "    None => 2,\n",
        "  },\n",
        "  Err(error) => match error { Decode(message) => message.len() as i32 },\n",
        "}\n",
        "fn relay(mode: i32) -> Result<Option<Output>, DbError> {\n",
        "  value := run(mode)?\n",
        "  return Ok(value)\n",
        "}\n",
        "fn discard_error(mode: i32) -> i32 {\n",
        "  value := run(mode) else { return 3 }\n",
        "  return score(Ok(value))\n",
        "}\n",
        "fn source_error() -> Result<Option<Output>, string> = Err(\"decode\".clone())\n",
        "fn wrap_error(message: string) -> DbError = DbError.Decode(message)\n",
        "fn replace() -> i32 {\n",
        "  mut result: Result<Option<Output>, DbError> := run(1)\n",
        "  result = run(0)\n",
        "  result = run(2)\n",
        "  result = run(1)\n",
        "  return score(result)\n",
        "}\n",
        "fn main() -> i32 = score(relay(1)) + score(relay(2))\n",
        "  + discard_error(2) + discard_error(0)\n",
        "  + score(source_error().map_err(wrap_error)) + replace()\n",
    );
    let mir = mir_text(src);
    assert!(
        mir.matches("    drop _0\n").count() >= 3 && mir.contains("    drop _6\n"),
        "nested replacement and discarded error paths must retain recursive cleanup:\n{mir}"
    );
    assert_eq!(
        build_and_run("nested-pkg-db-transfer-and-replacement", src)
            .status
            .code(),
        Some(31)
    );
}

#[test]
fn nested_tagged_struct_fields_and_sum_payloads_use_recursive_ownership() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Holder { value: Result<Option<string>, string> }\n",
        "Nested { value: Option<Result<string, string>> }\n",
        "Wrapped { Value(Option<Result<string, string>>), Empty }\n",
        "fn main() -> i32 {\n",
        "  holder := Holder { value: Ok(Some(\"a\".clone())) }\n",
        "  nested := Nested { value: Some(Err(\"bb\".clone())) }\n",
        "  wrapped := Wrapped.Value(Some(Ok(\"ccc\".clone())))\n",
        "  a := match holder.value {\n",
        "    Ok(value) => match value { Some(text) => text.len(), None => 90 },\n",
        "    Err(message) => 91,\n",
        "  }\n",
        "  b := match nested.value {\n",
        "    Some(value) => match value { Ok(text) => 92, Err(message) => message.len() },\n",
        "    None => 93,\n",
        "  }\n",
        "  c := match wrapped {\n",
        "    Value(value) => match value {\n",
        "      Some(result) => match result { Ok(text) => text.len(), Err(message) => 94 },\n",
        "      None => 95,\n",
        "    },\n",
        "    Empty => 96,\n",
        "  }\n",
        "  return (a + b + c) as i32\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("nested-tagged-fields-and-sum-payloads", src)
            .status
            .code(),
        Some(6)
    );
}

#[test]
fn ignored_inner_tagged_binding_still_runs_recursive_drop() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "fn main() -> i32 {\n",
        "  value: Option<Result<string, string>> := Some(Ok(\"owned\".clone()))\n",
        "  return match value { Some(inner) => 7, None => 90 }\n",
        "}\n",
    );
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "nested-tagged-ignored-inner.align", src);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let program = lower_to_mir(&checked.hir);
    let main = program
        .fns
        .iter()
        .find(|function| function.name.as_str() == "main")
        .expect("main MIR");
    let inner_slot = main
        .slots
        .iter()
        .position(|ty| matches!(ty, align_sema::Ty::Result(..)))
        .expect("inner Result binding") as u32;
    assert!(
        main.blocks.iter().flat_map(|block| &block.stmts).any(
            |stmt| matches!(stmt, align_mir::Stmt::Drop(slot) if *slot == inner_slot)
        ),
        "the ignored inner Result binding must retain path-local cleanup:\n{}",
        align_mir::print::function_to_string(main)
    );
    let ir = emit_llvm(src);
    assert!(
        ir.contains("drop.result.ok"),
        "the ignored inner Result binding must recursively drop its active owned arm:\n{ir}"
    );
    assert_eq!(
        build_and_run("nested-tagged-ignored-inner", src)
            .status
            .code(),
        Some(7)
    );
}

#[test]
fn generic_nested_tagged_results_reintern_each_concrete_shape() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Output { text: string, note: Option<string> }\n",
        "fn wrap<T>(value: T) -> Result<Option<T>, string> = Ok(Some(value))\n",
        "fn main() -> i32 {\n",
        "  number: Result<Option<i64>, string> := wrap(5)\n",
        "  output: Result<Option<Output>, string> := wrap(Output {\n",
        "    text: \"row\".clone(),\n",
        "    note: Some(\"note\".clone()),\n",
        "  })\n",
        "  a := match number { Ok(value) => value else 90, Err(message) => 91 }\n",
        "  b := match output {\n",
        "    Ok(value) => match value {\n",
        "      Some(row) => row.text.len() + match row.note { Some(note) => note.len(), None => 0 },\n",
        "      None => 92,\n",
        "    },\n",
        "    Err(message) => 93,\n",
        "  }\n",
        "  return (a + b) as i32\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("generic-nested-tagged-results", src)
            .status
            .code(),
        Some(12)
    );
}

#[test]
fn nested_tagged_mismatch_diagnostics_render_structural_types() {
    let src = concat!(
        "fn take(value: Result<Option<i64>, bool>) -> i32 = 0\n",
        "fn main() -> i32 {\n",
        "  value: Result<Option<bool>, bool> := Ok(Some(true))\n",
        "  return take(value)\n",
        "}\n",
    );
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "nested-tagged-mismatch.align", src);
    let rendered = align_driver::format_diagnostics(&sm, &checked.diags);
    assert!(checked.diags.has_errors(), "mismatched nested types must fail");
    assert!(
        rendered.contains("Result<Option<i64>, bool>")
            && rendered.contains("Result<Option<bool>, bool>"),
        "diagnostics must render complete structural nested types:\n{rendered}"
    );
    assert!(
        !rendered.contains("nested tagged type") && !rendered.contains("tagged#"),
        "diagnostics must not expose compiler-internal tagged identities:\n{rendered}"
    );
}

#[test]
fn generic_struct_and_sum_substitute_nested_tagged_payloads() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Holder<T> { value: Option<Result<T, string>> }\n",
        "Envelope<T> { Value(Option<Result<T, string>>), Empty }\n",
        "fn main() -> i32 {\n",
        "  holder_value: Option<Result<i64, string>> := Some(Ok(7))\n",
        "  envelope_value: Option<Result<i64, string>> := Some(Ok(5))\n",
        "  holder := Holder { value: holder_value }\n",
        "  envelope := Envelope.Value(envelope_value)\n",
        "  a := match holder.value {\n",
        "    Some(result) => match result { Ok(value) => value, Err(message) => 90 },\n",
        "    None => 91,\n",
        "  }\n",
        "  b := match envelope {\n",
        "    Value(value) => match value {\n",
        "      Some(result) => match result { Ok(number) => number, Err(message) => 92 },\n",
        "      None => 93,\n",
        "    },\n",
        "    Empty => 94,\n",
        "  }\n",
        "  return (a + b) as i32\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("generic-nested-tagged-aggregates", src)
            .status
            .code(),
        Some(12)
    );
}

#[test]
fn generic_function_and_sum_accept_tagged_type_arguments() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Envelope<T> { Value(Option<Result<T, string>>), Empty }\n",
        "fn wrap<T>(value: T) -> Result<Option<T>, string> = Ok(Some(value))\n",
        "fn main() -> i32 {\n",
        "  first: Option<i64> := Some(7)\n",
        "  wrapped: Result<Option<Option<i64>>, string> := wrap(first)\n",
        "  payload: Option<Result<Option<i64>, string>> := Some(Ok(Some(5)))\n",
        "  envelope := Envelope.Value(payload)\n",
        "  a := match wrapped {\n",
        "    Ok(outer) => match outer {\n",
        "      Some(inner) => match inner { Some(value) => value, None => 90 },\n",
        "      None => 91,\n",
        "    },\n",
        "    Err(message) => 92,\n",
        "  }\n",
        "  b := match envelope {\n",
        "    Value(outer) => match outer {\n",
        "      Some(result) => match result {\n",
        "        Ok(inner) => match inner { Some(value) => value, None => 93 },\n",
        "        Err(message) => 94,\n",
        "      },\n",
        "      None => 95,\n",
        "    },\n",
        "    Empty => 96,\n",
        "  }\n",
        "  return (a + b) as i32\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("generic-tagged-type-arguments", src)
            .status
            .code(),
        Some(12)
    );
}

#[test]
fn nested_tagged_table_changes_codegen_identity() {
    let src = concat!(
        "fn nested() -> Result<Option<i64>, bool> = Ok(Some(1))\n",
        "fn main() -> i32 = 0\n",
    );
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "nested-tagged-codegen-hash.align", src);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let program = lower_to_mir(&checked.hir);
    let mut changed = program.clone();
    changed.tagged_types[0] =
        align_sema::hir::TaggedType::Option(align_sema::Scalar::Bool);
    assert_ne!(
        align_interface::codegen_impl_hash(&program),
        align_interface::codegen_impl_hash(&changed),
        "the complete canonical tagged table must participate in object-cache identity"
    );
}

#[test]
fn nested_tagged_values_fail_closed_at_unsupported_boundaries() {
    let cases = [
        (
            "nested-tagged-ffi.align",
            concat!(
                "extern \"C\" fn foreign(value: Option<Result<i64, bool>>) -> i64\n",
                "fn main() -> i32 = 0\n",
            ),
            "FFI",
        ),
        (
            "nested-tagged-box.align",
            "fn take(value: box<Option<Result<i64, bool>>>) -> i32 = 0\nfn main() -> i32 = 0\n",
            "box payload",
        ),
        (
            "nested-tagged-array.align",
            concat!(
                "fn make() -> Option<Result<i64, bool>> = Some(Ok(1))\n",
                "fn main() -> i32 {\n",
                "  values := [make()]\n",
                "  return 0\n",
                "}\n",
            ),
            "array",
        ),
        (
            "nested-tagged-print.align",
            concat!(
                "fn make() -> Option<Result<i64, bool>> = Some(Ok(1))\n",
                "fn main() -> i32 {\n",
                "  print(make())\n",
                "  return 0\n",
                "}\n",
            ),
            "print",
        ),
        (
            "nested-tagged-hash.align",
            concat!(
                "fn make() -> Option<Result<i64, bool>> = Some(Ok(1))\n",
                "fn main() -> i32 {\n",
                "  value := hash64(make())\n",
                "  return 0\n",
                "}\n",
            ),
            "hash64",
        ),
        (
            "nested-tagged-json.align",
            concat!(
                "import core.json\n",
                "Holder { value: Option<Result<i64, bool>> }\n",
                "fn main() -> i32 {\n",
                "  holder := Holder { value: Some(Ok(1)) }\n",
                "  encoded := (json.encode(holder) else { return 1 })\n",
                "  return encoded.len() as i32\n",
                "}\n",
            ),
            "json",
        ),
    ];
    for (name, src, expected) in cases {
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, name, src);
        let rendered = align_driver::format_diagnostics(&sm, &checked.diags);
        assert!(
            checked.diags.has_errors(),
            "{name} must reject a nested tagged value at this unsupported boundary"
        );
        assert!(
            rendered.to_ascii_lowercase().contains(&expected.to_ascii_lowercase()),
            "{name} diagnostic must name the rejected boundary:\n{rendered}"
        );
    }
}

#[test]
fn nested_tagged_public_surface_matches_whole_and_per_unit_builds() {
    if !backend_available() {
        return;
    }
    let producer = concat!(
        "module query\n",
        "pub Output { text: string, note: Option<string> }\n",
        "pub DbError { Decode(string) }\n",
        "pub fn run(mode: i32) -> Result<Option<Output>, DbError> {\n",
        "  if mode == 0 { return Ok(None) }\n",
        "  if mode == 1 {\n",
        "    return Ok(Some(Output { text: \"row\".clone(), note: Some(\"note\".clone()) }))\n",
        "  }\n",
        "  return Err(DbError.Decode(\"decode\".clone()))\n",
        "}\n",
    );
    let consumer = concat!(
        "module main\n",
        "import query\n",
        "// This private shape exists only in the consumer unit and perturbs its local tagged table.\n",
        "fn unrelated() -> Option<Result<i64, bool>> = Some(Ok(1))\n",
        "fn score(result: Result<Option<query.Output>, query.DbError>) -> i32 = match result {\n",
        "  Ok(value) => match value {\n",
        "    Some(output) => output.text.len() as i32 + match output.note {\n",
        "      Some(note) => note.len() as i32,\n",
        "      None => 0,\n",
        "    },\n",
        "    None => 2,\n",
        "  },\n",
        "  Err(error) => match error { Decode(message) => message.len() as i32 },\n",
        "}\n",
        "fn main() -> i32 = score(query.run(0)) + score(query.run(1)) + score(query.run(2)) + match unrelated() {\n",
        "  Some(value) => match value { Ok(n) => n as i32, Err(flag) => 90 },\n",
        "  None => 91,\n",
        "}\n",
    );
    let files = [("query.align", producer), ("main.align", consumer)];
    assert_eq!(
        build_and_run_multi("nested-tagged-whole", &files, "main.align")
            .status
            .code(),
        Some(16)
    );
    assert_eq!(
        build_per_unit_multi("nested-tagged-per-unit", &files, "main.align")
            .link_and_run()
            .status
            .code(),
        Some(16)
    );
}

#[test]
fn recursive_move_payloads_match_whole_program_and_per_unit_builds() {
    if !backend_available() {
        return;
    }
    let types = concat!(
        "module types\n",
        "pub NativeError { code: Option<string>, message: string }\n",
        "pub DbError { Native(NativeError), Decode(string) }\n",
        "pub PairError { Both(string, string), Empty }\n",
        "pub fn fail(native: bool) -> Result<i64, DbError> {\n",
        "  if native {\n",
        "    return Err(DbError.Native(NativeError { code: Some(\"7\".clone()), message: \"native\".clone() }))\n",
        "  }\n",
        "  return Err(DbError.Decode(\"decode\".clone()))\n",
        "}\n",
        "pub fn pair_error() -> PairError = PairError.Both(\"left\".clone(), \"right\".clone())\n",
    );
    let main = concat!(
        "module main\n",
        "import types\n",
        "fn score(result: Result<i64, types.DbError>) -> i64 = match result {\n",
        "  Ok(value) => 90,\n",
        "  Err(err) => match err { Native(value) => 3, Decode(message) => 4 },\n",
        "}\n",
        "fn pair_score(error: types.PairError) -> i64 = match error {\n",
        "  Both(left, right) => left.len() + right.len(),\n",
        "  Empty => 90,\n",
        "}\n",
        "fn main() -> i32 = (score(types.fail(true)) + score(types.fail(false)) + pair_score(types.pair_error())) as i32\n",
    );
    let files = [("types.align", types), ("main.align", main)];
    let whole = build_and_run_multi("owned-tagged-whole", &files, "main.align");
    assert_eq!(whole.status.code(), Some(16));
    let per_unit = build_per_unit_multi("owned-tagged-per-unit", &files, "main.align");
    assert_eq!(per_unit.link_and_run().status.code(), Some(16));
}

#[test]
fn generic_sum_recomputes_recursive_move_plan_after_substitution() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Inner { name: string }\n",
        "Maybe<T> { Value(T), Empty }\n",
        "fn main() -> i32 {\n",
        "  value := Maybe.Value(Inner { name: \"owned\".clone() })\n",
        "  return match value { Value(inner) => inner.name.len() as i32, Empty => 90 }\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("generic-recursive-move-plan", src)
            .status
            .code(),
        Some(5)
    );
}

#[test]
fn direct_move_payload_construction_consumes_its_source() {
    let src = concat!(
        "NativeError { code: Option<string>, message: string }\n",
        "DbError { Native(NativeError), Decode(string) }\n",
        "fn main() -> i32 {\n",
        "  native := NativeError { code: Some(\"7\".clone()), message: \"native\".clone() }\n",
        "  err := DbError.Native(native)\n",
        "  return native.message.len() as i32\n",
        "}\n",
    );
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "direct-move-payload-source.align", src);
    let rendered = align_driver::format_diagnostics(&sm, &checked.diags);
    assert!(checked.diags.has_errors(), "sum construction must consume a Move struct source");
    assert!(
        rendered.contains("use of moved value 'native'"),
        "diagnostic must name the consumed payload source:\n{rendered}"
    );
}

#[test]
fn recursive_tagged_drop_reaches_an_opaque_move_handle_leaf() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "import std.http\n",
        "Payload { Response(response_builder), Empty }\n",
        "fn main() -> i32 {\n",
        "  value := Some(Payload.Response(http.response(204)))\n",
        "  return 0\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("recursive-tagged-handle-leaf", src)
            .status
            .code(),
        Some(0)
    );
}

#[test]
fn move_sum_payload_may_contain_another_move_sum() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Outer { InnerValue(Inner), Other }\n",
        "Inner { Data(string), Empty }\n",
        "fn main() -> i32 {\n",
        "  outer := Outer.InnerValue(Inner.Data(\"owned\".clone()))\n",
        "  return match outer {\n",
        "    InnerValue(inner) => match inner { Data(value) => value.len() as i32, Empty => 90 }\n",
        "    Other => 91\n",
        "  }\n",
        "}\n",
    );
    assert_eq!(
        build_and_run("nested-move-sum-payload", src)
            .status
            .code(),
        Some(5)
    );
}

#[test]
fn llvm_drop_has_a_tag_guard_and_none_constructs_without_allocation() {
    let src = concat!(
        "Item { detail: Option<string> }\n",
        "fn none() -> Item = Item { detail: None }\n",
        "fn main() -> i32 {\n",
        "  x := none()\n",
        "  return 0\n",
        "}\n",
    );
    let ir = emit_llvm(src);
    assert!(
        ir.contains("dropoptissome"),
        "Drop must test the Option tag:\n{ir}"
    );
    let none_body = function_body(&ir, &encoded_symbol("none"));
    assert!(
        !none_body.contains("@align_rt_alloc") && !none_body.contains("@malloc"),
        "the None constructor must not allocate:\n{none_body}"
    );
}

/// The encoded, collision-free LLVM symbol for a program function (mirrors `symbol_name`'s
/// non-export path). Duplicated from `export_roots.rs`: each integration test file is its own
/// crate.
fn encoded_symbol(name: &str) -> String {
    let hex = name.as_bytes().iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    format!("align_fn${}${hex}", name.len())
}

/// The IR text of the `define` for `sym`, from its `define` line through its closing brace.
/// Anchoring on the actual symbol (rather than e.g. the first `internal` function) matters because
/// a module can have more than one `internal` definition. Panics if `sym` has no definition.
fn function_body<'a>(ir: &'a str, sym: &str) -> &'a str {
    let bare = format!("@{sym}(");
    let quoted = format!("@\"{sym}\"(");
    let start = ir
        .match_indices("\ndefine ")
        .map(|(at, _)| at + 1)
        .find(|&at| ir[at..].lines().next().is_some_and(|line| line.contains(&bare) || line.contains(&quoted)))
        .unwrap_or_else(|| panic!("no `{sym}` define in the IR:\n{ir}"));
    let rest = &ir[start..];
    let end = rest
        .find("\n}")
        .unwrap_or_else(|| panic!("`{sym}`'s definition is not terminated in the IR:\n{rest}"))
        + 2;
    &rest[..end]
}

/// One Align tagged type must reach exactly one LLVM type, whichever MIR spelling names it.
///
/// `Ty::Tagged(id)` (a tagged value used as another tagged value's payload) always lowered to the
/// identified `%align.tagged.{id}` struct, while `Ty::Option`/`Ty::Result` (the same value as a
/// local, parameter, or return) lowered to a fresh anonymous literal struct. Sema unifies the two
/// spellings, so a value crossed between them and `insertvalue`/`ret` mixed `{ i8, i64 }` with
/// `%align.tagged.0` — invalid IR that shipped in #670 and only surfaced when #730 made `--rt-lto`
/// (the pipeline's one verifier at the time) the default. A shape whose body a table entry already
/// predeclares is now that identified struct everywhere, which is what the literal-free IR below
/// asserts.
#[test]
fn one_tagged_type_lowers_to_one_llvm_type_across_spellings() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Item { slot: Option<i64> }\n",
        "Wrap { Value(Option<i64>), Empty }\n",
        "fn pick(k: i32) -> Result<Option<i64>, Error> {\n",
        "  if k == 0 { return Ok(None) }\n",
        "  inner: Option<i64> := Some(k as i64)\n",
        "  return Ok(inner)\n",
        "}\n",
        "fn relay(k: i32) -> Result<Option<i64>, Error> {\n",
        "  value := pick(k)?\n",
        "  return Ok(value)\n",
        "}\n",
        "fn fallback(k: i32) -> i64 {\n",
        "  value := pick(k) else { return 90 }\n",
        "  return match value { Some(n) => n, None => 7 }\n",
        "}\n",
        "fn source() -> Result<Option<i64>, string> = Ok(Some(5))\n",
        "fn wrap_error(message: string) -> Error = Error.Invalid\n",
        "fn depth(k: i32) -> Option<Option<i64>> {\n",
        "  if k == 0 { return None }\n",
        "  inner: Option<i64> := Some(k as i64)\n",
        "  return Some(inner)\n",
        "}\n",
        "fn score(value: Option<i64>) -> i64 = match value { Some(n) => n, None => 0 }\n",
        "fn main() -> i32 {\n",
        "  a := match relay(3) { Ok(value) => score(value), Err(e) => 90 }\n",
        "  b := fallback(2)\n",
        "  c := match source().map_err(wrap_error) { Ok(value) => score(value), Err(e) => 91 }\n",
        "  item := Item { slot: Some(4) }\n",
        "  d := score(item.slot)\n",
        "  wrapped := Wrap.Value(Some(6))\n",
        "  e := match wrapped { Value(value) => score(value), Empty => 92 }\n",
        "  f := match depth(1) { Some(value) => score(value), None => 93 }\n",
        "  return (a + b + c + d + e + f) as i32\n",
        "}\n",
    );
    let ir = emit_llvm(src);
    assert!(
        ir.contains("%align.tagged.0 = type { i8, { [0 x { i64 }], [1 x i64] } }"),
        "the interned `Option<i64>` must be an identified struct:\n{ir}"
    );
    // `Option<i64>` reaches every spelling here — an `Ok`/`Some` payload, a local, a parameter, a
    // return, a struct field, a sum-type payload, and the value carried through `?`, `else`,
    // `map_err`, and `match`. Its literal spelling must therefore appear exactly once in the whole
    // module: in the type definition asserted above, and nowhere as an operand or slot type.
    assert_eq!(
        ir.matches("{ i8, { [0 x { i64 }], [1 x i64] } }").count(),
        1,
        "an interned tagged shape must never also appear as a literal struct:\n{ir}"
    );
    assert_eq!(
        build_and_run("one-tagged-type-one-llvm-type", src)
            .status
            .code(),
        Some(21)
    );
}

/// The tagged table is keyed on MIR type ids, which are finer than LLVM type identity: two
/// origin-specific generic instances keep distinct `Ty::Struct` ids (so effect analysis stays
/// precise) while sharing one `source_name` and therefore one LLVM struct. Sema's
/// `source_ty_matches` unifies them, so `Option<Holder@pure>` and `Option<Holder@impure>` are one
/// Align type whose values cross freely — they must not get one identified struct each.
#[test]
fn origin_specific_generic_instances_share_one_tagged_llvm_type() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Holder<T> { f: T }\n",
        "fn pure_one(x: i64) -> i64 = x + 1\n",
        "fn loud_one(x: i64) -> i64 {\n",
        "  print(x)\n",
        "  return x + 2\n",
        "}\n",
        "fn pick(k: i32) -> Result<Option<Holder<fn(i64) -> i64>>, Error> {\n",
        "  if k == 0 { return Ok(Some(Holder { f: pure_one })) }\n",
        "  if k == 1 { return Ok(Some(Holder { f: loud_one })) }\n",
        "  return Ok(None)\n",
        "}\n",
        "fn apply(k: i32) -> i64 = match pick(k) {\n",
        "  Ok(value) => match value { Some(h) => h.f(10), None => 3 },\n",
        "  Err(e) => 90,\n",
        "}\n",
        "fn main() -> i32 = (apply(0) + apply(1) + apply(2)) as i32\n",
    );
    let ir = emit_llvm(src);
    // Three table entries (`Ok(Some(pure))`, `Ok(Some(loud))`, and the signature's own) name one
    // source-visible `Option<Holder<fn(i64) -> i64>>`, so the module must define one identified
    // struct for them, not one per entry.
    let defined: Vec<&str> = ir
        .lines()
        .filter(|line| line.starts_with("%align.tagged."))
        .collect();
    assert_eq!(
        defined.len(),
        1,
        "every instance of one source-visible tagged type must share an identified struct, got \
         {defined:?}:\n{ir}"
    );
    let run = build_and_run("generic-instances-one-tagged-type", src);
    assert_eq!(run.status.code(), Some(26));
    assert_eq!(String::from_utf8_lossy(&run.stdout), "10\n");
}

fn assert_owned_return_execution(executable: &std::path::Path, label: &str, expected: i32, stdout_expected: &str) {
    struct ChildGuard {
        child: Option<std::process::Child>,
        deadline: std::time::Instant,
    }
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            if let Some(child) = self.child.as_mut() {
                let mut killed = false;
                while std::time::Instant::now() < self.deadline {
                    if !killed {
                        match child.kill() {
                            Ok(()) => killed = true,
                            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                            Err(_) => killed = true,
                        }
                    }
                    match child.try_wait() {
                        Ok(Some(_)) => break,
                        Ok(None) => std::thread::sleep(std::time::Duration::from_millis(1)),
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
            }
        }
    }
    let output = align_driver::ArtifactStage::temp("origin-return-output").unwrap();
    let stdout = output.path().join("stdout");
    let stderr = output.path().join("stderr");
    let child = std::process::Command::new(executable)
        .stdout(std::fs::File::create(&stdout).unwrap())
        .stderr(std::fs::File::create(&stderr).unwrap())
        .spawn().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut child = ChildGuard { child: Some(child), deadline };
    // Reserve cleanup inside the same post-spawn budget; the fixture has no subprocesses.
    let execution_deadline = deadline - std::time::Duration::from_secs(5);
    let status = loop {
        assert!(std::time::Instant::now() < execution_deadline, "{label}: execution deadline");
        for path in [&stdout, &stderr] {
            assert!(std::fs::metadata(path).unwrap().len() <= 4096, "{label}: unexpected output volume");
        }
        match child.child.as_mut().unwrap().try_wait() {
            Ok(Some(status)) => { child.child.take(); break status; }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(10)),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => panic!("{label}: child wait: {error}"),
        }
    };
    for path in [&stdout, &stderr] {
        assert!(std::fs::metadata(path).unwrap().len() <= 4096, "{label}: final output volume");
    }
    assert_eq!(status.code(), Some(expected), "{label}: {}", std::fs::read_to_string(stderr).unwrap());
    assert_eq!(std::fs::read_to_string(stdout).unwrap(), stdout_expected, "{label}");
}

/// Canonical source identity survives origin-specific construction across imported returns.
#[test]
fn origin_specific_return_types_preserve_imported_copy_and_owned_values() {
    if !backend_available() {
        return;
    }
    for owned in [false, true] {
        for tagged in [false, true] {
            let field = if owned { ", note: string" } else { "" };
            let initializer = if owned { ", note: \"kept\".clone()" } else { "" };
            let value = if owned { "h.f(10) + h.note.len()" } else { "h.f(10)" };
            let holder = "Holder<fn(i64) -> i64>";
            let result = if tagged { format!("Result<Option<{holder}>, Error>") } else { holder.to_owned() };
            let wrap = |name: &str| {
                let record = format!("Holder {{ f: {name}{initializer} }}");
                if tagged { format!("Ok(Some({record}))") } else { record }
            };
            let tail = if tagged { "return Ok(None)".to_owned() } else { format!("return {}", wrap("loud_one")) };
            let factory = format!(
                "module factory\npub Holder<T> {{ f: T{field} }}\n\
                 fn pure_one(x: i64) -> i64 = x + 1\n\
                 fn loud_one(x: i64) -> i64 {{ print(x); return x + 2 }}\n\
                 pub fn pick(k: i32) -> {result} {{\n\
                 if k == 0 {{ return {} }}\n\
                 if k == 1 {{ return {} }}\n{tail}\n}}\n",
                wrap("pure_one"), wrap("loud_one"),
            );
            let apply = if tagged {
                format!("match factory.pick(k) {{ Ok(v) => match v {{ Some(h) => {value}, None => 3 }}, Err(e) => 90 }}")
            } else {
                format!("{{ h := factory.pick(k); {value} }}")
            };
            let absent = if tagged { " + apply(2)" } else { "" };
            let entry = format!("import factory\nfn apply(k: i32) -> i64 = {apply}\nfn main() -> i32 = (apply(0) + apply(1){absent}) as i32\n");
            let files = [("factory.align", factory.as_str()), ("main.align", entry.as_str())];
            let label = format!("origin-return-{owned}-{tagged}");
            let expected = 23 + if owned { 8 } else { 0 } + if tagged { 3 } else { 0 };
            let whole = build_exe_multi(&label, &files, "main.align");
            assert_owned_return_execution(&whole.exe, &format!("{label}/whole"), expected, "10\n");
            let per_unit = build_per_unit_multi(&label, &files, "main.align");
            let objects = per_unit.emit_objects(false);
            let object_refs: Vec<_> = objects.iter().map(|object| object.as_path()).collect();
            let executable = per_unit.dir.join("origin-return-program");
            align_driver::link_objects(&align_driver::CDriver::default(), &object_refs,
                &executable, &per_unit.link_libs_union(), Profile::Release).unwrap();
            assert_owned_return_execution(&executable, &format!("{label}/per-unit"), expected, "10\n");
        }
    }
}

/// Tagged identity is the LLVM body, not membership in the tagged table.
///
/// `Option<string>` and `Option<str>` are distinct Align types that lower to one
/// `{ i8, { ptr, i64 } }`, and only the nested one is interned as a table entry. Keying the
/// identified struct on the table entry instead of on the body left the owned local a literal while
/// the borrowed payload was `%align.tagged.0`, which is how `pkg.db`'s generated static-descriptor
/// binder came to pass a literal `{ i8, { ptr, i64 } }` to a `%align.tagged.1` parameter
/// (`pkg_db_q4b::owned_text_and_bytes_params_bind_before_their_sources_drop`). Sema rejects that
/// coercion in source, so the two shapes are exercised side by side instead.
#[test]
fn tagged_shapes_with_one_body_share_one_identified_struct() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "fn view(k: i32) -> Result<Option<str>, Error> {\n",
        "  if k == 0 { return Ok(None) }\n",
        "  v: Option<str> := Some(\"abc\")\n",
        "  return Ok(v)\n",
        "}\n",
        "fn main() -> i32 {\n",
        "  owned: Option<string> := Some(\"hello\".clone())\n",
        "  a := match owned { Some(s) => s.len(), None => 0 }\n",
        "  b := match view(1) {\n",
        "    Ok(v) => match v { Some(s) => s.len(), None => 0 },\n",
        "    Err(e) => 90,\n",
        "  }\n",
        "  return (a + b) as i32\n",
        "}\n",
    );
    let ir = emit_llvm(src);
    assert!(
        ir.contains("%align.tagged.0 = type { i8, { [0 x { { ptr, i64 } }], [2 x i64] } }"),
        "the nested `Option<str>` must be an identified struct:\n{ir}"
    );
    // `Option<string>` is never a table entry here, only `Option<str>` is. They are one LLVM body,
    // so the owned local must reach the same identified struct: the body's literal spelling belongs
    // in the type definition above and nowhere else.
    assert_eq!(
        ir.matches("{ i8, { [0 x { { ptr, i64 } }], [2 x i64] } }").count(),
        1,
        "one LLVM body must have one LLVM type across both tagged shapes:\n{ir}"
    );
    assert_eq!(
        build_and_run("tagged-one-body-one-type", src).status.code(),
        Some(8)
    );
}

#[test]
fn copied_scalars_accompany_owned_aggregate_returns() {
    if !backend_available() { return; }
    let factory = r#"module factory
pub Stats { count: i64, values: array<i64> }
pub Choice { Data(i64, array<i64>), Empty }
pub Input { count: i64 }
pub Nested { value: Stats }
fn values() -> array<i64> {
  mut b: array_builder<i64> := array_builder()
  b.push(11)
  return b.build()
}
pub fn record(borrow input: array<i64>, borrow field: Input, mode: i64) -> Stats {
  mut total := 0
  mut at := 0
  loop {
    if at >= input.len() { break }
    total = total + input[at]
    at = at + 1
  }
  if mode == 0 { return Stats { count: input[0], values: values() } }
  if mode == 1 { return Stats { count: field.count, values: values() } }
  if mode == 2 { return Stats { count: input[0] + 0, values: values() } }
  if mode == 3 {
    n := if input[0] > 0 { input[0] } else { field.count }
    return Stats { count: n, values: values() }
  }
  return Stats { count: total, values: values() }
}
pub fn nested(borrow input: array<i64>) -> Nested = Nested { value: Stats { count: input[0], values: values() } }
pub fn tuple(borrow input: array<i64>) -> (i64, array<i64>) = (input[0], values())
pub fn choice(borrow input: array<i64>) -> Choice = Choice.Data(input[0], values())
pub fn make_input() -> array<i64> {
  mut b: array_builder<i64> := array_builder()
  b.push(7)
  return b.build()
}
"#;
    let entry = r#"import factory
fn main() -> i32 {
  input := factory.make_input()
  field := factory.Input { count: 7 }
  mut mode := 0
  mut sum := 0
  loop {
    if mode >= 5 { break }
    mut s := factory.record(input, field, mode)
    sum = sum + s.count + s.values[0]
    s = factory.record(input, field, mode)
    sum = sum + s.count + s.values[0]
    mode = mode + 1
  }
  nested := factory.nested(input)
  sum = sum + nested.value.count + nested.value.values[0]
  pair := factory.tuple(input)
  sum = sum + pair.0 + pair.1[0]
  match factory.choice(input) { Data(n, a) => { sum = sum + n + a[0] }, Empty => () }
  return sum as i32
}
"#;
    let files = [("factory.align", factory), ("main.align", entry)];
    let whole = build_exe_multi("copied-scalar-owned-return", &files, "main.align");
    assert_owned_return_execution(&whole.exe, "copied-scalar/whole", 234, "");
    let per_unit = build_per_unit_multi("copied-scalar-owned-return-per-unit", &files, "main.align");
    let objects = per_unit.emit_objects(false);
    let refs = objects.iter().map(|object| object.as_path()).collect::<Vec<_>>();
    let exe = per_unit.dir.join("copied-scalar-program");
    align_driver::link_objects(&align_driver::CDriver::default(), &refs, &exe,
        &per_unit.link_libs_union(), Profile::Release).unwrap();
    assert_owned_return_execution(&exe, "copied-scalar/per-unit", 234, "");
}

// Plan288. The same wide carrier crosses generic, branch, loop,
// ownership, unit and cache boundaries. Keep a separate ABI control.
const WIDE_LIBRARY: &str = r#"module packet

pub Payload { flag: u8, words: [i64; 9], text: string }
pub fn identity<T>(v: T) -> T = v
pub fn create(i: i64) -> Result<Payload, i64> {
    if i == 0 { return Err(77) }
    flag: u8 := 12
    return Ok(Payload { flag: flag, words: [i,2,3,4,5,6,7,8,i + 9], text: "packet".clone() })
}
pub fn unwrap(i: i64) -> Result<i64, i64> {
    p := identity(create(i))?
    return Ok((p.flag as i64) + p.words[0] + p.words[8] + p.text.len())
}
"#;
const WIDE_APP: &str = r#"module main
import packet
fn nested(has: bool) -> Option<Result<packet.Payload, i64>> {
    if has { return Some(packet.create(9)) }
    return None
}
fn check_nested(has: bool) -> i64 {
    value := packet.identity(nested(has)) else { return -2 }
    inner := value else { return -1 }
    return inner.words[8] + inner.text.len()
}
pub fn main() {
    print(check_nested(false))
    print(check_nested(true))
    mut i := 0
    mut last := packet.create(0)
    loop {
        if i == 4 { break }
        last = packet.create(i)
        result := packet.unwrap(i)
        match result {
            Ok(value) => print(value),
            Err(code) => print(code),
        }
        i = i + 1
    }
    p := last else { return }
    print(p.text)
    print(p.words[8])
}
"#;

#[test]
#[cfg(unix)]
fn wide_tagged_storage() {
    owned_fixture::run("wide_tagged_storage", |_| {
        if !backend_available() {
            return;
        }
        let files = [("main.align", WIDE_APP), ("packet.align", WIDE_LIBRARY)];
        let expected = "-2\n24\n77\n29\n31\n33\npacket\n12\n";
        let verify = |out: std::process::Output| {
            assert!(
                out.status.success(),
                "{:?}: {}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(out.stdout, expected.as_bytes());
        };
        verify(build_and_run_multi("wide-tagged", &files, "main.align"));
        let units = build_per_unit_multi("wide-tagged", &files, "main.align");
        verify(units.link_and_run());
        let proj = Proj::new("wide-tags", &files, "main.align");
        let cache = proj.cache();
        for phase in ["cold", "warm"] {
            let build = thin_build(&proj, &cache, 1);
            assert_eq!(build.all_hit(), phase == "warm");
            let objects: Vec<_> = build.objs.iter().map(|p| p.as_path()).collect();
            let exe = proj.dir.join(phase);
            align_driver::link_objects(
                &align_driver::CDriver::default(),
                &objects,
                &exe,
                &build.link_libs,
                align_driver::Profile::Release,
            )
            .unwrap();
            verify(std::process::Command::new(exe).output().unwrap());
        }
    });
}

#[test]
fn wide_tagged_export() {
    if !backend_available() {
        return;
    }
    let ir = emit_llvm_with_exports(
        r#"pub Payload { flag: u8, words: [i64; 9] }
pub fn pass(v: Result<Payload, i64>) -> Result<Payload, i64> = v
"#,
        &["pass"],
    );
    let exported = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains("@pass("))
        .unwrap();
    assert!(exported.contains("sret("), "{exported}");
    assert!(exported.contains("byval("), "{exported}");
    assert_eq!(exported.matches("[10 x <8 x i8>]").count(), 2, "{exported}");
}

#[test]
fn small_tagged_transport() {
    if !backend_available() {
        return;
    }
    let ir = emit_llvm_with_exports(
        "pub fn pass(v: Result<i64, Error>) -> Result<i64, Error> = v\npub fn code(v: Option<i32>) -> Option<i32> = v\n",
        &["pass", "code"],
    );
    for (name, lane) in [("pass", "[1 x i64]"), ("code", "[1 x i32]")] {
        let exported = ir
            .lines()
            .find(|line| line.starts_with("define ") && line.contains(&format!("@{name}(")))
            .unwrap();
        assert!(!exported.contains("ptr"), "{exported}");
        assert_eq!(exported.matches(lane).count(), 2, "{exported}");
    }
}
