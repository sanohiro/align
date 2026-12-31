//! Requests 9, 13, 45, and 52: recursive owned JSON and live encoder sources.

mod common;
use common::*;
use std::fmt::Write as _;
use std::process::{Command, Stdio};

#[test]
fn owned_json_nested_consumers_reject_deep_moves() {
    for (payload, json) in [
        ("string", "\"owned text\""),
        ("Option<string>", "\"owned text\""),
        ("array<i64>", "[1,2]"),
        ("Leaf", "{\"text\":\"owned text\"}"),
    ] {
        let schema = format!(
            "module schema\npub Leaf {{ text: string }}\npub Inner {{ value: {payload} }}\n\
             pub Root<T> {{ node: T }}\npub Out {{ value: {payload} }}\n\
             pub fn take(value: {payload}) {{}}\n"
        );
        for (index, action) in [
            "out := schema.Out { value: row.node.value }",
            "out := (row.node.value, 1)",
            "out := Some(row.node.value)",
            "out: Result<PAYLOAD, Error> := Ok(row.node.value)",
            "schema.take(row.node.value)",
            "out := schema.Out { value: { row.node.value } }",
            "out := schema.Out { value: if flag { row.node.value } else { row.node.value } }",
            "out := schema.Out { value: match Some(flag) { Some(choice) => row.node.value, None => row.node.value } }",
        ].into_iter().enumerate() {
            // String crosses every admitted constructor. Other Move payload classes exercise
            // the common field consumer without introducing unsupported carrier combinations.
            if payload != "string" && index != 0 {
                continue;
            }
            let action = action.replace("PAYLOAD", payload);
            let input = format!("{{\"node\":{{\"value\":{json}}}}}");
            let source = format!(
                "import core.json\nimport schema\n\
                 fn inspect(flag: bool) -> Result<(), Error> {{\n\
                 row: schema.Root<schema.Inner> := json.decode({input:?})?\n\
                 {action}\nreturn Ok(())\n}}\n\
                 fn main() -> Result<(), Error> = inspect(true)\n"
            );
            let checked = diff_check_multi(
                "owned-json-nested-consumer",
                &[("main.align", &source), ("schema.align", &schema)],
                "main.align",
            );
            for diagnostics in [&checked.whole_diags, &checked.per_unit_diags] {
                assert!(
                    diagnostics.contains("moving an owned field out through a nested path"),
                    "{payload} in {action} must reject the unsupported transfer:\n{diagnostics}"
                );
            }
        }
    }
}

#[test]
fn owned_json_nested_consumers_preserve_supported_uses() {
    let source = r#"
import core.json
Inner { text: string, count: i64 }
Root { node: Inner }
Out { text: string, count: i64 }
fn inspect(text: str) { print(text) }
fn main() -> Result<(), Error> {
  row: Root := json.decode("{\"node\":{\"text\":\"owned text\",\"count\":7}}")?
  inspect(row.node.text)
  out := Out { text: row.node.text.clone(), count: row.node.count }
  print(row.node.text)
  taken := out.text
  print(taken)
  print(out.count)
  return Ok(())
}
"#;
    let checked = diff_check_multi(
        "owned-json-nested-supported",
        &[("main.align", source)],
        "main.align",
    );
    assert!(
        !checked.whole_errors && !checked.per_unit_errors,
        "whole:\n{}\nper-unit:\n{}",
        checked.whole_diags,
        checked.per_unit_diags
    );
    // The complete direct field now moves; later reads through the old parent still reject.
    let moved = source.replace("inspect(row.node.text)", "nested := row.node");
    let checked = diff_check_multi(
        "owned-json-moved-parent-control",
        &[("main.align", &moved)],
        "main.align",
    );
    for diagnostics in [&checked.whole_diags, &checked.per_unit_diags] {
        assert!(
            diagnostics.contains("use of partially moved value 'row'"),
            "{diagnostics}"
        );
    }
    if backend_available() {
        let out = build_and_run("owned-json-nested-supported", source);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "owned text\nowned text\nowned text\n7\n"
        );
    }
}

#[test]
fn owned_json_encoders_reject_moved_sources() {
    let declarations =
        "module schema\npub Item { text: string }\npub Row<T> { value: T, name: string, count: Option<i64> }\n";
    for encoder in ["json.encode(row)?", "json.encode_bounded(row, 1024)"] {
        for (payload, input, action) in [
            // Live twins prove the schema and import are valid before testing moves.
            ("string", "\"one\"", ""),
            ("array<schema.Item>", "[{\"text\":\"one\"}]", ""),
            ("string", "\"one\"", "taken := row"),
            ("string", "\"one\"", "taken := row.name"),
            (
                "string",
                "\"one\"",
                "match row.value { Some(value) => print(value), None => () }",
            ),
            (
                "array<schema.Item>",
                "[{\"text\":\"one\"}]",
                "match row.value { Some(value) => print(value.len()), None => () }",
            ),
            ("string", "\"one\"", "if flag { taken := row.name }"),
            ("string", "\"one\"", "loop { taken := row.name; break }"),
            (
                "string",
                "\"one\"",
                "taken := row.value else { return Ok(()) }",
            ),
        ] {
            let json = format!("{{\"value\":{input},\"name\":\"label\",\"count\":42}}");
            let source = format!(
                "import core.json\nimport schema\nfn inspect(flag: bool) -> Result<(), Error> {{\n\
                 row: schema.Row<Option<{payload}>> := json.decode({json:?})?\n\
                 {action}\nencoded := {encoder}\nreturn Ok(())\n}}\n\
                 fn main() -> Result<(), Error> = inspect(true)\n"
            );
            let checked = diff_check_multi(
                "owned-json-moved-source",
                &[("main.align", &source), ("schema.align", declarations)],
                "main.align",
            );
            if action.is_empty() {
                assert!(
                    !checked.whole_errors && !checked.per_unit_errors,
                    "live {payload} must encode: whole:\n{}\nper-unit:\n{}",
                    checked.whole_diags,
                    checked.per_unit_diags
                );
                continue;
            }
            for diagnostics in [&checked.whole_diags, &checked.per_unit_diags] {
                assert!(
                    diagnostics.contains("use of moved value 'row'"),
                    "{encoder} after {action} ({payload}) must reject the root read:\n{diagnostics}"
                );
            }
        }
    }
}

#[test]
fn owned_json_encoders_preserve_live_sources() {
    let source = r#"
import core.json
Item { text: string }
Row { value: Option<array<Item>>, count: Option<i64> }
fn inspect(borrow row: Row) -> i64 = match row.value {
  Some(values) => values.len(), None => 0
}
fn main() -> Result<(), Error> {
  mut row: Row := json.decode("{\"value\":[{\"text\":\"one\"}],\"count\":42}")?
  print(inspect(row))
  print(match row.count { Some(value) => value, None => 0 })
  print(json.encode(row)?)
  bounded := json.encode_bounded(row, 1024)?
  print(bounded)
  taken := row
  row = Row { value: None, count: Some(7) }
  print(json.encode(row)?)
  replaced := json.encode_bounded(row, 1024)?
  print(replaced)
  return Ok(())
}
"#;
    let checked = diff_check_multi(
        "owned-json-live-source",
        &[("main.align", source)],
        "main.align",
    );
    assert!(
        !checked.whole_errors && !checked.per_unit_errors,
        "whole:\n{}\nper-unit:\n{}",
        checked.whole_diags,
        checked.per_unit_diags
    );
    if !backend_available() {
        return;
    }
    let out = build_and_run("owned-json-live-source", source);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "1\n42\n{\"value\":[{\"text\":\"one\"}],\"count\":42}\n{\"value\":[{\"text\":\"one\"}],\"count\":42}\n{\"count\":7}\n{\"count\":7}\n"
    );
}

#[test]
fn recursive_owned_json_c6_graph_manifest() {
    let source = fixture("crates/align_driver/tests/fixtures/recursive_owned_json_c6.align");
    let mut source_map = SourceMap::new();
    let checked = check(&mut source_map, "recursive-owned-json-c6", source);
    assert!(
        !checked.diags.has_errors(),
        "C6 manifest must syntax- and type-check:\n{}",
        align_driver::format_diagnostics(&source_map, &checked.diags)
    );
    let manifest = checked.hir.structs.get(..50).expect("50 C6 declarations");
    assert_eq!(
        manifest
            .last()
            .map(|definition| definition.source_name.as_str()),
        Some("PromptGateSourceLocator")
    );
    assert_eq!(
        manifest
            .iter()
            .map(|definition| definition.fields.len())
            .sum::<usize>(),
        543,
        "pinned C6 field count"
    );

    let mut canonical = Vec::new();
    for definition in manifest {
        canonical.extend_from_slice(definition.source_name.as_bytes());
        canonical.push(0);
        for field in &definition.fields {
            canonical.extend_from_slice(field.name.as_bytes());
            canonical.push(b':');
            canonical.extend_from_slice(format!("{:?}", field.ty).as_bytes());
            canonical.push(0);
        }
    }
    assert_eq!(
        Hash128::of(&canonical),
        Hash128 {
            lo: 0x58d3_5040_52bd_9cad,
            hi: 0xf9c5_a3bc_3498_fe23
        },
        "field names, resolved types, declaration order, and dependencies"
    );

    for root in 0..manifest.len() as u32 {
        let plan = align_sema::owned_json_graph_plan_v4(&checked.hir.structs, root)
            .unwrap_or_else(|error| panic!("C6 root {root} must form a V2 graph: {error}"));
        assert_eq!(plan.root, root);
        let mut ids = std::collections::HashSet::new();
        for record in &plan.records {
            assert!(
                ids.insert(record.id),
                "record ids are first-encounter unique"
            );
            let definition = &checked.hir.structs[record.id as usize];
            assert_eq!(record.fields.len(), definition.fields.len());
            for (planned, declared) in record.fields.iter().zip(&definition.fields) {
                assert_eq!(planned.name, declared.name);
                assert_eq!(planned.ty, declared.ty);
            }
        }
    }
}

#[test]
fn owned_json_decode_encode_and_bounded_round_trip_without_an_arena() {
    if !backend_available() {
        return;
    }
    let source = r#"
import core.json
OwnedTask {
  id: string,
  priority: i64,
  attempts: u16,
  limit: u64,
  enabled: bool,
  argv: array<string>,
  note: Option<string>,
}
fn main() -> Result<(), Error> {
  value: OwnedTask := json.decode("{\"id\":\"task-1\",\"priority\":-7,\"attempts\":3,\"limit\":18446744073709551615,\"enabled\":true,\"argv\":[\"\",\"quote:\\\" slash:\\/ backslash:\\\\ controls:\\b\\f\\n\\r\\t\",\"nul:\\u0000\",\"emoji:\\ud83d\\ude00\"],\"note\":\"\\u20ac\"}")?
  plain := json.encode(value)?
  bounded := json.encode_bounded(value, plain.len())?
  rejected := json.encode_bounded(value, plain.len() - 1)
  negative := json.encode_bounded(value, -1)
  print(plain)
  print(bounded)
  print(match rejected { Ok(_) => 0, Err(_) => 1 })
  print(match negative { Ok(_) => 0, Err(_) => 1 })
  print(value.id.len())
  print(value.argv.len())
  return Ok(())
}
"#;
    let out = build_and_run("owned-json-round-trip", source);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let canonical = "{\"id\":\"task-1\",\"priority\":-7,\"attempts\":3,\"limit\":18446744073709551615,\"enabled\":true,\"argv\":[\"\",\"quote:\\\" slash:/ backslash:\\\\ controls:\\b\\f\\n\\r\\t\",\"nul:\\u0000\",\"emoji:😀\"],\"note\":\"€\"}";
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("{canonical}\n{canonical}\n1\n1\n6\n4\n")
    );
}

#[test]
fn owned_json_optional_null_and_missing_are_canonical_none() {
    if !backend_available() {
        return;
    }
    let source = r#"
import core.json
Value { text: string, note: Option<string> }
fn main() -> Result<(), Error> {
  missing: Value := json.decode("{\"text\":\"a\"}")?
  null_value: Value := json.decode("{\"text\":\"b\",\"note\":null}")?
  empty: Value := json.decode("{\"text\":\"c\",\"note\":\"\"}")?
  print(json.encode(missing)?)
  print(json.encode(null_value)?)
  print(json.encode(empty)?)
  return Ok(())
}
"#;
    let out = build_and_run("owned-json-option-states", source);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "{\"text\":\"a\"}\n{\"text\":\"b\"}\n{\"text\":\"c\",\"note\":\"\"}\n"
    );
}

#[test]
fn owned_json_integer_widths_generic_substitution_and_unsigned_templates() {
    if !backend_available() {
        return;
    }
    let source = r#"
import core.json
Numbers {
  text: string,
  i8v: i8, u8v: u8, i16v: i16, u16v: u16,
  i32v: i32, u32v: u32, i64v: i64, u64v: u64,
}
Generic<T> { value: T, note: Option<string> }
fn main() -> Result<(), Error> {
  numbers: Numbers := json.decode("{\"text\":\"n\",\"i8v\":-128,\"u8v\":255,\"i16v\":-32768,\"u16v\":65535,\"i32v\":-2147483648,\"u32v\":4294967295,\"i64v\":-9223372036854775808,\"u64v\":18446744073709551615}")?
  print(json.encode(numbers)?)
  print(template "{numbers.u64v}")
  generic: Generic<string> := json.decode("{\"value\":\"owned\",\"note\":\"ok\"}")?
  print(json.encode(generic)?)
  return Ok(())
}
"#;
    let out = build_and_run("owned-json-integer-widths", source);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        concat!(
            "{\"text\":\"n\",\"i8v\":-128,\"u8v\":255,\"i16v\":-32768,\"u16v\":65535,",
            "\"i32v\":-2147483648,\"u32v\":4294967295,\"i64v\":-9223372036854775808,",
            "\"u64v\":18446744073709551615}\n",
            "18446744073709551615\n",
            "{\"value\":\"owned\",\"note\":\"ok\"}\n",
        )
    );
}

#[test]
fn owned_decode_is_free_standing_across_input_drop_and_arena_exit() {
    if !backend_available() {
        return;
    }
    let source = r#"
import core.json
Value { text: string, tags: array<string> }
fn from_owned_input() -> Result<Value, Error> {
  input := "{\"text\":\"detached\",\"tags\":[\"a\",\"b\"]}".clone()
  return Ok(json.decode(input)?)
}
fn from_arena() -> Result<Value, Error> {
  arena {
    value: Value := json.decode("{\"text\":\"outside\",\"tags\":[\"x\"]}")?
    return Ok(value)
  }
}
fn main() -> Result<(), Error> {
  first := from_owned_input()?
  second := from_arena()?
  print(first.text)
  print(first.tags.len())
  print(second.text)
  return Ok(())
}
"#;
    let out = build_and_run("owned-json-free-standing", source);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "detached\n2\noutside\n"
    );
}

#[test]
fn owned_json_result_transfer_control_flow_replacement_and_drop_matrix() {
    if !backend_available() {
        return;
    }
    let source = r#"
import core.json
Value { text: string, tags: array<string>, note: Option<string> }
fn decoded(text: str) -> Result<Value, Error> = json.decode(text)
fn pass(value: Value) -> Value = value
fn keep_error(value: Error) -> Error = value
fn raw(text: str) -> Result<Value, Error> {
  result: Result<Value, Error> := decoded(text)
  return result
}
fn via_try(text: str) -> Result<Value, Error> {
  value := decoded(text)?
  return Ok(value)
}
fn via_map(text: str) -> Result<Value, Error> {
  value := decoded(text).map_err(keep_error)?
  return Ok(value)
}
fn via_if(flag: bool) -> Result<Value, Error> = if flag {
  decoded("{\"text\":\"if-a\",\"tags\":[]}")
} else {
  decoded("{\"text\":\"if-b\",\"tags\":[]}")
}
fn via_loop() -> Result<Value, Error> {
  value := loop {
    break decoded("{\"text\":\"loop\",\"tags\":[]}")?
  }
  return Ok(value)
}
fn via_else(text: str) -> i64 {
  value := decoded(text) else { return 9 }
  return value.text.len()
}
fn via_match(text: str) -> i64 = match decoded(text) {
  Ok(value) => value.text.len()
  Err(_) => 8
}
fn replacement() -> Result<i64, Error> {
  mut value := decoded("{\"text\":\"old\",\"tags\":[\"a\",\"b\"],\"note\":\"drop\"}")?
  value = decoded("{\"text\":\"newer\",\"tags\":[]}")?
  return Ok(value.text.len())
}
fn early_error() -> Result<i64, Error> {
  live := decoded("{\"text\":\"live\",\"tags\":[\"x\"]}")?
  failed := decoded("{\"text\":7,\"tags\":[]}")?
  return Ok(live.text.len() + failed.text.len())
}
fn main() -> Result<(), Error> {
  a := pass(raw("{\"text\":\"raw\",\"tags\":[]}")?)
  b := via_try("{\"text\":\"try\",\"tags\":[]}")?
  c := via_map("{\"text\":\"map\",\"tags\":[]}")?
  d := via_if(false)?
  e := via_loop()?
  print(a.text.len() + b.text.len() + c.text.len() + d.text.len() + e.text.len())
  print(via_else("{\"text\":\"else\",\"tags\":[]}"))
  print(via_else("{\"text\":false,\"tags\":[]}"))
  print(via_match("{\"text\":\"match\",\"tags\":[]}"))
  print(via_match("{\"text\":null,\"tags\":[]}"))
  print(replacement()?)
  print(match early_error() { Ok(value) => value, Err(_) => 7 })
  return Ok(())
}
"#;
    let out = build_and_run("owned-json-control-flow", source);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "17\n4\n9\n5\n8\n5\n7\n"
    );
}

#[test]
fn recursive_owned_json_records_options_and_arrays_round_trip_canonically() {
    if !backend_available() {
        return;
    }
    let source = r#"
import core.json
Leaf { ok: bool, text: string }
Envelope {
  version: u16,
  child: Leaf,
  note: Option<string>,
  items: array<Leaf>,
  counts: array<i32>,
  names: Option<array<string>>,
  optional_items: Option<array<Leaf>>,
}
fn main() -> Result<(), Error> {
  value: Envelope := json.decode("{\"version\":1,\"child\":{\"ok\":true,\"text\":\"nul:\\u0000\"},\"note\":null,\"items\":[{\"ok\":false,\"text\":\"\\u20ac\"}],\"counts\":[1,-2],\"names\":[\"a\",\"b\"],\"optional_items\":[{\"ok\":true,\"text\":\"z\"}],\"ignored\":{\"deep\":[1,true,\"ok\"]}}")?
  plain := json.encode(value)?
  bounded := json.encode_bounded(value, plain.len())?
  print(plain)
  print(bounded)
  return Ok(())
}
"#;
    let out = build_and_run("recursive-owned-json-round-trip", source);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let canonical = "{\"version\":1,\"child\":{\"ok\":true,\"text\":\"nul:\\u0000\"},\"items\":[{\"ok\":false,\"text\":\"€\"}],\"counts\":[1,-2],\"names\":[\"a\",\"b\"],\"optional_items\":[{\"ok\":true,\"text\":\"z\"}]}";
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("{canonical}\n{canonical}\n")
    );

    let mut source_map = SourceMap::new();
    let checked = check(
        &mut source_map,
        "recursive-owned-json-mixed",
        "import core.json\nMixed { owned: string, borrowed: str }\nfn main() -> Result<(), Error> { value: Mixed := json.decode(\"{}\")?; return Ok(()) }\n",
    );
    assert!(!checked.diags.has_errors(), "mixed graph must be admitted");
}

#[test]
fn owned_json_formation_routing_and_multi_invalid_precedence_are_deterministic() {
    let diagnostics = |name: &str, source: &str| {
        let mut source_map = SourceMap::new();
        let checked = check(&mut source_map, name, source);
        assert!(checked.diags.has_errors(), "{name}: fixture must reject");
        align_driver::format_diagnostics(&source_map, &checked.diags)
    };
    let cases = [
        (
            "layout-before-fields",
            "import core.json\nlayout(C) Bad { first: str, owned: string }\nfn main() -> Result<(), Error> { value: Bad := json.decode(\"{}\")?; return Ok(()) }\n",
            "cannot use `layout(C)`",
            ["unsupported type str", "unsupported type f64"],
        ),
        (
            "align-before-fields",
            "import core.json\nalign(16) Bad { first: str, owned: string }\nfn main() -> Result<(), Error> { value: Bad := json.decode(\"{}\")?; return Ok(()) }\n",
            "cannot use explicit `align(N)`",
            ["unsupported type str", "unsupported type f64"],
        ),
        (
            "first-unsupported-field",
            "import core.json\nBad { first: char, second: str, owned: string }\nfn main() -> Result<(), Error> { value: Bad := json.decode(\"{}\")?; return Ok(()) }\n",
            "owned JSON graph has unsupported type char",
            ["unsupported type str", "max_bytes"],
        ),
        (
            "supported-before-unsupported-field",
            "import core.json\nBad { first: str, second: char, owned: string }\nfn main() -> Result<(), Error> { value: Bad := json.decode(\"{}\")?; return Ok(()) }\n",
            "owned JSON graph has unsupported type char",
            ["unsupported type str", "max_bytes"],
        ),
        (
            "graph-before-bounded-limit",
            "import core.json\nBad { first: char, owned: string }\nfn main() -> i32 { value := Bad { first: 'x', owned: \"x\".clone() }; json.encode_bounded(value, true); return 0 }\n",
            "owned JSON graph has unsupported type char",
            ["max_bytes", "must be i64"],
        ),
        (
            "generic-substitution",
            "import core.json\nGeneric<T> { value: T, note: Option<string> }\nfn main() -> Result<(), Error> { value: Generic<char> := json.decode(\"{}\")?; return Ok(()) }\n",
            "owned JSON graph has unsupported type char",
            ["field 'note'", "unsupported type string"],
        ),
    ];
    for (name, source, expected, absent) in cases {
        let rendered = diagnostics(name, source);
        assert!(rendered.contains(expected), "{name}: {rendered}");
        for forbidden in absent {
            assert!(!rendered.contains(forbidden), "{name}: {rendered}");
        }
    }

    let mut source_map = SourceMap::new();
    let existing = check(
        &mut source_map,
        "owned-json-non-selected",
        "import core.json\nExisting { text: str, score: f64 }\nfn main() -> i32 { value := Existing { text: \"x\", score: 1.5 }; output := (json.encode(value) else { return 1 }); return output.len() as i32 }\n",
    );
    assert!(
        !existing.diags.has_errors(),
        "a record without an owned leaf must retain the existing route:\n{}",
        align_driver::format_diagnostics(&source_map, &existing.diags),
    );
}

fn owned_json_concurrency_source() -> String {
    let mut source = String::from(
        r#"
import core.json
Owned { text: string, tags: array<string> }
Borrowed { text: str, n: i64 }
Fixed { n: i64 }
Choice { Text(str), Count(i64), Flag(bool) }
Row { n: i64 }

fn od() -> Result<i64, Error> {
  value: Owned := json.decode("{\"text\":\"x\",\"tags\":[\"y\"]}")?
  return Ok(value.text.len())
}
fn oe() -> Result<i64, Error> {
  value: Owned := json.decode("{\"text\":\"x\",\"tags\":[]}")?
  output := json.encode(value)?
  return Ok(if output.len() > 0 { 1 } else { 0 })
}
fn oeb() -> Result<i64, Error> {
  value: Owned := json.decode("{\"text\":\"x\",\"tags\":[]}")?
  output := json.encode_bounded(value, 64)?
  return Ok(if output.len() > 0 { 1 } else { 0 })
}
fn bd() -> Result<i64, Error> {
  value: Borrowed := json.decode("{\"text\":\"x\",\"n\":1}")?
  return Ok(value.n)
}
fn sd() -> Result<i64, Error> {
  value: i64 := json.decode("1")?
  return Ok(value)
}
fn ad() -> Result<i64, Error> {
  value: array<bool> := json.decode("[true]")?
  return Ok(value.len())
}
fn be() -> Result<i64, Error> {
  value := Borrowed { text: "x", n: 1 }
  output := json.encode(value)?
  return Ok(if output.len() > 0 { 1 } else { 0 })
}
fn beb() -> Result<i64, Error> {
  value := Borrowed { text: "x", n: 1 }
  output := json.encode_bounded(value, 64)?
  return Ok(if output.len() > 0 { 1 } else { 0 })
}
fn fe() -> Result<i64, Error> {
  value := [Fixed { n: 1 }]
  output := json.encode(value)?
  return Ok(if output.len() > 0 { 1 } else { 0 })
}
fn feb() -> Result<i64, Error> {
  value := [Fixed { n: 1 }]
  output := json.encode_bounded(value, 64)?
  return Ok(if output.len() > 0 { 1 } else { 0 })
}
fn ud() -> Result<i64, Error> {
  value: Choice := json.decode("1")?
  return Ok(match value { Text(_) => 0, Count(n) => n, Flag(_) => 0 })
}
fn ue() -> Result<i64, Error> {
  value := Choice.Count(1)
  output := json.encode(value)?
  return Ok(if output.len() > 0 { 1 } else { 0 })
}
fn ueb() -> Result<i64, Error> {
  value := Choice.Count(1)
  output := json.encode_bounded(value, 64)?
  return Ok(if output.len() > 0 { 1 } else { 0 })
}
fn doc() -> Result<i64, Error> {
  arena {
    value := json.doc("{\"n\":1}")?
    return Ok(value.get("n").as_i64() else 0)
  }
}
fn scan() -> Result<i64, Error> {
  rows: json.scanner<Row> := json.scan("[{\"n\":1}]")
  return Ok(rows.n.sum()?)
}
fn aos() -> Result<i64, Error> {
  rows: array<Row> := json.decode("[{\"n\":1}]")?
  return Ok(rows.len())
}
fn soa() -> Result<i64, Error> {
  arena {
    rows: soa<Row> := json.decode("[{\"n\":1}]")?
    return Ok(rows.n.sum())
  }
}

fn main() -> Result<(), Error> {
  mut total: i64 := 0
"#,
    );
    let operations = [
        "od", "oe", "oeb", "bd", "sd", "ad", "be", "beb", "fe", "feb", "ud", "ue", "ueb", "doc",
        "scan", "aos", "soa",
    ];
    let mut pairs = 0;
    for (left_index, left) in operations.iter().enumerate() {
        for right in &operations[left_index..] {
            pairs += 1;
            writeln!(
                source,
                "  task_group {{\n    left := spawn(fn {{ {left}() }})\n    right := spawn(fn {{ {right}() }})\n    wait()?\n    total = total + left.get() + right.get()\n  }}"
            )
            .unwrap();
        }
    }
    assert_eq!(pairs, 153);
    source.push_str("  print(total)\n  return Ok(())\n}\n");
    source
}

#[test]
fn all_json_operation_variants_overlap_in_the_full_153_pair_matrix() {
    if !backend_available() {
        return;
    }
    let out = build_and_run(
        "owned-json-concurrency-matrix",
        &owned_json_concurrency_source(),
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "306\n");
}

#[test]
fn owned_json_calls_are_independent_in_two_concurrent_processes() {
    if !backend_available() {
        return;
    }
    let source = r#"
import core.json
Owned { text: string, tags: array<string> }
fn main() -> Result<(), Error> {
  value: Owned := json.decode("{\"text\":\"process\",\"tags\":[\"a\",\"b\"]}")?
  print(json.encode(value)?)
  return Ok(())
}
"#;
    let built = build_exe("owned-json-two-processes", source);
    let spawn = || {
        Command::new(&built.exe)
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn owned JSON process")
    };
    let first = spawn();
    let second = spawn();
    for child in [first, second] {
        let output = child.wait_with_output().expect("wait owned JSON process");
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "{\"text\":\"process\",\"tags\":[\"a\",\"b\"]}\n"
        );
    }
}

#[test]
fn r63_encoded_result_ownership() {
    if !backend_available() { return; }
    let library = r#"
module owned
import core.json
pub Row<T> { text: string, value: T }
pub fn make(bounded: bool) -> Result<string, Error> {
  arena {
    row: Row<f64> := json.decode("{\"text\":\"escaped\\ntext\",\"value\":0.3}")?
    return if bounded { json.encode_bounded(row, 100) } else { json.encode(row) }
  }
}
"#;
    let main = r#"
import owned
fn keep_error(error: Error) -> Error = error
fn main() -> Result<(), Error> {
  mut output := owned.make(false)?
  print(output)
  output = owned.make(true).map_err(keep_error)?
  print(output)
  mut count := 0
  loop {
    if count == 3 { break }
    output = owned.make(false) else { return Ok(()) }
    count = count + 1
  }
  print(output)
  discarded := owned.make(false)
  return Ok(())
}
"#;
    let output = build_per_unit_multi("r63-owned-result-units", &[("owned.align", library), ("main.align", main)], "main.align").link_and_run();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "{\"text\":\"escaped\\ntext\",\"value\":0.3}\n".repeat(3));
}

/// The encoder reads a record in its own place: a local, a field, a borrowed argument, and what a match has bound.
#[test]
fn owned_json_encoders_read_the_record_where_it_is() {
    if !backend_available() {
        return;
    }
    let source = r#"
import core.json
pub Inner { a: i64, name: string }
pub Row { id: i64, name: string, inner: Inner }
pub Kind { Full(Row), Empty }
pub fn borrowed(borrow r: Row) -> Result<string, Error> = json.encode(r)
pub fn field(borrow r: Row) -> Result<string, Error> = json.encode(r.inner)
pub fn bound(borrow k: Kind) -> Result<string, Error> = match k { Full(r) => json.encode(r), Empty => Ok("-".clone()) }
pub fn local(n: i64) -> Result<string, Error> {
  mut r := Row { id: n, name: "a".clone(), inner: Inner { a: n, name: "b".clone() } }
  first := json.encode(r)?
  r.id = n + 1
  r.inner.name = "c".clone()
  second := json.encode_bounded(r, 100)?
  return Ok((template "{first} {second} {r.id}").clone())
}
fn main() -> Result<(), Error> {
  r := Row { id: 1, name: "x".clone(), inner: Inner { a: 2, name: "y".clone() } }
  print(borrowed(r)?)
  print(field(r)?)
  full := Kind.Full(r)
  empty := Kind.Empty
  print(bound(full)?)
  print(bound(empty)?)
  print(local(5)?)
  return Ok(())
}
"#;
    let ir = emit_llvm_with_exports(source, &["borrowed", "field", "bound", "local"]);
    for name in ["borrowed", "field", "bound", "local"] {
        let body = function_ir(&ir, name);
        assert!(body.contains("call void @align_rt_json_encode_object("), "{name}:\n{body}");
        assert!(!body.contains(" = load %Row") && !body.contains(" = load %Inner"), "{name} copies the record:\n{body}");
    }
    let out = build_and_run("owned-json-in-place", source);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        concat!(
            "{\"id\":1,\"name\":\"x\",\"inner\":{\"a\":2,\"name\":\"y\"}}\n",
            "{\"a\":2,\"name\":\"y\"}\n",
            "{\"id\":1,\"name\":\"x\",\"inner\":{\"a\":2,\"name\":\"y\"}}\n",
            "-\n",
            "{\"id\":5,\"name\":\"a\",\"inner\":{\"a\":5,\"name\":\"b\"}} ",
            "{\"id\":6,\"name\":\"a\",\"inner\":{\"a\":5,\"name\":\"c\"}} 6\n",
        )
    );
}
