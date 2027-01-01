//! Which loops get one check in front, which need none, and which stay as they are. What the programs do is checked in
//! `crates/align_driver/tests/nest_checks.rs`.

use align_lexer::tokenize;
use align_parser::parse_file;
use align_diag::Diagnostics;

use crate::loop_facts::{Analysis, Cfg, LoopDecision};
use crate::{Function, Operand, Program};

const VIEWS: &str = "xs: slice<i64>, bytes: slice<u8>, table: slice<i32>, w: i64, h: i64, n: i64";

fn lowered(source: &str) -> Program {
    let mut diagnostics = Diagnostics::new();
    let ast = parse_file(tokenize(0, source, &mut diagnostics), &mut diagnostics);
    let hir = align_sema::check_file(&ast, &mut diagnostics);
    let messages: Vec<_> = diagnostics.iter().map(|diagnostic| &diagnostic.message).collect();
    assert!(!diagnostics.has_errors(), "{messages:?}\n{source}");
    crate::lower_program(&hir)
}

/// The decisions of `run`, innermost loop first: `V` and `W` for a loop with a check in front, by itself and as a whole,
/// `I` for a loop in one of these, `N` for a loop which needs no checks, and `k` for one which stays as it is.
fn decisions(program: &Program) -> String {
    let of = |decision: &LoopDecision| match decision {
        LoopDecision::Versioned { .. } => 'V',
        LoopDecision::VersionedAsAWhole { .. } => 'W',
        LoopDecision::InVersionedLoop => 'I',
        LoopDecision::NeedsNoChecks => 'N',
        LoopDecision::KeptChecks(_) => 'k',
    };
    program.loop_facts.iter().filter(|function| function.function == "run").flat_map(|function| &function.loops).map(of).collect()
}

/// Each value is made on every way to where it is used.
fn assert_made_before_use(function: &Function) {
    let cfg = Cfg::build(function).expect("blocks");
    let analysis = Analysis::new(function, &cfg).expect("one definition for each value");
    for block in function.blocks.iter().filter(|block| cfg.dominates(function.entry, block.id)) {
        let check = |position: usize, operand: &Operand| {
            if let Some((made, at, _)) = analysis.def(operand) {
                let is_before = if made == block.id { at < position } else { cfg.dominates(made, block.id) };
                assert!(is_before, "{operand:?} of block {made} is used in block {}:\n{}", block.id, crate::print::function_to_string(function));
            }
        };
        for (position, stmt) in block.stmts.iter().enumerate() {
            stmt.visit_operands(&mut |operand: &Operand| check(position, operand));
        }
        block.term.visit_operands(&mut |operand: &Operand| check(block.stmts.len(), operand));
    }
}

/// The loop over `i` from nothing up to a limit, with `body` in it.
fn up_to(limit: &str, body: &str) -> String {
    format!("loop {{ if i >= {limit} {{ break }}; {body}; i = i + 1 }}")
}

#[test]
fn decisions_of_loops() {
    let inner = |body: &str| format!("j = 0; loop {{ if j >= w {{ break }}; {body}; j = j + 1 }}");
    let loops: &[(&str, String, &str)] = &[
        // Of more than one loop.
        ("rows", up_to("h", &inner("sum = sum + xs[i * w + j]")), "VW"),
        ("columns", up_to("w", "j = 0; loop { if j >= h { break }; sum = sum + xs[j * w + i]; j = j + 1 }"), "IW"),
        ("a view of each row", up_to("h", &format!("row := xs[i * w .. i * w + w]; {}", inner("sum = sum + row[j]"))), "VW"),
        ("up to the outer one", up_to("h", "j = 0; loop { if j >= i { break }; sum = sum + xs[j]; j = j + 1 }"), "VW"),
        ("down", up_to("h", "j = w; loop { if j == 0 { break }; j = j - 1; sum = sum + xs[i * w + j] }"), "IW"),
        ("bytes of rows", up_to("h", &inner("out_[i * w + j] = bytes[i * w + j]")), "VW"),
        // Places which are not `a * i + b`.
        ("clamped", up_to("n", "sum = sum + xs[(i - 1).max(0).min(n - 1)]"), "W"),
        ("clamped by the length", up_to("xs.len()", "sum = sum + xs[(i + 1).min(xs.len() - 1)]"), "W"),
        ("a byte", up_to("n", "sum = sum + (table[bytes[i] as i64] as i64)"), "W"),
        ("the rest of a division", up_to("n", "sum = sum + xs[i % 8]"), "W"),
        ("some bits", up_to("n", "sum = sum + xs[i & 7] + xs[((i as u32) >> 30) as i64]"), "W"),
        ("from the end", up_to("n", "sum = sum + xs[n - 1 - i]"), "W"),
        ("until it is the end", "loop { if i == n { break }; sum = sum + xs[i]; i = i + 1 }".into(), "W"),
        ("a step which is not one", "loop { if i >= n { break }; sum = sum + xs[i] + xs[i + 1]; i = i + 2 }".into(), "V"),
        ("only behind a condition", up_to("n", "if i > 0 && i < xs.len() { sum = sum + xs[i - 1] }"), "N"),
        ("only behind one of two", up_to("n", "if i < 1 || i > xs.len() { sum = sum + 1 } else { sum = sum + xs[i - 1] }"), "N"),
        ("an end with two sides", "loop { if i >= n || xs[i] == 0 { break }; sum = sum + xs[i]; i = i + 1 }".into(), "V"),
        ("a small function", up_to("n", "sum = sum + quick(xs[i])"), "V"),
        ("a call now and then", up_to("n", "if xs[i] > 9 { sum = sum + slow(xs[i % n]) }"), "W"),
        // The check in front of it is always false.
        ("one place more than there are", "loop { if i > xs.len() { break }; sum = sum + xs[i]; i = i + 1 }".into(), "V"),
        // Nothing can be wrong.
        ("all of it", up_to("xs.len()", "sum = sum + xs[i]"), "N"),
        ("all of it, by another name", format!("end := xs.len(); {}", up_to("end", "sum = sum + xs[i]")), "N"),
        ("all but the last", format!("last := xs.len() - 1; {}", up_to("last", "sum = sum + xs[i + 1] - xs[i]")), "N"),
        ("some of it again", up_to("xs.len()", "j = i; loop { if j >= xs.len() { break }; sum = sum + xs[j] - xs[i]; j = j + 1 }"), "NN"),
        ("with a call in each round", up_to("xs.len()", "sum = sum + slow(xs[i])"), "N"),
        ("compared behind a call", "loop { bump(i); if i < 0 || i >= xs.len() { break }; sum = sum + xs[i]; i = i + 1 }".into(), "N"),
        ("the rest by what may not be", up_to("h", &inner("sum = sum + xs[((i as u64) % (w as u64)) as i64]")), "IW"),
        // They stay as they are.
        ("a call between the comparison and the place", "loop { if i < 0 || i >= xs.len() { break }; bump(i); sum = sum + xs[i]; i = i + 1 }".into(), "k"),
        ("a call between two loads", up_to("n", "j = i; sum = sum + xs[j - { bump(j); j }]"), "k"),
        ("a number which may be negative again", up_to("n", "place := (i - w) as u64 as i64; if place < xs.len() { sum = sum + xs[place] }"), "k"),
        ("a place from the memory", up_to("n", "sum = sum + xs[xs[i]]"), "k"),
        ("a place which grows with the sum", up_to("n", "sum = sum + xs[sum]"), "k"),
        ("a place which may be too large to compute", up_to("n", "sum = sum + xs[i * i * i * i * i]"), "k"),
        ("a step between the comparison and the place", "loop { if i >= xs.len() { break }; i = i + 1; sum = sum + xs[i] }".into(), "k"),
        ("a call in each round", up_to("n", "sum = sum + slow(xs[i % n])"), "k"),
        ("another view in each round", format!("mut view := xs; {}", up_to("n", "sum = sum + view[i]; view = view[0 .. n - 1]")), "k"),
        ("a place which another loop made", "loop { j = n * 2; if i >= n { break }; sum = sum + xs[i * 2]; i = i + 1 }; loop { if j >= h { break }; sum = sum + xs[(j - 1).max(0)]; j = j + 1 }".into(), "WW"),
    ];
    let mut wrong = Vec::new();
    for (name, body, expected) in loops {
        let program = lowered(&format!(
            "fn quick(x: i64) -> i64 = x ^ 5\nfn bump(borrow mut at: i64) {{ at = at + 9 }}\nfn slow(x: i64) -> i64 {{ mut left := x; loop {{ if left < 9 {{ return left }}; left = left / 3 }} }}\n\
             fn run({VIEWS}, out out_: slice<u8>) -> i64 {{ mut sum := 0; mut i := 0; mut j := 0; {body}; return sum + j }}"
        ));
        program.fns.iter().for_each(assert_made_before_use);
        let found = decisions(&program);
        if found != *expected {
            wrong.push(format!("{name}: {found} and not {expected}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Plan 498. Which views a copied nest has asked to be apart: the written ones, and then those which are only read.
#[test]
fn views_which_are_set_apart() {
    let nest = |body: &str| up_to("h", &format!("j = 0; loop {{ if j >= w {{ break }}; {body}; j = j + 1 }}"));
    for (name, body, expected) in [
        ("one is written", nest("ys[i * w + j] = ys[i * w + j] + xs[j] * zs[i]"), "[5] of [0, 1]"),
        ("two are written", nest("ys[i * w + j] = xs[j]; us[j] = xs[i]"), "[4, 5] of [0]"),
        // It is allocated here, which tells LLVM the same.
        ("an array of the function", format!("mine := xs.to_array(); {}", nest("ys[i * w + j] = mine[j]")), ""),
        ("none is written", nest("sum = sum + xs[i * w + j] * zs[j]"), ""),
        ("there is no other one", nest("ys[i * w + j] = ys[j] + 1"), ""),
        // LLVM asks by itself.
        ("one loop", up_to("h", "ys[i] = ys[i] + xs[i] * zs[i]"), ""),
        // It is another place in the next round of the loop around them.
        ("a view for each round", up_to("n", &format!("mut row := ys[i * w .. i * w + w]; {}", "j = 0; loop { if j >= w { break }; k = 0; loop { if k >= h { break }; row[j] = row[j] + xs[k]; k = k + 1 }; j = j + 1 }")), ""),
        ("one which changes", format!("mut view := xs; {}; view = zs; i = 0; {}", nest("ys[j] = view[i]"), nest("ys[j] = view[i]")), ""),
        ("a view behind the loop", up_to("h", &format!("j = 0; {}; if zs[i] == 7 {{ v := ys[n .. n + 4]; a := v[0]; ys[0] = a + i; return a + v[0] }}", "loop { if j >= w { break }; ys[i * w + j] = xs[j]; j = j + 1 }")), "[5] of [0, 1]"),
        ("texts", nest("ys[i * w + j] = if names[j] == \"a\" { 1 } else { xs[j] }"), "[5] of [0]"),
    ] {
        let program = lowered(&format!(
            "fn run(xs: slice<i64>, zs: slice<i64>, names: slice<str>, n: i64, borrow mut us: slice<i64>, borrow mut ys: slice<i64>, w: i64, h: i64) -> i64 {{\n\
             mut k := 0; mut sum := 0; mut i := 0; mut j := 0; {body}; return sum + j + k }}"
        ));
        program.fns.iter().for_each(assert_made_before_use);
        let function = program.fns.iter().find(|function| function.name.to_string().contains("run")).expect("run");
        let found: Vec<_> = function.apart.iter().map(|apart| {
            let sorted = |slots: &[crate::Slot]| { let mut slots = slots.to_vec(); slots.sort_unstable(); slots };
            format!("{:?} of {:?}", sorted(&apart.written), sorted(&apart.read))
        }).collect();
        assert_eq!(found.join("; "), expected, "{name}\n{}", crate::print::function_to_string(function));
    }
}
