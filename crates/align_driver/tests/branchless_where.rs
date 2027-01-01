//! Guarded and branchless `where` reductions. A suffix of field operations plus a builtin
//! `sum`/`count`/`min`/`max` uses a mask and identity-select so it stays vectorizable. A general
//! callable after `where` is control-flow guarded because Pure does not imply total/non-trapping.
//! These tests pin results, trapping behavior, and sequential effect order; the positive SIMD shape
//! is pinned in `vectorize_shapes.rs`.

mod common;
use common::*;

#[test]
fn where_sum_is_correct() {
    if !backend_available() {
        return;
    }
    // keep > 2 → 3+4+5+6 = 18.
    let out = build_and_run("blw-sum", "fn main() -> i32 {\n  return [1,2,3,4,5,6].where(big).sum() as i32\n}\nfn big(x: i64) -> bool = x > 2\n");
    assert_eq!(out.status.code(), Some(18));
}

#[test]
fn where_count_is_correct() {
    if !backend_available() {
        return;
    }
    // count of evens in 1..=8 → 4.
    let out = build_and_run("blw-count", "fn main() -> i32 {\n  return [1,2,3,4,5,6,7,8].where(ev).count() as i32\n}\nfn ev(x: i64) -> bool = x % 2 == 0\n");
    assert_eq!(out.status.code(), Some(4));
}

#[test]
fn where_then_map_sum_is_correct() {
    if !backend_available() {
        return;
    }
    // odds → 1,3,5; squared → 1,9,25; sum = 35.
    let out = build_and_run("blw-mapsum", "fn main() -> i32 {\n  return [1,2,3,4,5].where(odd).map(sq).sum() as i32\n}\nfn odd(x: i64) -> bool = x % 2 == 1\nfn sq(x: i64) -> i64 = x * x\n");
    assert_eq!(out.status.code(), Some(35));
}

#[test]
fn rejected_element_does_not_run_trapping_map() {
    if !backend_available() {
        return;
    }
    let divide = "fn nonzero(x: i64) -> bool = x != 0\nfn reciprocal(x: i64) -> i64 = 10 / x\nfn main() -> i32 {\n  return [0, 2].where(nonzero).map(reciprocal).sum() as i32\n}\n";
    assert_eq!(build_and_run("where-guard-div", divide).status.code(), Some(5));

    let index = "fn valid(x: i64) -> bool = x < 2\nfn lookup(x: i64) -> i64 {\n  values := [10, 20]\n  return values[x]\n}\nfn main() -> i32 {\n  return [0, 2].where(valid).map(lookup).sum() as i32\n}\n";
    assert_eq!(build_and_run("where-guard-index", index).status.code(), Some(10));
}

#[test]
fn rejected_element_does_not_run_later_predicate_or_callable_reducer() {
    if !backend_available() {
        return;
    }
    let later_where = "fn nonzero(x: i64) -> bool = x != 0\nfn reciprocal_positive(x: i64) -> bool = 10 / x > 0\nfn main() -> i32 {\n  return [0, 2].where(nonzero).where(reciprocal_positive).sum() as i32\n}\n";
    assert_eq!(build_and_run("where-guard-predicate", later_where).status.code(), Some(2));

    let reduce = "fn nonzero(x: i64) -> bool = x != 0\nfn add_reciprocal(acc: i64, x: i64) -> i64 = acc + 10 / x\nfn main() -> i32 {\n  return [0, 2].where(nonzero).reduce(0, add_reciprocal) as i32\n}\n";
    assert_eq!(build_and_run("where-guard-reduce", reduce).status.code(), Some(5));

    let any_all = "fn nonzero(x: i64) -> bool = x != 0\nfn reciprocal_positive(x: i64) -> bool = 10 / x > 0\nfn main() -> i32 {\n  a := [0, 2].where(nonzero).any(reciprocal_positive)\n  b := [0, 2].where(nonzero).all(reciprocal_positive)\n  return if a && b { 1 } else { 0 }\n}\n";
    assert_eq!(build_and_run("where-guard-any-all", any_all).status.code(), Some(1));
}

#[test]
fn impure_sequential_stage_keeps_guarded_source_order() {
    if !backend_available() {
        return;
    }
    let after = "fn nonzero(x: i64) -> bool = x != 0\nfn noisy(x: i64) -> i64 {\n  print(x)\n  return x\n}\nfn main() -> Result<(), Error> {\n  total := [0, 2].where(nonzero).map(noisy).sum()\n  print(total)\n  return Ok(())\n}\n";
    let out = build_and_run("where-guard-impure-after", after);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "2\n2\n");

    let before = "fn nonzero(x: i64) -> bool = x != 0\nfn noisy(x: i64) -> i64 {\n  print(x)\n  return x\n}\nfn main() -> Result<(), Error> {\n  total := [0, 2].map(noisy).where(nonzero).sum()\n  print(total)\n  return Ok(())\n}\n";
    let out = build_and_run("where-guard-impure-before", before);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "0\n2\n2\n");
}

#[test]
fn empty_filter_sums_to_zero() {
    if !backend_available() {
        return;
    }
    // nothing passes → the masked contribution is the identity (0) every iteration.
    let out = build_and_run("blw-empty", "fn main() -> i32 {\n  return [1,2,3].where(no).sum() as i32 + 7\n}\nfn no(x: i64) -> bool = x > 100\n");
    assert_eq!(out.status.code(), Some(7));
}

// --- Reducers beyond sum/count: identity-select (min/max/any/all) + accumulator-select (reduce). ---

#[test]
fn where_min_is_correct() {
    if !backend_available() {
        return;
    }
    // keep > 2 of [5,1,8,2,9,3] → {5,8,9,3}; min = 3. Masked-out lanes select +∞, never win.
    let out = build_and_run("blw-min", "fn main() -> i32 {\n  return [5,1,8,2,9,3].where(k).min() as i32\n}\nfn k(x: i64) -> bool = x > 2\n");
    assert_eq!(out.status.code(), Some(3));
}

#[test]
fn where_max_is_correct() {
    if !backend_available() {
        return;
    }
    // keep > 2 → {5,8,9,3}; max = 9. Masked-out lanes select −∞, never win.
    let out = build_and_run("blw-max", "fn main() -> i32 {\n  return [5,1,8,2,9,3].where(k).max() as i32\n}\nfn k(x: i64) -> bool = x > 2\n");
    assert_eq!(out.status.code(), Some(9));
}

#[test]
fn where_min_empty_returns_the_seed() {
    if !backend_available() {
        return;
    }
    // Nothing passes → every lane selects the +∞ identity (= the i64::MAX seed), so `min` returns
    // i64::MAX, exactly as the branch form did (the accumulator is never updated). `as i32` → -1.
    let out = build_and_run("blw-min-empty", "fn main() -> i32 {\n  return [1,2,3].where(no).min() as i32\n}\nfn no(x: i64) -> bool = x > 100\n");
    assert_eq!(out.status.code(), Some(255)); // (-1i32) as u8
}

#[test]
fn where_reduce_is_correct() {
    if !backend_available() {
        return;
    }
    // keep odd of [1..=6] → {1,3,5}; product seeded at 1 = 15. Accumulator-select: a masked-out
    // lane leaves `acc` unchanged (`acc = mask ? f(acc,x) : acc`).
    let out = build_and_run("blw-reduce", "fn main() -> i32 {\n  return [1,2,3,4,5,6].where(odd).reduce(1, mul) as i32\n}\nfn odd(x: i64) -> bool = x % 2 == 1\nfn mul(a: i64, x: i64) -> i64 = a * x\n");
    assert_eq!(out.status.code(), Some(15));
}

#[test]
fn where_reduce_empty_returns_init() {
    if !backend_available() {
        return;
    }
    // Nothing passes → `acc` is never updated, so `reduce` returns its `init` (7), unchanged from
    // the branch form. (`init` is the starting accumulator, not an identity of `f`.)
    let out = build_and_run("blw-reduce-empty", "fn main() -> i32 {\n  return [1,2,3].where(no).reduce(7, add) as i32\n}\nfn no(x: i64) -> bool = x > 100\nfn add(a: i64, x: i64) -> i64 = a + x\n");
    assert_eq!(out.status.code(), Some(7));
}

#[test]
fn where_any_true_and_false() {
    if !backend_available() {
        return;
    }
    // keep > 2 → {5,8,9,3}; any > 8 → 9 qualifies → true. Masked-out lanes select `false`.
    let t = build_and_run("blw-any-t", "fn main() -> i32 {\n  b := [5,1,8,2,9,3].where(k).any(p)\n  return if b { 1 } else { 0 }\n}\nfn k(x: i64) -> bool = x > 2\nfn p(x: i64) -> bool = x > 8\n");
    assert_eq!(t.status.code(), Some(1));
    // any > 100 over the same survivors → none → false.
    let f = build_and_run("blw-any-f", "fn main() -> i32 {\n  b := [5,1,8,2,9,3].where(k).any(p)\n  return if b { 1 } else { 0 }\n}\nfn k(x: i64) -> bool = x > 2\nfn p(x: i64) -> bool = x > 100\n");
    assert_eq!(f.status.code(), Some(0));
}

#[test]
fn where_all_true_and_false() {
    if !backend_available() {
        return;
    }
    // keep > 2 → {5,8,9,3}; all > 2 → true. Masked-out lanes select `true`.
    let t = build_and_run("blw-all-t", "fn main() -> i32 {\n  b := [5,1,8,2,9,3].where(k).all(p)\n  return if b { 1 } else { 0 }\n}\nfn k(x: i64) -> bool = x > 2\nfn p(x: i64) -> bool = x > 2\n");
    assert_eq!(t.status.code(), Some(1));
    // all > 7 over the survivors → 3 and 5 fail → false.
    let f = build_and_run("blw-all-f", "fn main() -> i32 {\n  b := [5,1,8,2,9,3].where(k).all(p)\n  return if b { 1 } else { 0 }\n}\nfn k(x: i64) -> bool = x > 2\nfn p(x: i64) -> bool = x > 7\n");
    assert_eq!(f.status.code(), Some(0));
}

#[test]
fn where_any_empty_is_false_all_empty_is_true() {
    if !backend_available() {
        return;
    }
    // Empty selection → the fold identity: `any` → false (0), `all` → true (1), unchanged from the
    // branch form.
    let any = build_and_run("blw-any-empty", "fn main() -> i32 {\n  b := [1,2,3].where(no).any(p)\n  return if b { 1 } else { 0 }\n}\nfn no(x: i64) -> bool = x > 100\nfn p(x: i64) -> bool = x > 0\n");
    assert_eq!(any.status.code(), Some(0));
    let all = build_and_run("blw-all-empty", "fn main() -> i32 {\n  b := [1,2,3].where(no).all(p)\n  return if b { 1 } else { 0 }\n}\nfn no(x: i64) -> bool = x > 100\nfn p(x: i64) -> bool = x > 0\n");
    assert_eq!(all.status.code(), Some(1));
}

#[test]
fn where_float_min_max_propagate_a_surviving_nan() {
    if !backend_available() {
        return;
    }
    // `min`/`max` are IEEE 754-2019 `minimum`/`maximum` in every spelling (#1082 Part 1), so a NaN
    // element that passes the filter (NaN != 999.0 is true) **propagates**: the reduction is NaN,
    // exactly as the scalar `a.max(b)` method has always been. The masked-out lanes still select
    // the fold seed, which can never win against a real value.
    let src_min = "fn keep(x: f64) -> bool = x != 999.0\nfn pmin(xs: slice<f64>) -> f64 = xs.where(keep).min()\nfn main() -> i32 {\n  n := (0.0 - 1.0).sqrt()\n  r := pmin([n, 1.0, 2.0])\n  return if r.is_nan() { 1 } else { 0 }\n}\n";
    assert_eq!(build_and_run("blw-nan-min", src_min).status.code(), Some(1));
    let src_max = "fn keep(x: f64) -> bool = x != 999.0\nfn pmax(xs: slice<f64>) -> f64 = xs.where(keep).max()\nfn main() -> i32 {\n  n := (0.0 - 1.0).sqrt()\n  r := pmax([n, 1.0, 2.0])\n  return if r.is_nan() { 1 } else { 0 }\n}\n";
    assert_eq!(build_and_run("blw-nan-max", src_max).status.code(), Some(1));
    // A NaN the filter REJECTS is still gone — the mask selects the seed for that lane, so the
    // surviving numbers decide the result (min → 1.0, max → 2.0).
    let src_filtered = "fn keep(x: f64) -> bool = !x.is_nan()\nfn pmin(xs: slice<f64>) -> f64 = xs.where(keep).min()\nfn pmax(xs: slice<f64>) -> f64 = xs.where(keep).max()\nfn main() -> i32 {\n  n := (0.0 - 1.0).sqrt()\n  lo := pmin([n, 1.0, 2.0])\n  hi := pmax([n, 1.0, 2.0])\n  return if lo == 1.0 && hi == 2.0 { 1 } else { 0 }\n}\n";
    assert_eq!(build_and_run("blw-nan-filtered", src_filtered).status.code(), Some(1));
}

#[test]
fn where_min_max_extreme_int_values() {
    if !backend_available() {
        return;
    }
    // The seed-valued endpoints must survive the identity-select — the boundary case: an element
    // equal to the reducer's seed. `min` seeds with i64::MAX, so a surviving i64::MIN must still win
    // (it must beat that seed); `max` seeds with i64::MIN, so a surviving i64::MAX must still win.
    // The array carries *both* extremes (and a 0 the `where` drops), so each reducer must pick the
    // correct endpoint out of the two. i64::MIN as i32 = 0 (low 32 bits), i64::MAX as i32 = -1.
    let prelude = "fn nz(x: i64) -> bool = x != 0\n";
    let arr = "[0, -9223372036854775808, 9223372036854775807]";
    let min = build_and_run(
        "blw-min-ext",
        &format!("fn main() -> i32 {{\n  return {arr}.where(nz).min() as i32\n}}\n{prelude}"),
    );
    assert_eq!(min.status.code(), Some(0)); // i64::MIN → (0i32) as u8
    let max = build_and_run(
        "blw-max-ext",
        &format!("fn main() -> i32 {{\n  return {arr}.where(nz).max() as i32\n}}\n{prelude}"),
    );
    assert_eq!(max.status.code(), Some(255)); // i64::MAX → (-1i32) as u8
}

/// Every length up to 300, with the deciding element at every place or nowhere up to 40, then first, second or last of
/// each eight, which are the ends of all blocks. The elements have one to eight bytes and more, which decides about the
/// lengths of the blocks. Ordered and searched texts are looked at one after another.
#[test]
fn any_and_all_find_the_element_wherever_it_is() {
    if !backend_available() {
        return;
    }
    let source = r#"Row { id: i64, score: f64, name: str, on: bool }
fn small(x: i64) -> bool { if x < 0 { return false }
  y := x % 1000
  return y == 999 }
fn count_builder(n: i64, at: i64) -> array<i64> {
  mut b: array_builder<i64> := array_builder(n)
  mut i := 0
  loop {
    if i == n { break }
    b.push(if i == at { 999 } else { i % 900 })
    i = i + 1
  }
  return b.build()
}
fn rows(out: region, n: i64, at: i64) -> array<Row> {
  mut b: array_builder<Row> := array_builder(out)
  mut i := 0
  loop {
    if i == n { break }
    b.push(Row { id: i, score: if i == at { 2.5 } else { 0.5 }, name: if i == at { "here" } else { "there" }, on: i == at })
    i = i + 1
  }
  return b.build()
}
fn check(n: i64, at: i64) -> i64 {
  hit := at >= 0 && at < n
  xs := count_builder(n, at)
  k := 999
  mut bad := 0
  bytes := xs.map(fn x { if x == 999 { 231 as u8 } else { (x & 127) as u8 } }).to_array()
  if bytes.any(fn x { x == 231 as u8 }) != hit { bad = bad + 262144 }
  if bytes.all(fn x { x < 200 as u8 || x > 240 as u8 && x < 250 as u8 || x == 255 as u8 || x == 253 as u8 }) == hit { bad = bad + 524288 }
  if xs.map(fn x { x as i16 }).to_array().any(fn x { x == 999 as i16 }) != hit { bad = bad + 1048576 }
  ints := xs.map(fn x { x as i32 }).to_array()
  if ints.any(fn x { x * 7 - 3 == 6990 as i32 }) != hit { bad = bad + 2097152 }
  if ints.all(fn x { x as f32 < 950.5 as f32 }) == hit { bad = bad + 4194304 }
  // More than 16 bytes of work, so the last block does not begin inside the one before it.
  if bytes.any(fn x { x as i32 * 5 + x as i32 * x as i32 == 54516 }) != hit { bad = bad + 8388608 }
  if xs.map(fn x { x as i16 }).to_array().all(fn x { x as i32 * 5 + x as i32 * x as i32 != 1002996 }) == hit { bad = bad + 16777216 }
  if ints.any(fn x { x * 5 + x * x - 3 == 1002993 as i32 }) != hit { bad = bad + 33554432 }
  if xs.all(fn x { x + x * 3 != 3996 }) == hit { bad = bad + 67108864 }
  if xs.any(fn x { x == k }) != hit { bad = bad + 1 }
  if xs.any(small) != hit { bad = bad + 2 }
  if xs.all(fn x { x != k }) == hit { bad = bad + 4 }
  if xs.map(fn x { x as i32 }).any(fn x { x == 999 }) != hit { bad = bad + 8 }
  if xs.map(fn x { x as u8 }).any(fn x { x == 231 }) != (hit || n > 231) { bad = bad + 16 }
  if xs.where(fn x { x > 500 }).any(fn x { x == k }) != hit { bad = bad + 32 }
  if xs.where(fn x { x > 500 }).all(fn x { x < 950 }) == hit { bad = bad + 64 }
  if xs.map(fn x { x as f64 }).any(fn x { x > 950.0 }) != hit { bad = bad + 4096 }
  bad = bad + (arena r {
    rs := rows(r, n, at)
    mut worse := 0
    if rs.name.any(fn s { s == "here" }) != hit { worse = worse + 128 }
    if rs.any(fn w { w.name == "here" && w.on }) != hit { worse = worse + 256 }
    if rs.score.any(fn s { s > 1.0 }) != hit { worse = worse + 512 }
    if rs.where(.on).score.any(fn s { s > 1.0 }) != hit { worse = worse + 1024 }
    if rs.on.any(fn o { o }) != hit { worse = worse + 2048 }
    if rs.all(fn w { w.score < 1.0 }) == hit { worse = worse + 8192 }
    if rs.name.any(fn s { s < "ist" }) != hit { worse = worse + 16384 }
    if rs.name.all(fn s { s.contains("the") }) == hit { worse = worse + 32768 }
    if rs.where(fn w { w.name < "ist" }).any(fn w { w.on }) != hit { worse = worse + 65536 }
    if rs.reduce(0, fn a, w { a + w.id }) != n * (n - 1) / 2 { worse = worse + 131072 }
    worse
  })
  return bad
}
fn main() -> i32 {
  mut n := 0
  mut bad := 0
  mut runs := 0
  loop {
    if n > 300 { break }
    mut at := -1
    loop {
      if at > n { break }
      c := check(n, at)
      if c != 0 { print(template "n {n} at {at}: {c}") }
      if c != 0 { bad = bad + 1 }
      runs = runs + 1
      at = at + (if n < 40 || at % 8 != 1 { 1 } else { 6 })
    }
    n = n + 1
  }
  if runs < 1000 || bad > 0 { return 1 }
  return 0
}
"#;
    let result = build_and_run("any-all-places", source);
    assert_eq!(result.status.code(), Some(0), "{}", String::from_utf8_lossy(&result.stdout));
}

/// A `map`, a second `where` and a `reduce` behind a `where` are computed for rejected elements too. What they
/// give there, NaN and infinity among it, changes nothing, for every length up to 70 and each kept element.
#[test]
fn what_is_computed_for_a_rejected_element_is_left_out() {
    if !backend_available() {
        return;
    }
    let source = r#"P { id: i64, score: f64, on: bool }
fn check(xs: slice<f64>, ns: slice<i32>, borrow ps: array<P>, most: f64, k: i32) -> i64 {
  mut large := 0.0
  mut small := 1000000.0
  mut sum := 0.0
  mut count := 0
  mut whole: i32 := 0
  mut mixed: i32 := 0
  mut even: i32 := 0
  mut i := 0
  loop {
    if i == xs.len() { break }
    x := xs[i]
    if x >= 0.0 {
      r := x.sqrt()
      if r < most {
        large = large.max(1.0 / (r + 1.0))
        small = small.min(r)
        sum = sum + 1.0 / (x + 1.0)
        count = count + 1
      }
    }
    if ns[i] > k {
      whole = whole + ns[i] * 3
      mixed = mixed ^ ns[i]
      if ns[i] % 2 == 0 { even = even + ns[i] * 3 }
    }
    i = i + 1
  }
  mut bad := 0
  if xs.where(fn x { x >= 0.0 }).map(fn x { x.sqrt() }).where(fn r { r < most }).count() != count { bad = bad + 1 }
  if count > 0 {
    if xs.where(fn x { x >= 0.0 }).map(fn x { x.sqrt() }).where(fn r { r < most }).map(fn r { 1.0 / (r + 1.0) }).max() != large { bad = bad + 2 }
    if xs.where(fn x { x >= 0.0 }).map(fn x { x.sqrt() }).where(fn r { r < most }).min() != small { bad = bad + 4 }
    if ps.where(.on).where(fn p { p.score.sqrt() < most }).map(fn p { p.score.sqrt() }).min() != small { bad = bad + 8 }
  }
  if xs.where(fn x { x >= 0.0 }).where(fn x { x.sqrt() < most }).map(fn x { 1.0 / (x + 1.0) }).sum() != sum { bad = bad + 16 }
  if ns.where(fn n { n > k }).where(fn n { n % 2 == 0 }).map(fn n { n * 3 }).sum() != even { bad = bad + 512 }
  if ns.where(fn n { n > k }).where(fn n { n % 2 == 0 }).any(fn n { n != 0 }) != (even != 0) { bad = bad + 1024 }
  if ns.where(fn n { n > k }).map(fn n { n * 3 }).sum() != whole { bad = bad + 32 }
  if ns.where(fn n { n > k }).reduce(0 as i32, fn a, n { a + n * 3 }) != whole { bad = bad + 64 }
  if ns.where(fn n { n > k }).reduce(0 as i32, fn a, n { n ^ a }) != mixed { bad = bad + 128 }
  if ps.where(.on).where(fn p { p.score.sqrt() < most }).reduce(0, fn a, p { a + p.id }) != ps.where(fn p { p.on && p.score.sqrt() < most }).map(fn p { p.id }).sum() { bad = bad + 256 }
  return bad
}
fn main() -> i32 {
  mut n := 0
  mut bad := 0
  loop {
    if n > 70 { break }
    mut at := -1
    loop {
      if at >= n { break }
      mut b: array_builder<i64> := array_builder(n)
      mut i := 0
      loop {
        if i == n { break }
        b.push(if at < 0 { i * 7 % 11 - 5 } else { if i == at { i } else { -1 - i } })
        i = i + 1
      }
      ids := b.build()
      xs := ids.map(fn x { x as f64 }).to_array()
      ns := ids.map(fn x { x as i32 }).to_array()
      ps := ids.map(fn x { P { id: x, score: x as f64, on: x >= 0 } }).to_array()
      c := check(xs, ns, ps, 7.5, -1)
      if c != 0 { print(template "n {n} at {at}: {c}") }
      if c != 0 { bad = bad + 1 }
      if at < 0 && n > 0 && xs.where(fn x { x > 100.0 }).max() > -1000000.0 { bad = bad + 1 }
      at = at + 1
    }
    n = n + 1
  }
  return if bad == 0 { 0 } else { 1 }
}
"#;
    let result = build_and_run("rejected-left-out", source);
    assert_eq!(result.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
}

/// Whole records of columns and arrays inside of records reach a callable like those of an array.
#[test]
fn every_source_hands_its_elements_to_a_reduction() {
    if !backend_available() {
        return;
    }
    let source = r#"Row { id: i64, w: i64 }
Held { xs: [i64; 3], rows: [Row; 2] }
fn held(borrow h: Held) -> i64 {
  mut bad := 0
  if !h.xs.any(fn x { x == 4 }) { bad = bad + 1 }
  if h.xs.all(fn x { x == 4 }) { bad = bad + 2 }
  if h.xs.reduce(0 as i32, fn a, x { a + (x as i32) }) != 7 as i32 { bad = bad + 4 }
  if h.xs.scan(0 as i32, fn a, x { a + (x as i32) }).sum() != 11 as i32 { bad = bad + 8 }
  if !h.rows.any(fn r { r.id == 5 }) { bad = bad + 16 }
  if h.rows.reduce(0, fn a, r { a + r.id * r.w }) != 17 { bad = bad + 32 }
  if h.rows.scan(0, fn a, r { a + r.id }).sum() != 7 { bad = bad + 64 }
  return bad
}
fn main() -> i32 {
  rows := [Row { id: 1, w: 2 }, Row { id: 5, w: 3 }]
  h := Held { xs: [1, 2, 4], rows: rows }
  mut bad := held(h)
  bad = bad + (arena {
    all := rows.to_array()
    s := all.to_soa()
    mut worse := 0
    if !s.any(fn r { r.id == 5 && r.w == 3 }) { worse = worse + 128 }
    if s.all(fn r { r.id == 5 }) { worse = worse + 256 }
    if s.reduce(0, fn a, r { a + r.id * r.w }) != 17 { worse = worse + 512 }
    worse
  })
  print(bad)
  return 0
}
"#;
    let result = build_and_run("reduction-sources", source);
    assert_eq!(String::from_utf8_lossy(&result.stdout), "0\n", "{}", String::from_utf8_lossy(&result.stderr));
}

/// The right side of `&&` and `||` is evaluated without need only where nobody can tell.
#[test]
fn a_right_side_which_somebody_can_notice_is_left_out() {
    if !backend_available() {
        return;
    }
    let source = r#"P { id: i64, on: bool }
fn said(x: i64) -> bool {
  print(x)
  return x > 2
}
fn by_branch(x: i64, on: bool) -> bool {
  if x > 1 { if x < 4 { return true } }
  if x > 6 { if x < 9 { return !on } }
  return x == 12
}
fn small(x: i64) -> bool = x > 1 && x < 4
fn by_calls(x: i64, on: bool) -> bool = small(x) || (if on { x == 0 - 1 } else { x > 6 && x < 9 }) || x == 12
fn bump(borrow mut n: i64) -> bool {
  n = n + 1
  return n > 0
}
fn bumped(x: i64) -> bool {
  mut n := x
  hit := x > 3 && bump(n)
  return (n & 1) == 1 || hit && x == 100
}
fn bumped_arm(x: i64) -> i64 {
  mut n := x
  k := if x > 3 { if bump(n) { 1 } else { 0 } } else { 0 }
  return n + k
}
fn main() -> i32 {
  xs := [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]
  ys := [5, 6, 7]
  print(xs.where(fn i { i < 3 && ys[i] > 5 }).sum())
  print(xs.where(fn x { x == 0 || 12 / x > 4 }).count())
  print(xs.where(fn x { x != 0 && 12 % x == 0 }).sum())
  print([1, 5].where(fn x { x > 4 && said(x) }).count())
  print(xs.where(bumped).sum()); print(xs.map(bumped_arm).sum()); print([4, 6].any(bumped))
  mut bad := 0
  mut turn := 0
  loop {
    if turn == 2 { break }
    on := turn == 1
    a := xs.where(fn x { (x > 1 && x < 4) || (x > 6 && x < 9 && !on) || x == 12 }).sum()
    b := xs.map(fn x { P { id: x, on: on } }).where(fn p { !((p.id <= 1 || p.id >= 4) && (p.id <= 6 || p.id >= 9 || p.on) && p.id != 12) }).map(fn p { p.id }).sum()
    c := xs.where(fn x { by_branch(x, on) }).sum()
    d := xs.where(fn x { by_calls(x, on) }).sum()
    e := xs.map(fn x {
      hit := by_calls(x, on)
      if hit { if x > 3 { x } else { x + 100 } } else { 0 }
    }).map(fn x { if x > 100 { x - 100 } else { x } }).to_array().sum()
    h := xs.par_map(fn x { if by_calls(x, on) { x } else { 0 } }).sum()
    mut g := 0
    mut i := 0
    loop {
      if i == 14 { break }
      if by_calls(i, on) { g = g + i }
      i = i + 1
    }
    if a != c || b != c || d != c || e != c || g != c || h != c { bad = bad + 1 }
    turn = turn + 1
  }
  print(bad)
  return 0
}
"#;
    let result = build_and_run("noticed-right-side", source);
    assert_eq!(String::from_utf8_lossy(&result.stdout), "3\n3\n28\n5\n1\n44\n111\ntrue\n0\n", "{}", String::from_utf8_lossy(&result.stderr));
}

/// Plan 480. The lanes of a block are full of the least and the largest numbers, and what is behind the last block
/// has every length.
#[test]
fn counts_and_sums_in_lanes_are_those_of_a_loop() {
    if !backend_available() {
        return;
    }
    let source = r#"
fn counted(xs: slice<u8>) -> i64 = xs.where(fn x { x != 1 }).count()
fn bytes(xs: slice<u8>) -> i64 = xs.map(fn x { x as i64 }).sum()
fn signed(xs: slice<i8>) -> i64 = xs.where(fn x { x != 1 }).map(fn x { 1 - (x as i64) * 3 }).sum()
fn unsigned(xs: slice<i16>) -> u64 = xs.map(fn x { x as u64 }).sum()
fn wrapped(xs: slice<u8>) -> i64 = xs.map(fn x { x * 3 }).map(fn x { x as i64 }).sum()
fn product(xs: slice<i8>, ys: slice<i8>) -> i64 = zip(xs, ys).map(fn v { (v.0 as i64) * (v.1 as i64) }).sum()
fn folded(xs: slice<i8>) -> i64 = xs.where(fn x { x != 1 }).reduce(5, fn a, x { a + (x as i64) * 2 })
fn check(a: u8, b: i8, c: i16) -> i64 {
  mut wrong := 0
  mut n := 0
  loop {
    if n > 200 { break }
    mut us: array_builder<u8> := array_builder()
    mut ss: array_builder<i8> := array_builder()
    mut ws: array_builder<i16> := array_builder()
    mut i := 0
    mut sums := (0, 0, 0, 0 as u64, 0, 0)
    loop {
      if i >= n { break }
      us.push(a); ss.push(b); ws.push(c)
      sums = (
        sums.0 + if a != 1 { 1 } else { 0 }, sums.1 + a as i64, sums.2 + if b != 1 { 1 - (b as i64) * 3 } else { 0 },
        sums.3 + c as u64, sums.4 + (a * 3) as i64, sums.5 + (b as i64) * (b as i64),
      )
      i = i + 1
    }
    u := us.build()
    s := ss.build()
    w := ws.build()
    if counted(u) != sums.0 || bytes(u) != sums.1 || signed(s) != sums.2 { wrong = wrong + 1 }
    if folded(s) != 5 + if b != 1 { 2 * n * (b as i64) } else { 0 } { wrong = wrong + 1 }
    if unsigned(w) != sums.3 || wrapped(u) != sums.4 || product(s, s) != sums.5 { wrong = wrong + 1 }
    n = n + 1
  }
  return wrong
}
fn main() -> i32 {
  print(check(255, 127, 32767)); print(check(0, 128 as i8, 32768 as i16)); print(check(1, 1, 0 - 1)); print(check(85, 0 - 1, 7))
  return 0
}
"#;
    let result = build_and_run("lanes-results", source);
    assert_eq!(String::from_utf8_lossy(&result.stdout), "0\n0\n0\n0\n", "{}", String::from_utf8_lossy(&result.stderr));
}

/// The unit which owns the function, one which imports it, and one which has both calls hold both forms. A module
/// named as the function may have one named `computed`.
#[test]
fn a_function_in_both_forms_is_one_function_to_other_units() {
    if !backend_available() {
        return;
    }
    let signs = r#"module signs
pub fn sign(c: u8) -> bool = c == 123 as u8 || c == 125 as u8 || c == 91 as u8 || c == 44 as u8
pub fn count(text: slice<u8>) -> i64 = text.where(sign).count()
"#;
    let named = "module named\npub fn computed(c: u8) -> bool {\n  print(\"called\")\n  return c == 1 as u8\n}\n";
    let main = r#"module main
import signs
import named
fn named(c: u8) -> bool = c == 97 as u8 || c == 98 as u8 || c == 99 as u8
fn main() {
  text := "a{b},[c]{d}"
  xs := text.bytes()
  mut n := 0
  mut i := 0
  loop {
    if i >= xs.len() { break }
    if signs.sign(xs[i]) { n = n + 1 }
    if named(xs[i]) { n = n + 100 }
    i = i + 1
  }
  print(n); print(xs.where(named).count()); print(named.computed(1)); print(signs.count(xs)); print(xs.where(signs.sign).count()); print(xs.where(signs.sign).to_array().len())
}
"#;
    let files = [("main.align", main), ("signs.align", signs), ("named.align", named)];
    for output in [
        build_and_run_multi("forms-whole", &files, "main.align"),
        build_per_unit_multi("forms-unit", &files, "main.align").link_and_run(),
    ] {
        assert_eq!(String::from_utf8_lossy(&output.stdout), "306\n3\ncalled\ntrue\n6\n6\n6\n", "{}", String::from_utf8_lossy(&output.stderr));
    }
}

/// The first two may stop the program or print, so every element is looked at.
#[test]
fn any_and_all_call_a_predicate_which_somebody_can_notice() {
    if !backend_available() {
        return;
    }
    let result = build_and_run(
        "any-all-noticed",
        "fn noisy(x: i64) -> bool {\n  print(x)\n  return x == 1\n}\nfn main() -> i32 {\n  xs := [1, 2, 3]\n  print(xs.any(noisy))\n  return 0\n}\n",
    );
    assert_eq!(String::from_utf8_lossy(&result.stdout), "1\n2\n3\ntrue\n");
    let result = build_and_run("any-all-trap", "fn main() -> i32 {\n  xs := [1, 0]\n  return if xs.any(fn x { 10 / x == 10 }) { 1 } else { 0 }\n}\n");
    assert!(String::from_utf8_lossy(&result.stderr).contains("division by zero"), "{result:?}");
}

/// Every element is written behind the kept ones, and only the end asks whether it stays. Against loops with a branch,
/// for every length up to 70, elements of all widths, and none to all of them kept.
#[test]
fn a_filtered_array_has_the_kept_elements_in_their_order() {
    if !backend_available() {
        return;
    }
    let source = r#"Row { on: bool, id: i32, score: f64, name: str }
Wide { on: bool, a: i64, b: i64, c: i64, d: i64, e: i64, f: i64, g: i64, h: i64, i: i64 }
fn at(i: i64) -> i64 = ((i + 11) * 6364136223846793005 >> 33) & 1023
fn numbers(n: i64) -> array<i64> {
  mut b: array_builder<i64> := array_builder(n)
  mut i := 0
  loop {
    if i == n { break }
    b.push(at(i))
    i = i + 1
  }
  return b.build()
}
fn rows(out: region, xs: slice<i64>) -> array<Row> {
  mut b: array_builder<Row> := array_builder(out)
  mut i := 0
  loop {
    if i == xs.len() { break }
    b.push(Row { on: xs[i] < 512, id: xs[i] as i32, score: xs[i] as f64 * 0.5, name: if xs[i] % 3 == 0 { "third" } else { "no" } })
    i = i + 1
  }
  return b.build()
}
fn sum_to(hash: i64, x: i64) -> i64 = hash * 31 + x
// What a loop with branches finds: the kept ones, twice them, the running sum, and the others.
fn kept(xs: slice<i64>, k: i64) -> i64 = {
  mut hash := 1
  mut i := 0
  loop {
    if i == xs.len() { break }
    if xs[i] < k { hash = sum_to(hash, xs[i]) }
    i = i + 1
  }
  hash
}
fn sums(xs: slice<i64>, k: i64) -> i64 {
  mut hash := 1
  mut sum := 5
  mut i := 0
  loop {
    if i == xs.len() { break }
    if xs[i] < k {
      sum = sum * 3 + xs[i]
      hash = sum_to(hash, sum)
    }
    i = i + 1
  }
  return hash
}
fn check(n: i64, k: i64) -> i64 {
  xs := numbers(n)
  want := kept(xs, k)
  others := kept(xs.map(fn x { 1023 - x }).to_array(), 1024 - k)
  mut bad := 0
  if xs.where(fn x { x < k }).to_array().reduce(1, sum_to) != want { bad = bad + 1 }
  bytes := xs.map(fn x { (x / 4) as u8 }).to_array()
  if bytes.where(fn x { x < (k / 4) as u8 }).map(fn x { x as i64 }).to_array().reduce(1, sum_to) != kept(bytes.map(fn x { x as i64 }).to_array(), k / 4) { bad = bad + 2 }
  if xs.map(fn x { x as i32 }).where(fn x { x < k as i32 }).to_array().reduce(1, fn a, x { sum_to(a, x as i64) }) != want { bad = bad + 4 }
  if xs.map(fn x { x as f64 }).to_array().where(fn x { x < k as f64 }).to_array().reduce(1, fn a, x { sum_to(a, x as i64) }) != want { bad = bad + 8 }
  if xs.map(fn x { x as i16 }).where(fn x { x < k as i16 }).map(fn x { x as f32 }).to_array().reduce(1, fn a, x { sum_to(a, x as i64) }) != want { bad = bad + 16 }
  if xs.where(fn x { x < 900 || x == 905 }).where(fn x { x < k }).where(fn x { x != 1024 }).to_array().reduce(1, sum_to) != kept(xs.where(fn x { x < 900 || x == 905 }).to_array(), k) { bad = bad + 32 }
  if xs.where(fn x { x < k }).scan(5, fn a, x { a * 3 + x }).reduce(1, sum_to) != sums(xs, k) { bad = bad + 64 }
  if xs.where(fn x { x < k }).par_map(fn x { x * 3 + 1 }).to_array().map(fn x { x / 3 }).reduce(1, sum_to) != want { bad = bad + 128 }
  if xs.where(fn x { x < k }).sort().reduce(1, sum_to) != kept(xs.sort(), k) { bad = bad + 256 }
  if xs.where(fn x { x < k }).sort_by_key(fn x { 0 - x }).reduce(1, sum_to) != xs.where(fn x { x < k }).sort_by(fn a, b { b < a }).reduce(1, sum_to) { bad = bad + 256 }
  if xs.where(fn x { x < k }).sort_by(fn a, b { a < b }).reduce(1, sum_to) != kept(xs.sort(), k) { bad = bad + 256 }
  totals := xs.where(fn x { x < k }).scan(5, fn a, x { a + x }).to_array()
  floats := xs.where(fn x { x < k }).scan(5.0, fn a, x { a + x as f64 }).to_array()
  if totals.any(fn x { x < 5 }) || totals.reduce(1, sum_to) != floats.reduce(1, fn a, x { sum_to(a, x as i64) }) { bad = bad + 64 }
  if totals.len() > 0 && totals[totals.len() - 1] != 5 + xs.where(fn x { x < k }).sum() { bad = bad + 64 }
  (a, b) := xs.partition(fn x { x < k })
  if a.reduce(1, sum_to) != want || b.map(fn x { 1023 - x }).reduce(1, sum_to) != others { bad = bad + 512 }
  (c, d) := xs.where(fn x { x % 2 == 0 }).map(fn x { x + 1 }).partition(fn x { x <= k })
  even := xs.where(fn x { x % 2 == 0 }).to_array()
  if c.map(fn x { x - 1 }).reduce(1, sum_to) != kept(even, k) || c.len() + d.len() != even.len() { bad = bad + 1024 }
  if xs.where(fn x { x < k }).map(fn x { 1000000 / (x - k) }).to_array().len() != a.len() { bad = bad + 2048 }
  bad = bad + (arena r {
    rs := rows(r, xs)
    mut worse := 0
    left := rs.where(fn w { (w.id as i64) < k }).to_array()
    if left.map(fn w { w.id as i64 }).reduce(1, sum_to) != want { worse = worse + 4096 }
    if left.map(fn w { (w.score * 2.0) as i64 }).reduce(1, sum_to) != want || left.any(fn w { w.on != (w.id < 512) }) { worse = worse + 8192 }
    if rs.name.where(fn s { s == "third" }).to_array().len() != xs.where(fn x { x % 3 == 0 }).count() { worse = worse + 16384 }
    cols := rs.to_soa()
    gathered := cols.where(.on).to_array()
    if gathered.map(fn w { w.id as i64 }).reduce(1, sum_to) != kept(xs, 512) { worse = worse + 32768 }
    if cols.where(.on).id.where(fn x { x < k as i32 }).to_array().reduce(1, fn h, x { sum_to(h, x as i64) }) != kept(xs, if k < 512 { k } else { 512 }) { worse = worse + 65536 }
    if cols.where(.on).id.par_map(fn x { x as i64 * 3 + 1 }).to_array().map(fn x { x / 3 }).reduce(1, sum_to) != kept(xs, 512) { worse = worse + 65536 }
    ws := xs.map(fn x { Wide { on: x < k, a: x, b: 1, c: 2, d: 3, e: 4, f: 5, g: 6, h: 7, i: x * 2 } }).to_array()
    wide := ws.where(fn w { w.on }).to_array()
    if wide.map(fn w { w.i / 2 }).reduce(1, sum_to) != want { worse = worse + 131072 }
    columns := ws.to_soa()
    again := columns.where(.on).to_array()
    if again.map(fn w { w.i / 2 }).reduce(1, sum_to) != want { worse = worse + 262144 }
    worse
  })
  return bad
}
fn main() -> i32 {
  mut n := 0
  mut bad := 0
  loop {
    if n > 70 { break }
    ks := [0, 10, 100, 512, 900, 1000]
    mut j := 0
    loop {
      if j == ks.len() { break }
      c := check(n, ks[j])
      if c != 0 { print(template "n {n} k {ks[j]}: {c}") }
      if c != 0 { bad = bad + 1 }
      j = j + 1
    }
    n = n + 1
  }
  return if bad > 0 { 1 } else { 0 }
}
"#;
    let result = build_and_run("filtered-arrays", source);
    assert_eq!(result.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
}

/// The loop asks nothing but whether it is at its end.
#[test]
fn a_filtered_array_has_no_branch_for_an_element() {
    for (value, branches) in [
        ("xs.to_array().len()", 1),
        ("xs.where(fn x { x < k }).to_array().len()", 1),
        ("xs.where(fn x { x < k }).where(fn x { x != 3 }).map(fn x { x * 3 }).to_array().len()", 1),
        ("xs.where(fn x { x < k }).scan(0, fn a, x { x * 3 ^ a }).len()", 1),
        // Whether there is one to sort, and the end of the loop which computes the keys.
        ("xs.where(fn x { x < k }).sort_by_key(fn x { 0 - x }).len()", 3),
        // Each element would wait for the one before, also for a rejected one.
        ("xs.where(fn x { x < k }).scan(0, fn a, x { a * 3 + x }).len()", 2),
        ("{ (a, b) := xs.where(fn x { x < k }).partition(fn x { x > 0 })\n  return a.len() - b.len() }", 1),
        // It divides by zero for an element which is not kept.
        ("xs.where(fn x { x != 0 }).map(fn x { k / x }).to_array().len()", 2),
    ] {
        let source = format!("fn used(xs: slice<i64>, k: i64) -> i64 = {value}\nfn main() -> i32 = used([1, 2], 3) as i32\n");
        let mut files = SourceMap::new();
        let mir = lower_to_mir(&check(&mut files, "m", &source).hir);
        let used = mir.fns.iter().find(|f| f.name.to_string().ends_with("used")).expect("the function");
        let found = used.blocks.iter().filter(|block| matches!(block.term, align_mir::Term::Branch(..))).count();
        assert_eq!(found, branches, "{value}\n{}", align_mir::print::program_to_string(&mir));
    }
}

/// What prints or may stop the program is called for the same elements in the same order as with a branch.
#[test]
fn a_filtered_array_calls_what_somebody_can_notice() {
    if !backend_available() {
        return;
    }
    let result = build_and_run(
        "filtered-noticed",
        "fn first(x: i64) -> bool {\n  print(x)\n  return x > 1\n}\nfn second(x: i64) -> bool {\n  print(x * 10)\n  return x > 2\n}\n\
         fn inverse(x: i64) -> i64 = 100 / x\nfn main() -> i32 {\n  xs := [1, 2, 3]\n  print(xs.where(first).to_array().len())\n\
         print(xs.where(first).where(second).to_array().len())\n  (a, b) := xs.partition(second)\n  print(a.len() - b.len())\n\
         print([0, 4, 5].where(fn x { x != 0 }).map(inverse).to_array().sum())\n  print([0, 4].where(fn x { x == 0 }).map(inverse).to_array().len())\n  return 0\n}\n",
    );
    assert_eq!(String::from_utf8_lossy(&result.stdout), "1\n2\n3\n2\n1\n2\n20\n3\n30\n1\n10\n20\n30\n-1\n45\n");
    assert!(String::from_utf8_lossy(&result.stderr).contains("division by zero"), "{result:?}");
}

/// Plan 497. Bytes are filtered in blocks of 64, and what is behind them one by one.
#[test]
fn filtered_bytes_are_the_kept_ones_in_their_order() {
    if !backend_available() {
        return;
    }
    let source = r#"Pair { of: i32, by: i32 }
fn at(i: i64) -> i64 = ((i + 11) * 6364136223846793005 >> 33) & 255
fn bytes(n: i64) -> array<u8> {
  mut b: array_builder<u8> := array_builder(n)
  mut i := 0
  loop {
    if i == n { break }
    b.push(at(i) as u8)
    i = i + 1
  }
  return b.build()
}
fn word(c: u8) -> bool = (c >= 97 as u8 && c <= 122 as u8) || (c >= 65 as u8 && c <= 90 as u8) || c == 95 as u8
fn sum_to(hash: i64, x: u8) -> i64 = hash * 31 + x as i64
// What a loop with branches finds, each one changed by `mask`.
fn kept(xs: slice<u8>, k: i64, mask: i64) -> i64 {
  mut hash := 1
  mut i := 0
  loop {
    if i == xs.len() { break }
    if (xs[i] as i64) < k { hash = sum_to(hash, ((xs[i] as i64) ^ mask) as u8) }
    i = i + 1
  }
  return hash
}
fn words(xs: slice<u8>) -> i64 {
  mut hash := 1
  mut i := 0
  loop {
    if i == xs.len() { break }
    if word(xs[i]) { hash = sum_to(hash, xs[i]) }
    i = i + 1
  }
  return hash
}
fn check(n: i64, k: i64) -> i64 {
  xs := bytes(n)
  want := kept(xs, k, 0)
  mut bad := 0
  if xs.where(fn x { (x as i64) < k }).to_array().reduce(1, sum_to) != want { bad = bad + 1 }
  if bytes(n).where(fn x { (x as i64) < k }).to_array().reduce(1, sum_to) != want { bad = bad + 2 }
  if xs.where(word).to_array().reduce(1, sum_to) != words(xs) { bad = bad + 4 }
  if xs.where(fn x { (x as i64) < k }).map(fn x { x ^ 85 as u8 }).to_array().reduce(1, sum_to) != kept(xs, k, 85) { bad = bad + 8 }
  if xs.map(fn x { x as i32 }).to_array().where(fn x { x < k as i32 }).map(fn x { x as u8 }).to_array().reduce(1, sum_to) != want { bad = bad + 16 }
  if xs.map(fn x { x as f32 }).to_array().where(fn x { x < k as f32 }).map(fn x { x as u8 }).to_array().reduce(1, sum_to) != want { bad = bad + 32 }
  signed := xs.map(fn x { (x as i64 - 128) as i8 }).to_array()
  if signed.where(fn x { x as i64 + 128 < k }).to_array().map(fn x { (x as i64 + 128) as u8 }).to_array().reduce(1, sum_to) != want { bad = bad + 64 }
  if xs.where(fn x { x < 200 as u8 || x == 205 as u8 }).where(fn x { (x as i64) < k }).to_array().reduce(1, sum_to)
    != kept(xs.where(fn x { x < 200 as u8 || x == 205 as u8 }).to_array(), k, 0) { bad = bad + 128 }
  if xs.where(fn x { (x as i64) < k }).par_map(fn x { x ^ 15 as u8 }).to_array().reduce(1, sum_to) != kept(xs, k, 15) { bad = bad + 256 }
  if xs.where(fn x { (x as i64) < k }).sort().reduce(1, sum_to) != kept(xs.sort(), k, 0) { bad = bad + 512 }
  if xs.where(fn x { (x as i64) < k }).sort_by_key(fn x { x as i64 }).reduce(1, sum_to) != kept(xs.sort(), k, 0) { bad = bad + 8192 }
  if xs.where(fn x { (x as i64) < k }).sort_by(fn a: u8, b: u8 { a < b }).reduce(1, sum_to) != kept(xs.sort(), k, 0) { bad = bad + 16384 }
  arena {
    here := xs.where(fn x { (x as i64) < k }).to_array()
    if here.reduce(1, sum_to) != want { bad = bad + 1024 }
  }
  pairs := xs.map(fn x { Pair { of: x as i32, by: 2 } }).to_array()
  if pairs.of.where(fn x { x < k as i32 }).map(fn x { x as u8 }).to_array().reduce(1, sum_to) != want { bad = bad + 2048 }
  if n > 7 && xs[7..n].where(fn x { (x as i64) < k }).to_array().reduce(1, sum_to) != kept(xs[7..n], k, 0) { bad = bad + 4096 }
  return bad
}
fn main() -> i32 {
  mut n := 0
  mut bad := 0
  loop {
    if n > 200 { break }
    ks := [0, 3, 128, 250, 256]
    mut j := 0
    loop {
      if j == ks.len() { break }
      found := check(n, ks[j])
      if found != 0 && bad == 0 {
        print(n)
        print(ks[j])
        bad = found
      }
      j = j + 1
    }
    n = n + 1
  }
  // Several threads.
  bad = bad + check(300007, 128)
  print(bad)
  return 0
}
"#;
    let result = build_and_run("filtered-bytes", source);
    assert_eq!(String::from_utf8_lossy(&result.stdout), "0\n", "{}", String::from_utf8_lossy(&result.stderr));
}
