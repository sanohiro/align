//! An owner which a call takes or writes, beside another argument which views it (plan 493). Each way for a view to become
//! an argument is tried with each way for a call to end or write what is viewed. The same call with a view of something
//! else has to be accepted.

mod common;
use common::*;

/// How the callee takes the owner.
struct Owner {
    name: &'static str,
    /// What a view of it is: a text, or a slice of this.
    view: &'static str,
    parameter: &'static str,
    /// Declares it, its view `v`, and `w`, which views something else.
    declared: &'static str,
    argument: &'static str,
}

const OTHER_TEXT: &str = "  w: str := \"zz\"\n";
const OTHER_NUMBERS: &str = "  zs := [3].to_array()\n  w: slice<i64> := zs\n";
const OTHER_BYTES: &str = "  zs := buffer.filled(2, 1 as u8)\n  w: slice<u8> := zs.bytes()\n";

const OWNERS: &[Owner] = &[
    Owner { name: "a text which moves", view: "str", parameter: "a: string", declared: "  t := \"abc\".clone()\n  v: str := t[0..2]\n", argument: "t" },
    Owner { name: "an array which moves", view: "slice<i64>", parameter: "a: array<i64>", declared: "  t := [1, 2].to_array()\n  v: slice<i64> := t[0..1]\n", argument: "t" },
    Owner { name: "a buffer which moves", view: "slice<u8>", parameter: "a: buffer", declared: "  t := buffer.filled(2, 7 as u8)\n  v: slice<u8> := t.bytes()\n", argument: "t" },
    Owner { name: "a record which moves", view: "str", parameter: "a: R", declared: "  t := R { s: \"abc\".clone(), n: 1 }\n  v: str := t.s[0..2]\n", argument: "t" },
    Owner { name: "a field which moves", view: "str", parameter: "a: string", declared: "  t := R { s: \"abc\".clone(), n: 1 }\n  v: str := t.s[0..2]\n", argument: "t.s" },
    Owner { name: "an array which is written", view: "slice<i64>", parameter: "borrow mut a: array<i64>", declared: "  mut t := [1, 2].to_array()\n  v: slice<i64> := t[0..1]\n", argument: "t" },
    Owner { name: "a fixed array which is written", view: "slice<i64>", parameter: "borrow mut a: [i64; 2]", declared: "  mut t := [1, 2]\n  v: slice<i64> := t[0..1]\n", argument: "t" },
    Owner { name: "a buffer which is written", view: "slice<u8>", parameter: "borrow mut a: buffer", declared: "  mut t := buffer.filled(2, 7 as u8)\n  v: slice<u8> := t.bytes()\n", argument: "t" },
    Owner { name: "a record which is written", view: "str", parameter: "borrow mut a: R", declared: "  mut t := R { s: \"abc\".clone(), n: 1 }\n  v: str := t.s[0..2]\n", argument: "t" },
];

/// The type of the other parameter with `T` for the view, what the callee reads of it, and the argument with `X` for the
/// view which is in question.
const WAYS: &[(&str, &str, &str)] = &[
    ("T", "b.len()", "X"),
    ("T", "b.len()", "if c { X } else { w }"),
    ("T", "b.len()", "if c { w } else { X }"),
    ("T", "b.len()", "match held { Some(k) => k, None => w }"),
    ("T", "b.len()", "match none { Some(k) => k, None => X }"),
    ("T", "b.len()", "held else { w }"),
    ("T", "b.len()", "none else { X }"),
    ("T", "b.len()", "{ k := X\n k }"),
    ("T", "b.len()", "{ k := X\n k[0..1] }"),
    ("T", "b.len()", "{ mut k := w\n k = X\n k }"),
    ("T", "b.len()", "{ mut k := w\n if c { k = X }\n k }"),
    ("T", "b.len()", "{ mut k := w\n mut i := 0\n loop { if i == 2 { break }\n k = X\n i = i + 1 }\n k }"),
    ("T", "b.len()", "same(X)"),
    ("T", "b.len()", "pick(w, X)"),
    ("T", "b.len()", "{ k := V { v: X, n: 1 }\n k.v }"),
    ("T", "b.len()", "{ mut k := V { v: w, n: 1 }\n k.v = X\n k.v }"),
    ("T", "b.len()", "{ k := [V { v: X, n: 1 }, V { v: w, n: 1 }]\n k[0].v }"),
    ("T", "b.len()", "{ k := [V { v: X, n: 1 }].to_array()\n k[0].v }"),
    ("T", "b.len()", "match ok(X) { Ok(k) => k, Err(_) => w }"),
    ("T", "b.len()", "{ k := Some(V { v: X, n: 1 })\n match k { Some(j) => j.v, None => w } }"),
    ("T", "b.len()", "if c { { k := X\n match Some(k) { Some(j) => j, None => w } } } else { w }"),
    ("V", "b.v.len()", "V { v: X, n: 1 }"),
    ("V", "b.v.len()", "{ mut k := V { v: w, n: 1 }\n k.v = X\n k }"),
    ("V", "b.v.len()", "if c { V { v: w, n: 1 } } else { V { v: X, n: 2 } }"),
    ("Option<T>", "match b { Some(k) => k.len(), None => 0 }", "Some(X)"),
    ("Option<T>", "match b { Some(k) => k.len(), None => 0 }", "held"),
    ("Option<T>", "match b { Some(k) => k.len(), None => 0 }", "if c { none } else { Some(X) }"),
    // Of texts only: these hold no slices.
    ("str", "b.len()", "{ k := (1, X)\n k.1 }"),
    ("str", "b.len()", "{ k := [w, X]\n k[1] }"),
    ("str", "b.len()", "{ mut k := [w, w]\n k[0] = X\n k[0] }"),
    ("str", "b.len()", "{ mut k := w\n give(k, X)\n k }"),
    ("str", "b.len()", "{ k := E.A(X)\n match k { A(j) => j, B => w } }"),
];

fn program(owner: &Owner, way: &(&str, &str, &str), view: &str, view_first: bool, by_value: bool) -> String {
    let (parameter, read, argument) = way;
    let text = owner.view;
    let other = match text {
        "str" => OTHER_TEXT,
        "slice<u8>" => OTHER_BYTES,
        _ => OTHER_NUMBERS,
    };
    let mut parameters = [format!("b: {}", parameter.replace('T', text)), owner.parameter.to_string()];
    let mut arguments = [argument.replace('X', view), owner.argument.to_string()];
    if !view_first {
        parameters.reverse();
        arguments.reverse();
    }
    let texts = if text == "str" { "E { A(str), B }\nfn give(borrow mut x: str, y: str) { x = y }\n" } else { "" };
    let (name, callee) = if by_value { ("h", "  h := g\n") } else { ("g", "") };
    format!(
        "R {{ s: string, n: i64 }}
V {{ v: {text}, n: i64 }}
{texts}fn same(x: {text}) -> {text} = x
fn pick(x: {text}, y: {text}) -> {text} = if x.len() > 1 {{ y }} else {{ x }}
fn ok(x: {text}) -> Result<{text}, Error> = Ok(x)
fn g({}) -> i64 = {read}
fn main() -> i32 {{
  c := true
{}{other}  held: Option<{text}> := Some({view})
  none: Option<{text}> := None
{callee}  print({name}({}))
  return 0
}}
",
        parameters.join(", "),
        owner.declared,
        arguments.join(", "),
    )
}

#[test]
fn no_argument_views_what_another_one_ends() {
    let mut wrong = Vec::new();
    let mut calls = 0;
    for owner in OWNERS {
        for way in WAYS.iter().filter(|way| way.0 != "str" || owner.view == "str") {
            for (view_first, by_value) in [(true, false), (false, false), (true, true), (false, true)] {
                // A function with one of these has no value.
                if by_value && (owner.parameter.contains("; 2]") || way.0.starts_with("Option")) {
                    continue;
                }
                calls += 1;
                let about = format!("{}, `{}`, view first: {view_first}, function value: {by_value}", owner.name, way.2);
                let apart = check_diagnostics("argument-views", &program(owner, way, "w", view_first, by_value));
                if apart.contains("error") {
                    wrong.push(format!("refused: {about}: {apart}"));
                }
                let beside = check_diagnostics("argument-views", &program(owner, way, "v", view_first, by_value));
                if !(beside.contains("moves an owner") || beside.contains("aliases argument") || beside.contains("value snapshot was invalidated")) {
                    wrong.push(format!("accepted: {about}: {beside}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} of {calls}:\n{}", wrong.len(), wrong.join("\n"));
    assert_eq!(calls, 950, "plan 493 has the number");
}
