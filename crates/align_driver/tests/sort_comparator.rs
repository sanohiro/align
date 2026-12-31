//! Plan208: stable, sequential comparator calls share the ordinary Copy sort storage.
#![cfg(unix)]
#[path = "helpers/owned_fixture.rs"]
mod owned_fixture;
mod common;
use common::*;

fn ints(values: &[i64]) -> String {
    format!("[{}]", values.iter().map(i64::to_string).collect::<Vec<_>>().join(","))
}

const ORDERING: &str = r#"module ordering
pub fn before<T: Ord>(a: T, b: T) -> bool = a < b
pub fn integer(a:i64,b:i64)->bool = before(a,b)
pub fn character(a:char,b:char)->bool = before(a,b)
pub fn text(a:str,b:str)->bool = before(a,b)
pub fn floating(a:f64,b:f64)->bool = before(a,b)
pub fn sorted(xs: slice<i64>) -> array<i64> = xs.sort_by(integer)
pub fn stable(xs: slice<i64>) -> array<i64> = xs.sort_by(fn a: i64, b: i64 { a % 7 < b % 7 })
pub fn agrees(xs: slice<i64>, expected: slice<i64>) -> bool {
  result := sorted(xs)
  if result.len() != expected.len() { return false }
  mut i := 0
  loop { if i == result.len() { break }; if result[i] != expected[i] { return false }; i = i + 1 }
  return true
}
pub fn permutation(xs: slice<i64>, cyclic: bool) -> bool {
  result := xs.sort_by(fn a: i64, b: i64 { if cyclic { (a % 3 + 1) % 3 == b % 3 } else { true } })
  normalized := result.sort()
  if normalized.len() != xs.len() { return false }
  mut i := 0
  loop { if i == xs.len() { break }; if normalized[i] != i { return false }; i = i + 1 }
  return true
}
"#;

fn comparator_sort_order_and_stability_body() {
    if !backend_available() { return; }
    let mut source = String::from("module main\nimport ordering\nfn main() {\n");
    let mut expected = String::new();
    for n in [0, 1, 2, 31, 32, 33, 63, 64, 65, 129] {
        let values: Vec<_> = (0..n).map(|i| (i * 37 + 11) % 19 - 9).collect();
        let mut ordered = values.clone();
        ordered.sort();
        let view = |xs: &[i64]| if xs.is_empty() { "[0][0..0]".to_string() } else { format!("{}[..]", ints(xs)) };
        for input in [values, ordered.clone(), ordered.iter().rev().copied().collect()] {
            source.push_str(&format!("print(ordering.agrees({}, {}))\n", view(&input), view(&ordered)));
            expected.push_str("true\n");
        }
        let ids: Vec<_> = (0..n).collect();
        for cyclic in [false, true] {
            source.push_str(&format!("print(ordering.permutation({}, {cyclic}))\n", view(&ids)));
            expected.push_str("true\n");
        }
    }
    let ids: Vec<_> = (0..129).rev().collect();
    let mut stable = ids.clone();
    stable.sort_by_key(|i| i % 7);
    source.push_str(&format!("stable := ordering.stable({}[..])\n", ints(&ids)));
    for (i, value) in stable.iter().enumerate() {
        source.push_str(&format!("print(stable[{i}] == {value})\n"));
        expected.push_str("true\n");
    }
    source.push_str(r#"  text := "zab"
  starts := [0, 1, 2]
  ends := [1, 2, 3]
  // Real Request27 shape: compare borrowed spans using index values and Copy captures.
  spans := [0, 2, 1].sort_by(fn a: i64, b: i64 { text[starts[a]..ends[a]] < text[starts[b]..ends[b]] })
  print(spans[0]); print(spans[1]); print(spans[2])
  labels := ["b", "a", "a", "b"]
  weights := [1, 2, 1, 0]
  multi := [0, 1, 2, 3].sort_by(fn a: i64, b: i64 { if labels[a] == labels[b] { weights[a] < weights[b] } else { labels[a] < labels[b] } })
  print(multi[0]); print(multi[1]); print(multi[2]); print(multi[3])
  flags := [true, false, true].sort_by(fn a: bool, b: bool { !a && b })
  print(flags[0]); print(flags[1]); print(flags[2])
  letters := ['中', 'a', 'é'].sort_by(ordering.character)
  print(letters[0]); print(letters[1]); print(letters[2])
  words := ["z", "a\0b", "a", "é"].sort_by(ordering.text)
  print(words[0]); print(words[1]); print(words[2]); print(words[3])
  numbers := [2.5, -0.5, 1.0].sort_by(ordering.floating)
  print(numbers[0] == -0.5); print(numbers[2] == 2.5)
  nan := 0.0 / 0.0
  floats := [nan, 2.0, -1.0].sort_by(fn a: f64, b: f64 { if a != a { false } else { if b != b { true } else { a < b } } })
  print(floats[0] == -1.0); print(floats[1] == 2.0); print(floats[2] != floats[2])
  arena {
    stages := [3, 0, 2, 1].where(fn n { n > 0 }).map(fn n { n * 2 }).sort_by(fn a, b { a > b })
    print(stages[0]); print(stages[2])
    again := stages.sort_by(ordering.integer)
    print(again[0]); print(again[2])
  }
}
"#);
    expected.push_str("1\n2\n0\n2\n1\n3\n0\nfalse\ntrue\ntrue\na\né\n中\na\na\0b\nz\né\ntrue\ntrue\ntrue\ntrue\ntrue\n6\n2\n2\n6\n");
    let files = [("main.align", source.as_str()), ("ordering.align", ORDERING)];
    for output in [build_and_run_multi("comparator-whole", &files, "main.align"),
        build_per_unit_multi("comparator-units", &files, "main.align").link_and_run()] {
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    }
    // The cached frontend must retain imported generic comparator instances and lifted captures.
    let project = Proj::new("comparator-cache", &files, "main.align");
    let entry = project.dir.join("main.align");
    let cache = project.cache();
    for round in 0..2 {
        let mut map = SourceMap::new();
        let mut built = align_driver::build_package(&mut map, entry.to_str().unwrap(), &source, &cache, align_driver::UnitReuse::Allowed);
        assert!(!built.diags.has_errors(), "{}", align_driver::format_diagnostics(&map, &built.diags));
        assert_eq!(built.units.len(), 2);
        let mut objects = Vec::new();
        let mut libraries = Vec::new();
        for index in 0..built.units.len() {
            assert_eq!(built.units[index].frontend.as_ref().unwrap().hit, round == 1);
            let mir = built.materialize(index).unwrap();
            assert!(!mir.fns.is_empty());
            if round == 1 {
                let object = project.dir.join(format!("cached-{index}.o"));
                emit_object_file(mir, &object, BuildTarget::Baseline, Profile::Release, &[], false).unwrap();
                objects.push(object);
                for library in &mir.link_libs {
                    if !libraries.contains(library) { libraries.push(library.clone()); }
                }
            }
        }
        if round == 1 {
            let binary = project.dir.join("cache-hit");
            link_objects(&align_driver::CDriver::default(), &objects.iter().map(|p| p.as_path()).collect::<Vec<_>>(), &binary, &libraries, Profile::Release).unwrap();
            let output = std::process::Command::new(binary).output().unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
        }
    }
}

fn sort_comparator_effects_body() {
    let helpers = r#"module ordering
pub fn noisy(a: i64, b: i64) -> bool { print(a); print(b); return a < b }
pub fn compare(a: i64, b: i64) -> bool = noisy(a, b)
"#;
    let mut source = String::from("module main\nimport ordering\nfn main() {\n");
    let values: Vec<_> = (1..=64).chain([0]).collect();
    source.push_str(&format!("sorted := {}.map(fn n {{ print(n + 100); n }}).sort_by(ordering.compare)\nprint(sorted[0]); print(sorted[64])\n", ints(&values)));
    source.push_str("empty := [0][0..0].sort_by(ordering.compare)\none := [5].sort_by(ordering.compare)\nprint(empty.len()); print(one[0])\n}\n");
    let mut expected = values.iter().map(|v| format!("{}\n", v + 100)).collect::<String>();
    // Two increasing runs. The first pass repeatedly compares 33 against the left
    // head. The return pass takes the trailing singleton in one comparison.
    for i in (2..=32).chain(34..=64) { expected.push_str(&format!("{i}\n{}\n", i - 1)); }
    for i in 1..=32 { expected.push_str(&format!("33\n{i}\n")); }
    expected.push_str("0\n1\n0\n64\n0\n5\n");
    if backend_available() {
        let files = [("main.align", source.as_str()), ("ordering.align", helpers)];
        for output in [build_and_run_multi("comparator-trace", &files, "main.align"), build_per_unit_multi("comparator-trace-unit", &files, "main.align").link_and_run()] {
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
        }
    }
    for body in [
        "[n, 0].sort_by(ordering.compare)",
        "[n, 0].sort_by(fn a, b { print(a); a < b })",
        "[n, 0].sort_by(fn a, b { f := callback; f(a) < f(b) })",
    ] {
        let source = format!("module main\nimport ordering\nfn noisy(n:i64)->i64 {{ print(n); return n }}\nfn work(n:i64)->i64 {{ callback := noisy; sorted := {body}; return sorted[0] }}\nfn main() {{ print([1,2].par_map(work).sum()) }}");
        let checked = diff_check_multi("comparator-parallel-effect", &[("main.align", &source), ("ordering.align", helpers)], "main.align");
        assert!(checked.whole_errors && checked.per_unit_errors, "{}\n{}", checked.whole_diags, checked.per_unit_diags);
        assert!(checked.whole_diags.contains("Pure") && checked.per_unit_diags.contains("Pure"), "{}\n{}", checked.whole_diags, checked.per_unit_diags);
    }
}

fn sort_comparator_domain_body() {
    for source in [
        "fn main() { x := [1,2].sort_by() }",
        "fn main() { x := [1,2].sort_by(fn a { true }) }",
        "fn main() { x := [1,2].sort_by(fn a,b { a + b }) }",
        "fn wrong(a:i64,b:str)->bool = true\nfn main() { x := [1,2].sort_by(wrong) }",
        "fn wrong(borrow a:i64,b:i64)->bool = a < b\nfn main() { x := [1,2].sort_by(wrong) }",
        "fn wrong(a:i64,borrow b:i64)->bool = a < b\nfn main() { x := [1,2].sort_by(wrong) }",
        "import core.json\nRow { value:i64 }\nfn main() { rows:json.scanner<Row>:=json.scan(\"[]\"); x:=rows.value.sort_by(fn a,b { a < b }) }",
        "fn bad(xs:array<string>) { x := xs.sort_by(fn a,b { true }) }\nfn main() {}",
        "Row { value:str }\nfn main() { x := [Row { value:\"view\" }].sort_by(fn a,b { true }) }",
        "fn main() { x := missing.sort_by(fn a,b { true }) }",
    ] {
        let checked = diff_check_multi("comparator-invalid", &[("main.align", source)], "main.align");
        assert!(checked.whole_errors && checked.per_unit_errors, "{source}\n{}\n{}", checked.whole_diags, checked.per_unit_diags);
    }
}

fn comparator_sort_lifetimes_and_control_body() {
    let terminal = "sort_by(fn a:str,b:str { a < b })";
    for source in [
        format!("fn bad()->array<str> {{ owner:=\"text\".clone(); return [owner.trim()].{terminal} }}\nfn main() {{}}"),
        format!("fn bad()->array<str> {{ owner:=\"text\".clone(); view:str:=owner; return [1,2].map(fn n:i64 {{ view }}).{terminal} }}\nfn main() {{}}"),
        format!("fn main() {{ mut owner:=\"text\".clone(); sorted:=[owner.trim()].{terminal}; owner=\"new\".clone(); print(sorted[0]) }}"),
        format!("fn take(s:string) {{}}\nfn main() {{ owner:=\"text\".clone(); sorted:=[owner.trim()].{terminal}; take(owner); print(sorted[0]) }}"),
        format!("fn main() {{ mut source:=[\"z\",\"a\"].to_array(); sorted:=source[..].{terminal}; source=[\"x\"].to_array(); print(sorted[0]) }}"),
        format!("fn take(s:string) {{}}\nfn main() {{ owner:=\"text\".clone(); mut source:=[owner.trim()].to_array(); sorted:=source.{terminal}; source=[\"x\"].to_array(); take(owner); print(sorted[0]) }}"),
        format!("fn main() {{ mut builder:array_builder<string>:=array_builder(); builder.push(\"z\".clone()); mut owners:=builder.build(); sorted:=[owners[0]].{terminal}; owners.truncate(0); print(sorted[0]) }}"),
        format!("fn main() {{ mut keep:=[\"static\"].{terminal}; loop {{ owner:=\"text\".clone(); keep=[owner.trim()].{terminal}; break }}; print(keep[0]) }}"),
        format!("fn bad()->array<str> = arena {{ [\"x\"].{terminal} }}\nfn main() {{}}"),
        "fn main() { mut saved:=[\"static\"]; { owner:=\"local\".clone(); view:str:=owner; target:=saved[..]; sorted:=[view,\"a\"].sort_by(fn a:str,b:str { mut destination:=target; destination[0]=a; a < b }); }; print(saved[0]) }".to_string(),
    ] {
        let checked = diff_check_multi("comparator-borrow", &[("main.align", &source)], "main.align");
        assert!(checked.whole_errors && checked.per_unit_errors, "{source}\n{}\n{}", checked.whole_diags, checked.per_unit_diags);
        assert!(checked.whole_diags.contains("borrow") || checked.whole_diags.contains("arena"), "{}", checked.whole_diags);
    }
    let source = r#"module main
fn before(a:str,b:str)->bool = a < b
fn sorted(xs:slice<str>)->array<str> = xs.sort_by(before)
fn result(xs:slice<str>)->Result<array<str>,Error> = Ok(sorted(xs))
fn independent()->array<i64> {
  owner := "local".clone()
  view:str := owner
  return [3,1,2].sort_by(fn a,b { if view.len() > 0 { a < b } else { a > b } })
}
fn early(flag:bool)->i64 {
  source := [3,2,1]
  result := (if flag { return 7 } else { source[..] }).sort_by(fn a,b { print("unexpected"); a < b })
  return result[0]
}
fn main()->Result<(),Error> {
  print(early(true))
  owner := "text".clone()
  source := [owner.trim(),"alpha"]
  selected := if true { sorted(source[..]) } else { sorted(source[..]) }
  tried := result(source[..]).map_err(fn e:Error { e })?
  fallback := result(source[..]) else { return Err(Error.Invalid) }
  optional:Option<array<str>> := Some(sorted(source[..]))
  matched := match optional { Some(value)=>value, None=>sorted(source[..]) }
  mut replacement := ["before"].sort_by(before)
  replacement = source.sort_by(before)
  loop { repeated := replacement.sort_by(before); print(repeated[0]); break }
  print(selected[0]); print(tried[0]); print(fallback[0]); print(matched[0])
  print(independent()[0])
  return Ok(())
}
"#;
    if backend_available() {
        let files = [("main.align", source)];
        for output in [build_and_run_multi("comparator-control", &files, "main.align"), build_per_unit_multi("comparator-control-unit", &files, "main.align").link_and_run()] {
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            assert_eq!(String::from_utf8_lossy(&output.stdout), "7\nalpha\nalpha\nalpha\nalpha\nalpha\n1\n");
        }
    }
}

// Require the counter-enabled runtime archive used by the existing sort allocation owners.
const _: extern "C" fn() -> i64 = align_runtime::align_rt_alloc_count;
const _: extern "C" fn() -> i64 = align_runtime::align_rt_free_count;

fn comparator_sort_scratch_and_drop_body() {
    if !backend_available() { return; }
    let values: Vec<_> = (0..401).map(|i| i * 37 % 401).collect();
    // Beside the result: nothing for the runtime, one buffer for merges and for splitting (plan 482), and one after the
    // other for a comparator which is no order, with which each split takes one element away. Elements which are 1 and 32
    // apart, at which it looks first, differ by 37 and 19.
    for (comparator, buffers) in [
        ("a < b", [0, 0, 0, 0]),
        ("a < b && 1 / one == 1", [0, 0, 1, 1]),
        ("a % 1000 < b % 1000", [0, 0, 1, 1]),
        ("if (a - b) * (a - b) == 37 * 37 || (a - b) * (a - b) == 19 * 19 { a % 3 == 0 } else { a != b }", [0, 0, 1, 2]),
    ] {
        let source = format!(r#"extern "C" fn align_rt_alloc_count()->i64
extern "C" fn align_rt_free_count()->i64
fn exercise(xs:slice<i64>,one:i64)->i64 {{
  sorted := xs.sort_by(fn a:i64,b:i64 {{ {comparator} }})
  return sorted[0] + sorted.len()
}}
fn measure(xs:slice<i64>,buffers:i64) {{
  before_alloc := unsafe {{ align_rt_alloc_count() }}
  before_free := unsafe {{ align_rt_free_count() }}
  first := exercise(xs,1)
  allocated := unsafe {{ align_rt_alloc_count() }} - before_alloc
  freed := unsafe {{ align_rt_free_count() }} - before_free
  print(first >= xs.len()); print(allocated - 1 - buffers); print(freed - allocated)
}}
fn main() {{
  xs := {}
  measure(xs[0..1],{}); measure(xs[0..32],{}); measure(xs[0..33],{}); measure(xs[..],{})
}}
"#, ints(&values), buffers[0], buffers[1], buffers[2], buffers[3]);
        let output = build_and_run("comparator-scratch", &source);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(String::from_utf8_lossy(&output.stdout), "true\n0\n0\n".repeat(4), "{comparator}");
    }
}

fn comparator_capture_write_authority_body() {
    let legal = r#"fn write(out values:slice<i64>,n:i64) { values[0] = n }
fn main() {
  sorted := [3,1,2].sort_by(fn a,b { mut output := [0]; write(output,a); output[0] < b })
  print(sorted[0]); print(sorted[1])
}
"#;
    let checked = diff_check_multi("comparator-independent-write", &[("main.align", legal)], "main.align");
    assert!(!checked.whole_errors && !checked.per_unit_errors, "{}\n{}", checked.whole_diags, checked.per_unit_diags);
    let illegal = r#"fn write(out values:slice<u8>) { values[0] = 122 }
fn main()->Result<(),Error> {
  mut bytes:[u8;1] := [97]
  view := bytes[..]
  text := view.as_str()?
  sorted := [text,"a"].sort_by(fn a:str,b:str { mut captured:=view; write(captured); a < b })
  print(sorted[0])
  return Ok(())
}
"#;
    for source in [
        illegal.to_string(),
        illegal.replace("sort_by(fn a:str,b:str { mut captured:=view; write(captured); a < b })", "sort_by_key(fn a:str { mut captured:=view; write(captured); a })"),
        illegal.replace("sort_by(fn a:str,b:str { mut captured:=view; write(captured); a < b })", "map(fn a:str { mut captured:=view; write(captured); a }).to_array()"),
        illegal.replace("[text,\"a\"].sort_by(fn a:str,b:str { mut captured:=view; write(captured); a < b })", "[1,2].sort_by(fn a,b { mut captured:=view; write(captured); text.len() > a - b })"),
    ] {
        let checked = diff_check_multi("comparator-source-write", &[("main.align", &source)], "main.align");
        assert!(checked.whole_errors && checked.per_unit_errors, "{source}\n{}\n{}", checked.whole_diags, checked.per_unit_diags);
        for diagnostics in [&checked.whole_diags, &checked.per_unit_diags] {
            assert!(diagnostics.contains("read-only"), "{diagnostics}");
        }
    }
    if backend_available() {
        let output = build_and_run("comparator-independent-write-run", legal);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(String::from_utf8_lossy(&output.stdout), "1\n2\n");
    }
}

/// Nobody can tell how often such a comparator is called, so another procedure sorts (plan 482). `1 / one` may stop
/// the program, so with it the fixed one does, and must give the same.
const UNOBSERVED: &str = r#"
Row { k: i64, id: i64 }
Wide { id: i64, k: i64, rest: [i64; 6] }
fn next(seed: i64) -> i64 = (seed * 1103515245 + 12345) % 2147483648
fn key(shape: i64, i: i64, n: i64, seed: i64) -> i64 {
  if shape == 0 { return seed / 8 }
  if shape == 1 { return seed / 8 % 5 }
  if shape == 2 { return i / 3 }
  if shape == 3 { return -i }
  if shape == 4 { return if i * 2 < n { i } else { n - i } }
  if shape == 5 { return if seed / 8 % 6 == 0 { seed % 64 } else { i } }
  if shape == 6 { return i * 4 + seed / 8 % 16 }
  if shape == 7 { return seed / 8 % 16 - i * 4 }
  return 7
}
fn rows(shape: i64, n: i64) -> array<Row> {
  mut out: array_builder<Row> := array_builder(n)
  mut seed := shape * 77 + n
  mut i := 0
  loop {
    if i >= n { break }
    seed = next(seed)
    out.push(Row { k: key(shape, i, n, seed), id: i })
    i = i + 1
  }
  return out.build()
}
fn same(xs: slice<Row>, ys: slice<Row>) -> bool {
  if xs.len() != ys.len() { return false }
  mut i := 0
  loop {
    if i == xs.len() { return true }
    if xs[i].k != ys[i].k || xs[i].id != ys[i].id { return false }
    i = i + 1
  }
  return true
}
// Whether each number below `xs.len()` is there once.
fn is_permutation(xs: slice<Row>) -> bool {
  ids := xs.map(fn r { r.id }).sort()
  mut i := 0
  loop {
    if i == ids.len() { return true }
    if ids[i] != i { return false }
    i = i + 1
  }
  return true
}
fn wrong(name: str, shape: i64, n: i64) { print(template "{name} {shape} {n}") }
fn check(shape: i64, n: i64, one: i64) {
  xs := rows(shape, n)
  up := xs.sort_by(fn a, b { a.k < b.k })
  if !same(up, xs.sort_by(fn a, b { a.k < b.k && 1 / one == 1 })) { wrong("up", shape, n) }
  if !same(up, xs.sort_by_key(fn r { r.k })) { wrong("key", shape, n) }
  if !same(xs.sort_by(fn a, b { b.k < a.k }), xs.sort_by(fn a, b { b.k < a.k && 1 / one == 1 })) { wrong("down", shape, n) }
  // Equal elements stand before each other, so their order comes from what is compared when.
  if !same(xs.sort_by(fn a, b { a.k <= b.k }), xs.sort_by(fn a, b { a.k <= b.k && 1 / one == 1 })) { wrong("equal", shape, n) }
  if !same(
    xs.sort_by(fn a, b { a.k % 4 > b.k % 4 || (a.k % 4 == b.k % 4 && a.id > b.id) }),
    xs.sort_by(fn a, b { (a.k % 4 > b.k % 4 || (a.k % 4 == b.k % 4 && a.id > b.id)) && 1 / one == 1 })) { wrong("two", shape, n) }
  if !same(
    xs.sort_by(fn a, b { if a.k * one == b.k { false } else { a.k as f64 > b.k as f64 } }),
    xs.sort_by(fn a, b { 1 / one == 1 && a.k > b.k })) { wrong("capture", shape, n) }
  wide := xs[..].map(fn r { Wide { id: r.id, k: r.k, rest: [r.id, 1, 2, 3, 4, r.k] } }).sort_by(fn a, b { a.k < b.k })
  if !same(up, wide.map(fn r { Row { k: r.rest[5], id: r.rest[0] } }).to_array()) { wrong("wide", shape, n) }
  // No orders.
  if !is_permutation(xs.sort_by(fn a, b { (a.k + a.id) % 3 == b.k % 2 })) { wrong("odd", shape, n) }
  // Nearly every element stands before every other, so each pivot takes only itself away. The look at the start sees
  // elements which are 1 and 32 apart.
  if !is_permutation(xs.sort_by(fn a, b {
    if (a.id - b.id) * (a.id - b.id) == 1 || (a.id - b.id) * (a.id - b.id) == 1024 { a.id % 3 == 0 } else { a.id != b.id }
  })) { wrong("bad", shape, n) }
}
fn longest_first(a: str, b: str) -> bool = a.len() > b.len()
fn highest_first(a: i64, b: i64) -> bool = a > b
fn floats(n: i64, one: i64) {
  source := rows(1, n)
  xs := source.map(fn r { if r.k == 2 { 0.0 } else { if r.k == 3 { -0.0 } else { r.k as f64 } } }).to_array()
  high := xs.sort_by(fn a, b { a > b })
  fixed := xs.sort_by(fn a, b { a > b && 1 / one == 1 })
  low := xs.sort_by(fn a, b { b > a })
  again := xs.sort_by(fn a, b { a < b && 1 / one == 1 })
  mut i := 0
  loop {
    if i == n { break }
    if high[i].to_bits() != fixed[i].to_bits() || low[i].to_bits() != again[i].to_bits() { wrong("floats", i, n) }
    i = i + 1
  }
}
fn main() -> i32 {
  lengths := [0, 1, 2, 31, 32, 33, 34, 64, 255, 256, 257, 700, 3000]
  mut at := 0
  loop {
    if at == lengths.len() { break }
    mut shape := 0
    loop {
      if shape == 9 { break }
      check(shape, lengths[at], 1)
      shape = shape + 1
    }
    floats(lengths[at], 1)
    at = at + 1
  }
  words := ["b", "", "ab", "b", "a"].sort_by(fn a, b { a > b })
  print(template "{words[0]},{words[1]},{words[2]},{words[3]},{words[4]}")
  letters := ['b', 'é', 'a'].sort_by(fn a, b { b <= a })
  print(letters[0])
  small := [3 as u8, 200, 7].sort_by(fn a, b { a >= b })
  print(small[0])
  print(["a", "abc", "ab"].sort_by(longest_first)[0])
  print([3, 200, 7].sort_by(highest_first)[1])
  return 0
}
"#;

#[test]
fn a_comparator_which_nobody_can_observe_gives_the_same_order() {
    if !backend_available() { return; }
    let output = build_and_run("comparator-unobserved", UNOBSERVED);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "b,b,ab,a,\né\n200\nabc\n7\n", "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn comparator_sort_order_and_stability() {
    owned_fixture::run("comparator_sort_order_and_stability", |_| comparator_sort_order_and_stability_body());
}

#[test]
fn sort_comparator_effects() {
    owned_fixture::run("sort_comparator_effects", |_| sort_comparator_effects_body());
}

#[test]
fn sort_comparator_domain() {
    owned_fixture::run("sort_comparator_domain", |_| sort_comparator_domain_body());
}

#[test]
fn comparator_sort_lifetimes_and_control() {
    owned_fixture::run("comparator_sort_lifetimes_and_control", |_| comparator_sort_lifetimes_and_control_body());
}

#[test]
fn comparator_sort_scratch_and_drop() {
    owned_fixture::run("comparator_sort_scratch_and_drop", |_| comparator_sort_scratch_and_drop_body());
}

#[test]
fn comparator_capture_write_authority() {
    owned_fixture::run("comparator_capture_write_authority", |_| comparator_capture_write_authority_body());
}
