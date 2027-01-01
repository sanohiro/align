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
