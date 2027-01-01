//! Loops with one check in front of them, and loops without any, do what the loops with a check in each round do: the
//! same sum, or the same wrong place at the same time. Which loop gets which form is checked in
//! `crates/align_mir/src/nest_tests.rs`.
#![cfg(unix)]

mod common;

use common::*;

/// Each function adds what it reads, and prints the sum before it reads a place which may not be there.
const PROGRAM: &str = r#"
fn rows(xs: slice<i64>, w: i64, h: i64) -> i64 {
  mut sum := 0
  mut y := 0
  loop {
    if y >= h { break }
    mut x := 0
    loop { if x >= w { break }; sum = sum * 3 + xs[y * w + x]; x = x + 1 }
    y = y + 1
  }
  return sum
}
fn columns(xs: slice<i64>, w: i64, h: i64) -> i64 {
  mut sum := 0
  mut x := 0
  loop {
    if x == w { break }
    mut y := h
    loop { if y == 0 { break }; y = y - 1; sum = sum * 3 + xs[y * w + x] }
    x = x + 1
  }
  return sum
}
fn clamped(xs: slice<i64>, w: i64, h: i64) -> i64 {
  mut sum := 0
  mut i := 0
  loop { if i >= w { break }; sum = sum * 3 + xs[(i - 2).max(0).min(h - 1)]; i = i + 1 }
  return sum
}
fn view(xs: slice<i64>, w: i64, h: i64) -> i64 {
  mut sum := 0
  mut y := 0
  loop {
    if y >= h { break }
    row := xs[y * w .. (y + 1) * w]
    mut x := 0
    loop { if x >= row.len() { break }; sum = sum * 3 + row[x]; x = x + 1 }
    y = y + 1
  }
  return sum
}
fn rest(xs: slice<i64>, w: i64, h: i64) -> i64 {
  mut sum := 0
  mut i := 0
  loop { if i >= h { break }; sum = sum * 3 + xs[(i * 7) % w]; i = i + 1 }
  return sum
}
fn neighbours(xs: slice<i64>, w: i64, h: i64) -> i64 {
  last := xs.len() - 1
  mut sum := w + h
  mut i := 0
  loop { if i >= last { break }; sum = sum * 3 + xs[i + 1] - xs[i]; i = i + 1 }
  return sum
}
fn stepped(xs: slice<i64>, w: i64, h: i64) -> i64 {
  mut sum := w
  mut i := 0
  loop { if i >= xs.len() || i >= h { break }; i = i + 1; sum = sum * 3 + xs[i] }
  return sum
}
fn past(xs: slice<i64>, w: i64, h: i64) -> i64 {
  mut sum := w
  mut i := 0
  loop { if i > xs.len() || i >= h { break }; sum = sum * 3 + xs[i]; i = i + 1 }
  return sum
}
fn behind(xs: slice<i64>, w: i64, h: i64) -> i64 {
  mut sum := 0
  mut i := 0
  mut k := 0
  loop { k = w * 2; if i >= h { break }; sum = sum * 3 + xs[i * 2]; i = i + 1 }
  loop { if k >= h { break }; sum = sum * 3 + xs[(k - 1).max(0)]; k = k + 1 }
  return sum
}
fn sides(xs: slice<i64>, w: i64, h: i64) -> i64 {
  mut sum := 0
  mut i := 0
  loop {
    if i >= w || (h > 3 && i >= h) { break }
    if i < 1 || i > xs.len() { sum = sum + 1 } else { sum = sum * 3 + xs[i - 1] }
    i = i + 1
  }
  return sum
}
fn bump(borrow mut at: i64, by: i64) { at = at + by }
fn moved(xs: slice<i64>, w: i64, h: i64) -> i64 {
  mut sum := 0
  mut i := 0
  loop { if i < 0 || i >= xs.len() || i >= h { break }; bump(i, w); sum = sum * 3 + xs[i]; i = i + 1 }
  return sum
}
fn around(xs: slice<i64>, w: i64, h: i64) -> i64 {
  mut sum := 0
  mut i := 0
  mut k := 0
  loop { if i >= h { break }; k = i; sum = sum * 3 + xs[k - { bump(k, w); k }]; i = i + 1 }
  return sum
}
fn signed(xs: slice<i64>, w: i64, h: i64) -> i64 {
  mut sum := 0
  mut i := 0
  loop {
    if i >= h { break }
    place := ((i + w) as u64) as i64
    if place < xs.len() { sum = sum * 3 + xs[place] }
    i = i + 1
  }
  return sum
}
fn remains(xs: slice<i64>, w: i64, h: i64) -> i64 {
  mut sum := 0
  mut last := 0
  mut i := 0
  loop {
    if i >= h { break }
    mut j := 1
    loop { if j > w { break }; last = ((i as u64) % (j as u64)) as i64; j = j + 1 }
    sum = sum * 3 + xs[last]
    i = i + 1
  }
  return sum
}
pub fn main(args: array<str>) -> Result<(), Error> {
  w := args[2].parse_i64()?
  h := args[3].parse_i64()?
  n := args[4].parse_i64()?
  mut made: array_builder<i64> := array_builder(n)
  mut i := 0
  loop { if i >= n { break }; made.push(i * i - 5); i = i + 1 }
  xs := made.build()
  sum := match args[1] {
    "rows" => rows(xs, w, h),
    "columns" => columns(xs, w, h),
    "clamped" => clamped(xs, w, h),
    "view" => view(xs, w, h),
    "rest" => rest(xs, w, h),
    "neighbours" => neighbours(xs, w, h),
    "stepped" => stepped(xs, w, h),
    "past" => past(xs, w, h),
    "behind" => behind(xs, w, h),
    "moved" => moved(xs, w, h),
    "around" => around(xs, w, h),
    "signed" => signed(xs, w, h),
    "remains" => remains(xs, w, h),
    _ => sides(xs, w, h),
  }
  print(sum)
  return Ok(())
}
"#;

/// What a program reads, in order: a place, or the two ends of a view and then what is in it.
struct Model {
    len: i64,
    sum: i64,
}

type Outcome = Result<i64, String>;

impl Model {
    fn at(&self, index: i64) -> Outcome {
        if (0..self.len).contains(&index) {
            Ok(index * index - 5)
        } else {
            Err(format!("index out of bounds: the len is {} but the index is {index}", self.len))
        }
    }

    fn add(&mut self, index: i64) -> Result<(), String> {
        self.sum = self.sum.wrapping_mul(3).wrapping_add(self.at(index)?);
        Ok(())
    }
}

fn expected(name: &str, w: i64, h: i64, len: i64) -> Outcome {
    let mut m = Model { len, sum: 0 };
    match name {
        "rows" => (0..h).try_for_each(|y| (0..w).try_for_each(|x| m.add(y.wrapping_mul(w).wrapping_add(x))))?,
        "columns" => (0..w).try_for_each(|x| (0..h).rev().try_for_each(|y| m.add(y.wrapping_mul(w).wrapping_add(x))))?,
        "clamped" => (0..w).try_for_each(|i| m.add((i - 2).max(0).min(h - 1)))?,
        "view" => (0..h).try_for_each(|y| {
            let (start, end) = (y * w, (y + 1) * w);
            if start < 0 || end < start || end > len {
                return Err(format!("slice range out of bounds: {start}..{end} is not within length {len}"));
            }
            (start..end).try_for_each(|place| m.add(place))
        })?,
        "rest" if w == 0 && h > 0 => return Err("division".into()),
        "rest" => (0..h).try_for_each(|i| m.add((i * 7) % w))?,
        "neighbours" => {
            m.sum = w.wrapping_add(h);
            for i in 0..(len - 1).max(0) {
                m.add(i + 1)?;
                m.sum = m.sum.wrapping_sub(m.at(i)?);
            }
        }
        "stepped" => {
            m.sum = w;
            (1..=h.min(len)).try_for_each(|i| m.add(i))?;
        }
        "past" => {
            m.sum = w;
            (0..h.min(len + 1)).try_for_each(|i| m.add(i))?;
        }
        "behind" => {
            (0..h).try_for_each(|i| m.add(i * 2))?;
            (w * 2..h).try_for_each(|k| m.add((k - 1).max(0)))?;
        }
        "moved" => {
            let mut i = 0;
            while (0..h.min(len)).contains(&i) {
                i += w;
                m.add(i)?;
                i += 1;
            }
        }
        "around" => (0..h).try_for_each(|_| m.add(-w))?,
        "signed" => (0..h).map(|i| i + w).filter(|place| *place < len).try_for_each(|place| m.add(place))?,
        "remains" => {
            let mut last = 0;
            for i in 0..h {
                last = if w > 0 { i % w } else { last };
                m.add(last)?;
            }
        }
        _ => {
            for i in 0..w {
                if h > 3 && i >= h {
                    break;
                }
                if i < 1 || i > len { m.sum += 1 } else { m.add(i - 1)? }
            }
        }
    }
    Ok(m.sum)
}

#[test]
fn a_loop_with_one_check_reads_what_it_read_with_many() {
    if !backend_available() || !cc_available() {
        return;
    }
    let built = build_exe("nest_checks", PROGRAM);
    // Around each limit: nothing at all, one place less than is needed, as many, and more. The large ones are those of
    // which the product does not fit an `i64`.
    let sizes = [
        (0, 0, 0), (1, 1, 0), (1, 1, 1), (4, 3, 11), (4, 3, 12), (4, 3, 13), (3, 4, 12), (-1, 3, 4), (3, -1, 4), (5, 1, 5), (1, 5, 4),
        (17, 9, 153), (17, 9, 152), (9, 17, 160), (2, 9, 20), (30, 8, 25), (1 << 33, 1 << 31, 40), (1 << 62, 4, 40), (4, i64::MAX, 40), (0, 3, 0), (0, 3, 4), (1, 9, 4),
    ];
    let names = [
        "rows", "columns", "clamped", "view", "rest", "neighbours", "stepped", "past", "behind", "sides", "moved", "around", "signed", "remains",
    ];
    for name in names {
        for (w, h, len) in sizes {
            // These would go on for as long as the number says.
            let goes_on = match name {
                "columns" => w < 0 || h < 0 || h > 99,
                "clamped" | "behind" => w > 99 && h < 99,
                "rest" | "signed" => h > 99,
                "remains" => w > 99 || h > 99,
                "sides" => w > 99 && h > 99,
                _ => false,
            };
            if goes_on {
                continue;
            }
            let output = std::process::Command::new(&built.exe)
                .args([name.to_string(), w.to_string(), h.to_string(), len.to_string()])
                .output()
                .expect("run");
            let (printed, error) = (String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
            match expected(name, w, h, len) {
                Ok(sum) => assert_eq!(printed.trim(), sum.to_string(), "{name} {w} {h} {len}: {error}"),
                Err(wrong) => assert!(!output.status.success() && error.contains(&wrong), "{name} {w} {h} {len}: {wrong} and not {printed}{error}"),
            }
        }
    }
}

/// Plan 498. A nest in which no element is in two views has a copy which LLVM knows that of. C gives it views which overlap, or
/// touch, or are the same: each result has to be that of one step after the other.
#[test]
fn a_nest_over_views_which_overlap_does_each_step_in_turn() {
    if !backend_available() || !cc_available() {
        return;
    }
    let source = "\
pub fn rows(xs: slice<i64>, ys: slice<i64>, borrow mut to: slice<i64>, w: i64, h: i64) -> i64 {
  mut i := 0
  loop {
    if i >= h { break }
    mut k := 0
    loop {
      if k >= w { break }
      x := xs[i * w + k]
      mut m := 0
      loop {
        if m >= w { break }
        to[i * w + m] = to[i * w + m] + x * ys[(k * w + m).min(ys.len() - 1)]
        m = m + 1
      }
      k = k + 1
    }
    i = i + 1
  }
  return to[0]
}
pub fn bytes(xs: slice<u8>, out to: slice<u8>, w: i64, h: i64) -> i64 {
  mut i := 0
  loop {
    if i >= h { break }
    mut m := 0
    loop {
      if m >= w { break }
      to[m] = (to[m] as i64 * 3 + xs[i * w + m] as i64) as u8
      m = m + 1
    }
    i = i + 1
  }
  return 0
}
fn four(xs: slice<i64>, borrow mut to: slice<i64>, w: i64, h: i64) {
  mut i := 0
  loop {
    if i >= h { break }
    mut m := 0
    loop {
      if m >= w { break }
      to[i * w + m] = xs[i * w + m] * 3 + 1
      m = m + 1
    }
    i = i + 1
  }
}
pub fn steps(xs: slice<i64>, borrow mut ys: slice<i64>, n: i64) -> i64 {
  mut i := 0
  loop {
    if i >= n { break }
    mut to := ys[i * 4 .. i * 4 + 4]
    four(xs[i * 4 .. i * 4 + 4], to, 2, 2)
    i = i + 1
  }
  return 0
}
";
    let model = r#"#include <stdint.h>
#include <stdio.h>
#include <string.h>
typedef struct { void *ptr; int64_t len; } View;
int64_t rows(View xs, View ys, View *to, int64_t w, int64_t h);
int64_t bytes(View xs, View to, int64_t w, int64_t h);
int64_t steps(View xs, View *ys, int64_t n);
static int64_t a[400], b[400];
static uint8_t c[400], d[400];
static int wrong;
int main(void) {
    for (int64_t w = 1; w <= 9; w += 2) for (int64_t at = 0; at <= 220; at++) for (int64_t other = 0; other <= 220; other += 20) {
        int64_t h = 6, n = w * h;
        for (int i = 0; i < 400; i++) { a[i] = b[i] = i * 7919 % 101; c[i] = d[i] = (uint8_t)(i * 31); }
        View xs = { a + 100, n }, ys = { a + other, w * w }, to = { a + at, n };
        rows(xs, ys, &to, w, h);
        for (int64_t i = 0; i < h; i++) for (int64_t k = 0; k < w; k++) {
            volatile int64_t x = b[100 + i * w + k];
            for (int64_t m = 0; m < w; m++) { volatile int64_t *p = &b[at + i * w + m]; *p = *p + x * b[other + k * w + m]; }
        }
        wrong += memcmp(a, b, sizeof a) != 0;
        if (other == 0) {
            View from = { c + 100, n * 2 }, into = { c + at, w * 2 };
            bytes(from, into, w * 2, h);
            for (int64_t i = 0; i < h; i++) for (int64_t m = 0; m < w * 2; m++) { volatile uint8_t *p = &d[at + m]; *p = (uint8_t)(*p * 3 + d[100 + i * w * 2 + m]); }
            wrong += memcmp(c, d, sizeof c) != 0;
        }
    }
    /* No call sees views which overlap, but one reads what the calls before it wrote. */
    for (int64_t at = 0; at <= 24; at++) {
        for (int i = 0; i < 400; i++) a[i] = b[i] = i * 7919 % 101;
        View xs = { a, 200 }, ys = { a + at, 200 };
        steps(xs, &ys, 50);
        for (int64_t i = 0; i < 200; i++) { volatile int64_t *p = &b[at + i]; *p = b[i] * 3 + 1; }
        if (memcmp(a, b, sizeof a)) { wrong++; printf("steps %d\n", (int)at); }
    }
    printf("%d\n", wrong);
    return 0;
}
"#;
    let raw = emit_llvm_with_exports(source, &["rows", "bytes", "steps"]);
    assert_eq!(raw.matches("call void @llvm.experimental.noalias.scope.decl").count(), 3 + 2 + 2, "{raw}");
    let optimized = emit_llvm_optimized(source.split("pub fn bytes").next().expect("rows"), &["rows"]);
    assert!(optimized.contains("vector.body:") && !optimized.contains("vector.memcheck"), "no loop asks again:\n{optimized}");
    let mut map = align_span::SourceMap::new();
    let checked = check(&mut map, "nest-overlap", source);
    assert!(!checked.diags.has_errors(), "{}", align_driver::format_diagnostics(&map, &checked.diags));
    let mir = lower_to_mir(&checked.hir);
    assert_eq!(mir.fns.iter().map(|function| function.apart.len()).collect::<Vec<_>>(), [1, 1, 1, 0]);
    let stage = align_driver::ArtifactStage::temp("align-nest-overlap").expect("a place for the objects");
    let path = |name: &str| stage.path().join(name);
    emit_object_file(&mir, &path("nest.o"), BuildTarget::Baseline, Profile::Release, &["rows".into(), "bytes".into(), "steps".into()], false).expect("an object");
    std::fs::write(path("model.c"), model).expect("the model");
    let compiled = std::process::Command::new("cc").args(["-c", "-O0", "-o"]).args([path("model.o"), path("model.c")]).status().expect("cc");
    assert!(compiled.success());
    let objects = [path("nest.o"), path("model.o")];
    link_objects(&align_driver::CDriver::default(), &[&objects[0], &objects[1]], &path("nest"), &mir.link_libs, Profile::Release).expect("a program");
    let output = std::process::Command::new(path("nest")).output().expect("run");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "0\n", "{output:?}");
}

/// Plan 498. The block behind the loop belongs to the copy. Its view is a part of the written one, and is not there yet in front.
#[test]
fn a_view_which_is_made_behind_the_loop_is_not_asked_about() {
    if !backend_available() || !cc_available() {
        return;
    }
    let source = "\
fn f(xs: slice<i64>, borrow mut ys: slice<i64>, w: i64, h: i64, d: i64) -> i64 {
  mut i := 0
  loop {
    if i >= h { break }
    mut j := 0
    loop {
      if j >= w { break }
      ys[i * w + j] = ys[i * w + j] + xs[j]
      j = j + 1
    }
    o: Option<i64> := if xs[i] == 77 { Some(xs[i]) } else { None }
    match o {
      Some(q) => {
        v := ys[d..d + 4]
        a := v[0]
        ys[0] = q + 5
        return a * 1000 + v[0]
      }
      None => {}
    }
    i = i + 1
  }
  return 0
}
fn main() -> i32 {
  xs := [1, 77, 3, 4].to_array()
  base := [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].to_array()
  mut ys: slice<i64> := base
  print(f(xs, ys, 4, 4, xs[0] - 1))
  return 0
}
";
    assert_eq!(String::from_utf8_lossy(&build_and_run("nest-view-behind", source).stdout), "1082\n");
}
