//! M6 SIMD slice 1 — the explicit fixed-width vector type `vecN<T>` (`vec2`/`vec4`/`vec8`/`vec16`
//! of a numeric scalar). Constructed from an array literal under a `vecN<T>` annotation; supports
//! elementwise `+`/`-`/`*`/`/`/`%` (lowered to LLVM vector arithmetic) and constant-lane read `v[i]`
//! (extractelement). `mask`/comparisons/`select`/`dot`/broadcast are later slices.

#[cfg(unix)]
#[path = "helpers/owned_fixture.rs"]
mod owned_fixture;

mod common;
use common::*;

#[test]
fn int_vector_add_mul_and_lane() {
    if !backend_available() {
        return;
    }
    // c = a + b = [11,22,33,44]; d = c * b = [110,440,990,1760]; d[2] = 990; 990 % 256 = 222.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [1, 2, 3, 4]\n",
        "  b: vec4<i32> := [10, 20, 30, 40]\n",
        "  c := a + b\n",
        "  d := c * b\n",
        "  return d[2]\n",
        "}\n",
    );
    let out = build_and_run("vec-int", src);
    assert_eq!(out.status.code(), Some(222));
}

#[test]
fn float_vector_arithmetic_and_lane() {
    if !backend_available() {
        return;
    }
    // a = [1.5, 2.5]; (a + a) = [3.0, 5.0]; lane 1 = 5.0; as i32 = 5.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec2<f32> := [1.5, 2.5]\n",
        "  s := a + a\n",
        "  return s[1] as i32\n",
        "}\n",
    );
    let out = build_and_run("vec-float", src);
    assert_eq!(out.status.code(), Some(5));
}

#[test]
fn int_vector_division_and_wider_width() {
    if !backend_available() {
        return;
    }
    // vec8<i32>: q = a / b lane-wise; a[5]=60, b[5]=6 → q[5]=10.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec8<i32> := [10, 20, 30, 40, 50, 60, 70, 80]\n",
        "  b: vec8<i32> := [1, 2, 3, 4, 5, 6, 7, 8]\n",
        "  q := a / b\n",
        "  return q[5]\n",
        "}\n",
    );
    let out = build_and_run("vec-div", src);
    assert_eq!(out.status.code(), Some(10));
}

// The M6 completion condition — the generated IR really uses vector types (`<4 x i32>`, `add <4 x
// i32>`, insertelement/extractelement) — is verified out-of-band via `alignc emit-llvm` (as the
// optimizer suite notes for auto-vectorization). The per-lane run tests above prove the vector
// arithmetic is correct lane-by-lane (each lane holds a distinct value, and a specific lane is read).

#[test]
fn wrong_length_literal_is_rejected() {
    // A `vec4` annotation needs exactly 4 elements.
    let src = "fn main() -> i32 {\n  a: vec4<i32> := [1, 2, 3]\n  return a[0]\n}\n";
    assert!(check_errs("vec-badlen", src));
}

#[test]
fn non_constant_lane_is_rejected() {
    // A lane index must be a constant literal.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [1, 2, 3, 4]\n",
        "  mut i := 0\n",
        "  i = 2\n",
        "  return a[i]\n",
        "}\n",
    );
    assert!(check_errs("vec-dynlane", src));
}

#[test]
fn out_of_range_lane_is_rejected() {
    let src = "fn main() -> i32 {\n  a: vec4<i32> := [1, 2, 3, 4]\n  return a[4]\n}\n";
    assert!(check_errs("vec-oob", src));
}

#[test]
fn non_numeric_element_is_rejected() {
    let src = "fn main() -> i32 {\n  a: vec4<bool> := [true, false, true, false]\n  return 0\n}\n";
    assert!(check_errs("vec-bool", src));
}

#[test]
fn invalid_width_is_rejected() {
    // Only 2/4/8/16 are valid widths; `vec3` is an unknown type.
    let src = "fn main() -> i32 {\n  a: vec3<i32> := [1, 2, 3]\n  return 0\n}\n";
    assert!(check_errs("vec-width3", src));
}

#[test]
fn a_mask_can_be_annotated_and_threaded_through_a_function() {
    if !backend_available() {
        return;
    }
    // A written `maskN<T>` type: a `let` annotation and a function parameter. The mask threads
    // through `blend`. select(a > b, a, b) = elementwise max [4, 5, 6, 8]; sum = 23.
    let src = concat!(
        "fn blend(m: mask4<i32>, a: vec4<i32>, b: vec4<i32>) -> vec4<i32> = select(m, a, b)\n",
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [1, 5, 3, 8]\n",
        "  b: vec4<i32> := [4, 2, 6, 7]\n",
        "  m: mask4<i32> := a > b\n",
        "  hi := blend(m, a, b)\n",
        "  return hi[0] + hi[1] + hi[2] + hi[3]\n",
        "}\n",
    );
    let out = build_and_run("vec-mask-annot", src);
    assert_eq!(out.status.code(), Some(23));
}

#[test]
fn a_mask_with_a_mismatched_element_or_width_is_rejected() {
    // The annotation element must match the compared vectors' element.
    let elem = "fn main() -> i32 {\n  a: vec4<i32> := [1, 2, 3, 4]\n  m: mask4<f32> := a > a\n  return 0\n}\n";
    assert!(check_errs("vec-mask-elem", elem));
    // Only 2/4/8/16 are valid mask widths.
    let width = "fn main() -> i32 {\n  a: vec4<i32> := [1, 2, 3, 4]\n  m: mask3<i32> := a > a\n  return 0\n}\n";
    assert!(check_errs("vec-mask-width", width));
}

#[test]
fn comparison_and_select_compute_elementwise_max() {
    if !backend_available() {
        return;
    }
    // m = a > b = [F, T, F, T]; select(m, a, b) = elementwise max = [4, 5, 6, 8]; sum = 23.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [1, 5, 3, 8]\n",
        "  b: vec4<i32> := [4, 2, 6, 7]\n",
        "  m := a > b\n",
        "  c := select(m, a, b)\n",
        "  return c[0] + c[1] + c[2] + c[3]\n",
        "}\n",
    );
    let out = build_and_run("vec-mask-max", src);
    assert_eq!(out.status.code(), Some(23));
}

#[test]
fn float_comparison_select_is_elementwise() {
    if !backend_available() {
        return;
    }
    // m = a < b = [T, F]; select(m, a, b) picks the smaller lane → [1.0, 2.0]; lane 0 = 1.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec2<f32> := [1.0, 9.0]\n",
        "  b: vec2<f32> := [4.0, 2.0]\n",
        "  m := a < b\n",
        "  c := select(m, a, b)\n",
        "  return c[1] as i32\n",
        "}\n",
    );
    // lane 1: a[1]=9 < b[1]=2 is false → b[1]=2.
    let out = build_and_run("vec-mask-fmin", src);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn lane_assignment_writes_one_lane() {
    if !backend_available() {
        return;
    }
    // `v[i] = x` writes a single lane: v = [10, 99, 30, 1]; sum = 140.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  mut v: vec4<i32> := [10, 20, 30, 40]\n",
        "  v[1] = 99\n",
        "  v[3] = 1\n",
        "  return v[0] + v[1] + v[2] + v[3]\n",
        "}\n",
    );
    let out = build_and_run("vec-laneset", src);
    assert_eq!(out.status.code(), Some(140));
}

#[test]
fn lane_assignment_to_an_immutable_vector_is_rejected() {
    let src = "fn main() -> i32 {\n  v: vec4<i32> := [1, 2, 3, 4]\n  v[0] = 9\n  return v[0]\n}\n";
    assert!(check_errs("vec-laneset-immut", src));
}

#[test]
fn lane_assignment_with_a_non_constant_or_oob_lane_is_rejected() {
    let dyn_lane = "fn main() -> i32 {\n  mut v: vec4<i32> := [1, 2, 3, 4]\n  mut i := 0\n  v[i] = 9\n  return v[0]\n}\n";
    assert!(check_errs("vec-laneset-dyn", dyn_lane));
    let oob = "fn main() -> i32 {\n  mut v: vec4<i32> := [1, 2, 3, 4]\n  v[4] = 9\n  return v[0]\n}\n";
    assert!(check_errs("vec-laneset-oob", oob));
}

#[test]
fn vector_load_and_store_roundtrip() {
    if !backend_available() {
        return;
    }
    // Load 4 lanes from `src`, double them, store back into the `out` slice. xs = [10,20,30,40];
    // doubled = [20,40,60,80]; ys[0] + ys[3] = 20 + 80 = 100.
    let src = concat!(
        "fn scale(src: slice<i64>, out dst: slice<i64>) {\n",
        "  v: vec4<i64> := src.load(0)\n",
        "  dst.store(0, v * 2)\n",
        "}\n",
        "fn main() -> i32 {\n",
        "  xs := [10, 20, 30, 40]\n",
        "  mut ys := [0, 0, 0, 0]\n",
        "  scale(xs, ys)\n",
        "  return (ys[0] + ys[3]) as i32\n",
        "}\n",
    );
    let out = build_and_run("vec-loadstore", src);
    assert_eq!(out.status.code(), Some(100));
}

#[test]
fn vector_load_at_an_offset() {
    if !backend_available() {
        return;
    }
    // Load starting at index 2: [30, 40, 50, 60].sum() = 180.
    let src = concat!(
        "fn tail(src: slice<i64>) -> i64 {\n",
        "  v: vec4<i64> := src.load(2)\n",
        "  return v.sum()\n",
        "}\n",
        "fn main() -> i32 {\n",
        "  xs := [10, 20, 30, 40, 50, 60]\n",
        "  return tail(xs) as i32\n",
        "}\n",
    );
    let out = build_and_run("vec-loadoff", src);
    assert_eq!(out.status.code(), Some(180));
}

#[test]
fn load_without_a_vector_annotation_is_rejected() {
    let src = "fn f(s: slice<i64>) -> i64 {\n  v := s.load(0)\n  return v.sum()\n}\nfn main() -> i32 = 0\n";
    assert!(check_errs("vec-load-noann", src));
}

#[test]
fn store_into_an_immutable_slice_is_rejected() {
    // A plain (non-`out`, non-`mut`) slice cannot be stored into.
    let src = concat!(
        "fn f(s: slice<i64>, v: vec4<i64>) {\n",
        "  s.store(0, v)\n",
        "}\n",
        "fn main() -> i32 = 0\n",
    );
    assert!(check_errs("vec-store-immut", src));
}

#[test]
fn load_store_element_type_mismatch_is_rejected() {
    // The slice element type must match the vector element type.
    let src = "fn f(s: slice<i32>) -> i64 {\n  v: vec4<i64> := s.load(0)\n  return v.sum()\n}\nfn main() -> i32 = 0\n";
    assert!(check_errs("vec-load-elem", src));
}

#[test]
fn vector_sum_reduction() {
    if !backend_available() {
        return;
    }
    // v.sum() = 10+20+30+40 = 100; and a non-local float receiver: (a+b).sum() = (2.5+3.5) = 6.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  v: vec4<i32> := [10, 20, 30, 40]\n",
        "  a: vec2<f32> := [1.5, 2.5]\n",
        "  b: vec2<f32> := [1.0, 1.0]\n",
        "  return v.sum() + ((a + b).sum() as i32)\n",
        "}\n",
    );
    let out = build_and_run("vec-sum", src);
    assert_eq!(out.status.code(), Some(106));
}

#[test]
fn an_invalid_reduction_receiver_reports_one_error() {
    // The speculative vec-vs-array receiver check rolls back its diagnostics when the receiver is
    // not a vector, so an undefined receiver yields exactly one error (not a duplicate from the
    // array path re-checking it).
    for m in ["sum", "min", "max"] {
        let src = format!("fn main() -> i32 {{\n  return undefinedthing.{m}() as i32\n}}\n");
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, "vec-dup", &src);
        let n = align_driver::format_diagnostics(&sm, &checked.diags).matches("error:").count();
        assert_eq!(n, 1, "`.{m}()` on an undefined receiver should report exactly one error, got {n}");
    }
}

#[test]
fn array_pipeline_sum_still_works() {
    if !backend_available() {
        return;
    }
    // The fused array pipeline `xs.map(f).sum()` (a separate path) is unaffected: 2*(1+2+3+4) = 20.
    let src = concat!(
        "fn dbl(x: i64) -> i64 = x * 2\n",
        "fn main() -> i32 {\n",
        "  a := [1, 2, 3, 4]\n",
        "  return a.map(dbl).sum() as i32\n",
        "}\n",
    );
    let out = build_and_run("arr-map-sum", src);
    assert_eq!(out.status.code(), Some(20));
}

#[test]
fn vector_min_and_max_reductions() {
    if !backend_available() {
        return;
    }
    // a.max() = 40, a.min() = 10, difference = 30.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [30, 10, 40, 20]\n",
        "  return a.max() - a.min()\n",
        "}\n",
    );
    let out = build_and_run("vec-minmax", src);
    assert_eq!(out.status.code(), Some(30));
}

#[test]
fn float_and_unsigned_min_max() {
    if !backend_available() {
        return;
    }
    // float max = 9.0 → 9; and an unsigned vector min = 7 → exercises the umin intrinsic. 9 + 7 = 16.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  f: vec4<f32> := [3.5, 1.5, 9.0, 2.0]\n",
        "  u: vec4<u32> := [42, 7, 100, 13]\n",
        "  return (f.max() as i32) + (u.min() as i32)\n",
        "}\n",
    );
    let out = build_and_run("vec-minmax-fu", src);
    assert_eq!(out.status.code(), Some(16));
}

#[test]
fn min_max_on_a_non_local_vector_receiver() {
    if !backend_available() {
        return;
    }
    // The reduction works on any vector-valued receiver, not just a local: an arithmetic expression
    // and a function return. (a + b).max() = [41,32,23,14].max() = 41; mk().min() = 2; sum = 43.
    let src = concat!(
        "fn mk() -> vec4<i32> = [5, 8, 2, 9]\n",
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [1, 2, 3, 4]\n",
        "  b: vec4<i32> := [40, 30, 20, 10]\n",
        "  return (a + b).max() + mk().min()\n",
        "}\n",
    );
    let out = build_and_run("vec-minmax-recv", src);
    assert_eq!(out.status.code(), Some(43));
}

#[test]
fn array_pipeline_min_still_routes_to_the_array_reduction() {
    if !backend_available() {
        return;
    }
    // A `.where(p)` pipeline receiver must still reach the array reduction (not be mis-checked as a
    // vector). Keep values > 2 → [5, 9]; min = 5.
    let src = concat!(
        "fn busy(x: i64) -> bool = x > 2\n",
        "fn main() -> i32 {\n",
        "  a := [1, 5, 2, 9]\n",
        "  return a.where(busy).min() as i32\n",
        "}\n",
    );
    let out = build_and_run("arr-where-min", src);
    assert_eq!(out.status.code(), Some(5));
}

#[test]
fn array_min_max_still_works() {
    if !backend_available() {
        return;
    }
    // The array reduction `arr.min()` (a separate path) is unaffected: min([5,2,8,1]) = 1.
    let src = "fn main() -> i32 {\n  a := [5, 2, 8, 1]\n  return a.min() as i32\n}\n";
    let out = build_and_run("arr-min", src);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn dot_is_the_vector_dot_product() {
    if !backend_available() {
        return;
    }
    // dot([1,2,3,4], [10,20,30,40]) = 10+40+90+160 = 300; the process exit code is 300 % 256 = 44.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [1, 2, 3, 4]\n",
        "  b: vec4<i32> := [10, 20, 30, 40]\n",
        "  return dot(a, b)\n",
        "}\n",
    );
    let out = build_and_run("vec-dot", src);
    assert_eq!(out.status.code(), Some(44));
}

#[test]
fn float_dot_product() {
    if !backend_available() {
        return;
    }
    // dot([1.5, 2.0], [4.0, 3.0]) = 6.0 + 6.0 = 12.0; as i32 = 12.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec2<f32> := [1.5, 2.0]\n",
        "  b: vec2<f32> := [4.0, 3.0]\n",
        "  return dot(a, b) as i32\n",
        "}\n",
    );
    let out = build_and_run("vec-dotf", src);
    assert_eq!(out.status.code(), Some(12));
}

#[test]
fn dot_on_mismatched_or_non_vectors_is_rejected() {
    // Different widths.
    let m = "fn main() -> i32 {\n  a: vec4<i32> := [1, 2, 3, 4]\n  b: vec2<i32> := [1, 2]\n  return dot(a, b)\n}\n";
    assert!(check_errs("vec-dot-width", m));
    // A non-vector operand.
    let s = "fn main() -> i32 {\n  a: vec4<i32> := [1, 2, 3, 4]\n  return dot(a, 5)\n}\n";
    assert!(check_errs("vec-dot-scalar", s));
}

#[test]
fn array_dot_still_works() {
    if !backend_available() {
        return;
    }
    // The array-pipeline `xs.dot(ys)` (a separate method terminal) is unaffected by the vector
    // free-function `dot(a, b)`. dot([1,2,3],[4,5,6]) = 4+10+18 = 32 (i64 array elements → cast).
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a := [1, 2, 3]\n",
        "  b := [4, 5, 6]\n",
        "  return a.dot(b) as i32\n",
        "}\n",
    );
    let out = build_and_run("arr-dot", src);
    assert_eq!(out.status.code(), Some(32));
}

#[test]
fn scalar_broadcasts_in_vector_arithmetic() {
    if !backend_available() {
        return;
    }
    // A scalar on the right of a vector op broadcasts across the lanes:
    // c = a + 5 = [15, 25, 35, 45]; d = c * 2 = [30, 50, 70, 90]; d[1] + d[3] = 50 + 90 = 140.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [10, 20, 30, 40]\n",
        "  c := a + 5\n",
        "  d := c * 2\n",
        "  return d[1] + d[3]\n",
        "}\n",
    );
    let out = build_and_run("vec-bcast", src);
    assert_eq!(out.status.code(), Some(140));
}

#[test]
fn sum_where_is_a_masked_horizontal_sum() {
    if !backend_available() {
        return;
    }
    // The draft §9 example: sum the lanes above 80. scores = [70,90,60,85]; >80 → 90 + 85 = 175.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  scores: vec4<i32> := [70, 90, 60, 85]\n",
        "  m := scores > 80\n",
        "  return scores.sum_where(m)\n",
        "}\n",
    );
    let out = build_and_run("vec-sumwhere", src);
    assert_eq!(out.status.code(), Some(175));
}

#[test]
fn broadcasting_a_mismatched_scalar_type_is_rejected() {
    // A float scalar cannot broadcast into an int vector.
    let src = "fn main() -> i32 {\n  a: vec4<i32> := [1, 2, 3, 4]\n  c := a + 2.0\n  return c[0]\n}\n";
    assert!(check_errs("vec-bcast-mismatch", src));
}

#[test]
fn scalar_on_the_left_of_a_vector_broadcasts() {
    if !backend_available() {
        return;
    }
    // A scalar on the LEFT broadcasts too, with operand order preserved for non-commutative ops:
    // s = 10 + a = [11,12,13,14]; d = 20 - a = [19,18,17,16]; m = 2 < a = [F,F,T,T];
    // select(m, s, d) = [19, 18, 13, 14]; sum = 64.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [1, 2, 3, 4]\n",
        "  s := 10 + a\n",
        "  d := 20 - a\n",
        "  m := 2 < a\n",
        "  picked := select(m, s, d)\n",
        "  return picked[0] + picked[1] + picked[2] + picked[3]\n",
        "}\n",
    );
    let out = build_and_run("vec-scalar-left", src);
    assert_eq!(out.status.code(), Some(64));
}

#[test]
fn a_mismatched_scalar_type_broadcasting_into_a_vector_is_rejected() {
    // A float scalar cannot broadcast into an int vector — in either operand order.
    let left = "fn main() -> i32 {\n  a: vec4<i32> := [1, 2, 3, 4]\n  c := 2.0 + a\n  return c[0]\n}\n";
    assert!(check_errs("vec-bcast-left-mismatch", left));
    let right = "fn main() -> i32 {\n  a: vec4<i32> := [1, 2, 3, 4]\n  c := a + 2.0\n  return c[0]\n}\n";
    assert!(check_errs("vec-bcast-right-mismatch", right));
}

#[test]
fn select_broadcast_order_bits_and_cached_import() {
    if !backend_available() { return; }
    let source = fixture("crates/align_driver/tests/fixtures/vec_select_broadcast.align");
    let library = "module blend\npub fn pick<T>(m:mask2<u64>,v:vec2<u64>,value:u64,yes:T,no:T)->T {\n blended:=select(m,v,value)\n if blended[0] == v[0] && blended[1] == value { return yes }\n return no\n}\n";
    let files = [("main.align", source), ("blend.align", library)];
    let expected = "1\n2\n3\n1\n3\n2\n1\n4\n1\n3\n5\n1\n1\n99\n";
    let whole = build_and_run_multi("select-broadcast-whole", &files, "main.align");
    assert!(whole.status.success(), "{whole:?}");
    assert_eq!(whole.stdout, expected.as_bytes());

    let project = Proj::new("select-broadcast-units", &files, "main.align");
    let cache = project.cache();
    for warm in [false, true] {
        let units = thin_build(&project, &cache, 1);
        assert!(if warm { units.all_hit() } else { units.all_miss() });
        assert_eq!(units.run(&project), expected);
    }
}

/// Any numeric value may become a lane, so each producer below must certify through its own
/// source: chunk headers, vector/mask/fixed-array elements and lengths, a contracted negation,
/// a by-value C record, a native error code, and a callback record joined across enum monomorphs.
#[test]
fn vector_lanes_certify_indirect_numeric_producers() {
    if !backend_available() { return; }
    let source = fixture("crates/align_driver/tests/fixtures/vec_lane_producers.align");
    // `fs.read_file("/dev/null/child")` fails with ENOTDIR, whose value is 20 on every target.
    let expected = "1.5\n18.0\n36\n7\n276\n5.0\n2.0\n13\n401\n11\n20\n";
    for output in [
        build_and_run("vec-lane-producers", source),
        build_per_unit_multi("vec-lane-producers-units", &[("main.align", source)], "main.align").link_and_run(),
    ] {
        assert!(output.status.success(), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    }
}

#[test]
fn select_broadcast_data_domains() {
    let mut program = String::new();
    for width in [2, 4, 8, 16] {
        for element in ["i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64", "f32", "f64"] {
            program.push_str(&format!("fn blend_{width}_{element}(m:mask{width}<{element}>, v:vec{width}<{element}>, x:{element})->vec{width}<{element}> = select(m, x, select(m, v, x))\n"));
        }
    }
    program.push_str("fn main() {}\n");
    assert!(!check_errs("select-broadcast-positive", &program));
    for (name, body) in [
        ("two-scalars", "return select(m, 1, 2)"),
        ("signed", "x: u32 := 1; return select(m, x, v)"),
        ("width", "x: i16 := 1; return select(m, v, x)"),
        ("float", "return select(m, 1.5, v)"),
        ("bool", "return select(m, v, false)"),
        ("left-array", "a := select(m, [1, 2], v); return a"),
        ("lane-width", "x: vec2<i16> := [0, 0]; return select(x == 0, 1, v)"),
        ("lane-count", "x: vec4<i32> := [0, 0, 0, 0]; return select(x == 0, v, 1)"),
    ] {
        let program = format!("fn bad(m:mask2<i32>,v:vec2<i32>)->vec2<i32> {{ {body} }}\nfn main() {{}}\n");
        assert!(check_errs(&format!("select-broadcast-{name}"), &program), "{name}");
    }
}

#[test]
fn select_with_a_non_mask_first_arg_is_rejected() {
    // `select`'s first argument must be a mask (a vector comparison result), not a vector.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [1, 2, 3, 4]\n",
        "  b: vec4<i32> := [4, 3, 2, 1]\n",
        "  c := select(a, a, b)\n",
        "  return c[0]\n",
        "}\n",
    );
    assert!(check_errs("vec-sel-nomask", src));
}

#[test]
fn select_width_mismatch_is_rejected() {
    // The mask width must match the vectors' width.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [1, 2, 3, 4]\n",
        "  b: vec4<i32> := [4, 3, 2, 1]\n",
        "  p: vec2<i32> := [1, 2]\n",
        "  q: vec2<i32> := [2, 1]\n",
        "  m := p > q\n",
        "  c := select(m, a, b)\n",
        "  return c[0]\n",
        "}\n",
    );
    assert!(check_errs("vec-sel-width", src));
}

#[test]
fn remainder_on_vectors_is_accepted() {
    // Elementwise `%` is now a supported vector op (guarded lane-wise like the scalar path); this is
    // a no-error smoke check — the runtime lane-wise behavior is covered by the `*_remainder_*` tests.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [1, 2, 3, 4]\n",
        "  b: vec4<i32> := [1, 2, 3, 4]\n",
        "  c := a % b\n",
        "  return c[0]\n",
        "}\n",
    );
    assert!(!check_errs("vec-rem", src));
}

#[test]
fn vector_bitwise_invalid_domain_is_rejected() {
    for op in ["&", "|", "^", "<<", ">>"] {
        for (left, right) in [
            ("vec4<f32>", "vec4<f32>"),
            ("vec4<i32>", "vec2<i32>"),
            ("vec4<i32>", "vec4<u32>"),
            ("vec4<i32>", "vec4<i64>"),
            ("vec4<i32>", "f32"),
            ("mask4<i32>", "mask4<i32>"),
        ] {
            let source =
                format!("fn bad(a:{left},b:{right}) {{ value := a {op} b }}\nfn main() {{}}\n");
            assert!(check_errs("vector-bitwise-domain", &source), "{source}");
        }
    }
    for expression in [
        "~floating",
        "-integer",
        "!integer",
        "integer && integer",
        "integer | missing()",
    ] {
        let source = format!(
            "fn bad(integer:vec4<i32>,floating:vec4<f32>) {{ value := {expression} }}\nfn main() {{}}\n"
        );
        assert!(check_errs("vector-unary-domain", &source), "{source}");
    }
}

#[test]
#[cfg(unix)]
fn integer_vector_broadcast_evaluates_operands_once_in_order() {
    owned_fixture::run(
        "integer_vector_broadcast_evaluates_operands_once_in_order",
        |_| {
            if !backend_available() {
                return;
            }
            let source = r#"
fn scalar() -> i32 { print(1); return 3 }
fn vector() -> vec2<i32> { print(2); return [4, 5] }
fn identity<T>(value:T) -> T = value
fn left() -> vec2<i32> = scalar() | vector()
fn right() -> vec2<i32> = vector() ^ scalar()
fn nested() -> vec2<i32> = (scalar() + 1) << vector()
fn generic(x:i32,v:vec2<i32>) -> vec2<i32> = identity(x) & identity(v)
fn literal(v:vec2<i32>) -> vec2<i32> = [1, 2] | v
fn arithmetic(x:i32,v:vec2<i32>) -> vec2<i32> = x + v
fn main() -> i32 {
  a := left()
  b := right()
  c := nested()
  d := generic(3, a)
  e := literal(b)
  f := arithmetic(3, a)
  print(a[0]); print(b[1]); print(c[0]); print(d[0]); print(e[1]); print(f[0])
  return 0
}

"#;
            let expected = "1\n2\n2\n1\n1\n2\n7\n6\n64\n3\n6\n10\n";
            for result in [
                build_and_run("vector-broadcast-order", source),
                build_per_unit_multi(
                    "vector-broadcast-order-units",
                    &[("main.align", source)],
                    "main.align",
                )
                .link_and_run(),
            ] {
                assert!(result.status.success(), "{result:?}");
                assert_eq!(String::from_utf8_lossy(&result.stdout), expected);
            }
        },
    );
}

#[test]
#[cfg(unix)]
fn integer_vector_bitwise_shift_type_lane_matrix() {
    owned_fixture::run("integer_vector_bitwise_shift_type_lane_matrix", |_| {
        if !backend_available() {
            return;
        }
        let mut source = String::new();
        let mut calls = String::from("fn main() -> i32 {\n");
        for signed in [false, true] {
            for bits in [8u32, 16, 32, 64] {
                let mask = (1i128 << bits) - 1;
                let value = |raw: i128| {
                    let raw = raw & mask;
                    if signed && raw & (1i128 << (bits - 1)) != 0 {
                        raw - (1i128 << bits)
                    } else {
                        raw
                    }
                };
                let scalar = format!("{}{bits}", if signed { "i" } else { "u" });
                for lanes in [2u8, 4, 8, 16] {
                    let name = format!("check_{scalar}_{lanes}");
                    let vector = format!("vec{lanes}<{scalar}>");
                    let left: Vec<i128> = (0..lanes)
                        .map(|lane| {
                            value(match lane % 4 {
                                0 => -7,
                                1 => 5,
                                2 => 1i128 << (bits - 1),
                                _ => mask >> 1,
                            })
                        })
                        .collect();
                    let right: Vec<i128> = (0..lanes)
                        .map(|lane| value(i128::from(lane) * 17 - 1))
                        .collect();
                    let literal = |values: &[i128]| {
                        values
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(",")
                    };
                    source.push_str(&format!("fn {name}() -> bool {{\n a:{vector}:=[{}]\n b:{vector}:=[{}]\n k:{scalar}:=3\n", literal(&left), literal(&right)));
                    let mut ordinal = 0;
                    for operator in ["&", "|", "^", "<<", ">>"] {
                        for (lhs, rhs, scalar_left, scalar_right) in [
                            ("a", "b", false, false),
                            ("a", "k", false, true),
                            ("k", "b", true, false),
                        ] {
                            source.push_str(&format!(
                                " r{ordinal}:{vector}:={lhs} {operator} {rhs}\n"
                            ));
                            for lane in 0..lanes {
                                let a = if scalar_left {
                                    3
                                } else {
                                    left[usize::from(lane)]
                                };
                                let b = if scalar_right {
                                    3
                                } else {
                                    right[usize::from(lane)]
                                };
                                let shift = b & i128::from(bits - 1);
                                let expected = value(match operator {
                                    "&" => a & b,
                                    "|" => a | b,
                                    "^" => a ^ b,
                                    "<<" => (a & mask) << shift,
                                    _ => a >> shift,
                                });
                                source.push_str(&format!(
                                    " if r{ordinal}[{lane}] != {expected} {{ return false }}\n"
                                ));
                            }
                            ordinal += 1;
                        }
                    }
                    for count in [
                        0,
                        i128::from(bits - 1),
                        i128::from(bits),
                        i128::from(bits + 1),
                        value(-1),
                    ] {
                        for operator in ["<<", ">>"] {
                            source.push_str(&format!(" r{ordinal}:=a {operator} {count}\n"));
                            let shift = count & i128::from(bits - 1);
                            for (lane, input) in left.iter().enumerate() {
                                let expected = value(if operator == "<<" {
                                    (input & mask) << shift
                                } else {
                                    input >> shift
                                });
                                source.push_str(&format!(
                                    " if r{ordinal}[{lane}] != {expected} {{ return false }}\n"
                                ));
                            }
                            ordinal += 1;
                        }
                    }
                    source.push_str(" complement:=~a\n");
                    for (lane, input) in left.iter().enumerate() {
                        source.push_str(&format!(
                            " if complement[{lane}] != {} {{ return false }}\n",
                            value(!input)
                        ));
                    }
                    source.push_str(" return true\n}\n");
                    calls.push_str(&format!(" if !{name}() {{ return 1 }}\n"));
                }
            }
        }
        calls.push_str(" return 0\n}\n");
        source.push_str(&calls);
        for result in [
            build_and_run("integer-vector-matrix", &source),
            build_per_unit_multi(
                "integer-vector-matrix-units",
                &[("main.align", &source)],
                "main.align",
            )
            .link_and_run(),
        ] {
            assert!(result.status.success(), "{result:?}");
        }
    });
}

#[test]
fn element_wise_float_vector_math() {
    if !backend_available() {
        return;
    }
    // The unary float math ops apply lane-wise to a float vector, via the LLVM vector intrinsic.
    // sqrt([1,4,9,16]) = [1,2,3,4] → sum 10.
    let sqrt = concat!(
        "fn main() -> i32 {\n",
        "  v: vec4<f32> := [1.0, 4.0, 9.0, 16.0]\n",
        "  w := v.sqrt()\n",
        "  return (w[0] + w[1] + w[2] + w[3]) as i32\n",
        "}\n",
    );
    assert_eq!(build_and_run("vec-sqrt", sqrt).status.code(), Some(10));
    // abs([-3,5,-2,4]) = [3,5,2,4] → sum 14.
    let abs = concat!(
        "fn main() -> i32 {\n",
        "  v: vec4<f32> := [0.0 - 3.0, 5.0, 0.0 - 2.0, 4.0]\n",
        "  w := v.abs()\n",
        "  return (w[0] + w[1] + w[2] + w[3]) as i32\n",
        "}\n",
    );
    assert_eq!(build_and_run("vec-abs", abs).status.code(), Some(14));
    // floor([1.7,2.2,3.9,4.5]) = [1,2,3,4] → sum 10.
    let floor = concat!(
        "fn main() -> i32 {\n",
        "  v: vec4<f64> := [1.7, 2.2, 3.9, 4.5]\n",
        "  w := v.floor()\n",
        "  return (w[0] + w[1] + w[2] + w[3]) as i32\n",
        "}\n",
    );
    assert_eq!(build_and_run("vec-floor", floor).status.code(), Some(10));
}

#[test]
fn vector_math_lowers_to_the_vector_intrinsic() {
    if !backend_available() {
        return;
    }
    // The element-wise op must emit the *vector* intrinsic (`llvm.sqrt.v4f32`), not a per-lane loop.
    let ir = emit_llvm(concat!(
        "fn main() -> i32 {\n",
        "  v: vec4<f32> := [1.0, 4.0, 9.0, 16.0]\n",
        "  w := v.sqrt()\n",
        "  return w[0] as i32\n",
        "}\n",
    ));
    assert!(ir.contains("llvm.sqrt.v4f32"), "expected vector sqrt intrinsic, got:\n{ir}");
}

#[test]
fn elementary_exp_log_family_lowers_to_every_vector_intrinsic() {
    if !backend_available() {
        return;
    }
    let mut source = String::new();
    for lanes in [2, 4, 8, 16] {
        for bits in [32, 64] {
            for operation in ["exp", "exp2", "log", "log2", "log10"] {
                source.push_str(&format!(
                    "pub fn {operation}_{lanes}_{bits}(x: vec{lanes}<f{bits}>) -> vec{lanes}<f{bits}> = x.{operation}()\n"
                ));
            }
        }
    }
    source.push_str("fn main() -> i32 = 0\n");
    let ir = emit_llvm(&source);
    for lanes in [2, 4, 8, 16] {
        for bits in [32, 64] {
            for operation in ["exp", "exp2", "log", "log2", "log10"] {
                assert!(
                    ir.contains(&format!("@llvm.{operation}.v{lanes}f{bits}")),
                    "missing llvm.{operation}.v{lanes}f{bits}:\n{ir}",
                );
            }
        }
    }
    assert!(
        !ir.contains("align.math.visibility"),
        "ordinary raw IR must not carry explain-only math metadata:\n{ir}",
    );
}

#[test]
fn elementary_exp_log_special_values_are_lane_wise_at_every_width() {
    if !backend_available() {
        return;
    }
    let mut source = String::new();
    let mut checks = Vec::new();
    for lanes in [2, 4, 8, 16] {
        for bits in [32, 64] {
            let name = format!("check_{lanes}_{bits}");
            checks.push(name.clone());
            let repeated = |value: &str| std::iter::repeat_n(value, lanes).collect::<Vec<_>>().join(", ");
            source.push_str(&format!("fn {name}() -> i32 {{\n"));
            source.push_str(&format!("  zero: f{bits} := 0.0\n  neg_zero: f{bits} := -0.0\n  one: f{bits} := 1.0\n  high: f{bits} := 10000.0\n"));
            source.push_str("  inf := one / zero\n  neg_inf := zero - inf\n  nan := zero / zero\n  neg_one := zero - one\n  low := zero - high\n");
            for (vector, value) in [
                ("zeros", "zero"),
                ("neg_zeros", "neg_zero"),
                ("ones", "one"),
                ("infs", "inf"),
                ("neg_infs", "neg_inf"),
                ("nans", "nan"),
                ("neg_ones", "neg_one"),
                ("highs", "high"),
                ("lows", "low"),
            ] {
                source.push_str(&format!(
                    "  {vector}: vec{lanes}<f{bits}> := [{}]\n",
                    repeated(value),
                ));
            }
            source.push_str("  exp_zero := zeros.exp()\n  exp_neg_zero := neg_zeros.exp()\n  exp_neg_inf := neg_infs.exp()\n  exp_inf := infs.exp()\n  exp_nan := nans.exp()\n  exp_high := highs.exp()\n  exp_low := lows.exp()\n");
            source.push_str("  exp2_zero := zeros.exp2()\n  exp2_neg_zero := neg_zeros.exp2()\n  exp2_neg_inf := neg_infs.exp2()\n  exp2_inf := infs.exp2()\n  exp2_nan := nans.exp2()\n  exp2_high := highs.exp2()\n  exp2_low := lows.exp2()\n");
            source.push_str("  log_one := ones.log()\n  log_zero := zeros.log()\n  log_neg_zero := neg_zeros.log()\n  log_inf := infs.log()\n  log_neg := neg_ones.log()\n  log_neg_inf := neg_infs.log()\n  log_nan := nans.log()\n");
            source.push_str("  log2_one := ones.log2()\n  log2_zero := zeros.log2()\n  log2_neg_zero := neg_zeros.log2()\n  log2_inf := infs.log2()\n  log2_neg := neg_ones.log2()\n  log2_neg_inf := neg_infs.log2()\n  log2_nan := nans.log2()\n");
            source.push_str("  log10_one := ones.log10()\n  log10_zero := zeros.log10()\n  log10_neg_zero := neg_zeros.log10()\n  log10_inf := infs.log10()\n  log10_neg := neg_ones.log10()\n  log10_neg_inf := neg_infs.log10()\n  log10_nan := nans.log10()\n");
            for lane in 0..lanes {
                source.push_str(&format!(
                    "  if exp_zero[{lane}] != one || exp_neg_zero[{lane}] != one || exp_neg_inf[{lane}].to_bits() != 0 || exp_inf[{lane}] != inf || !exp_nan[{lane}].is_nan() || exp_high[{lane}] != inf || exp_low[{lane}] < zero {{ return 1 }}\n",
                ));
                source.push_str(&format!(
                    "  if exp2_zero[{lane}] != one || exp2_neg_zero[{lane}] != one || exp2_neg_inf[{lane}].to_bits() != 0 || exp2_inf[{lane}] != inf || !exp2_nan[{lane}].is_nan() || exp2_high[{lane}] != inf || exp2_low[{lane}] < zero {{ return 2 }}\n",
                ));
                source.push_str(&format!(
                    "  if log_one[{lane}] != zero || log_zero[{lane}] != neg_inf || log_neg_zero[{lane}] != neg_inf || log_inf[{lane}] != inf || !log_neg[{lane}].is_nan() || !log_neg_inf[{lane}].is_nan() || !log_nan[{lane}].is_nan() {{ return 3 }}\n",
                ));
                source.push_str(&format!(
                    "  if log2_one[{lane}] != zero || log2_zero[{lane}] != neg_inf || log2_neg_zero[{lane}] != neg_inf || log2_inf[{lane}] != inf || !log2_neg[{lane}].is_nan() || !log2_neg_inf[{lane}].is_nan() || !log2_nan[{lane}].is_nan() {{ return 4 }}\n",
                ));
                source.push_str(&format!(
                    "  if log10_one[{lane}] != zero || log10_zero[{lane}] != neg_inf || log10_neg_zero[{lane}] != neg_inf || log10_inf[{lane}] != inf || !log10_neg[{lane}].is_nan() || !log10_neg_inf[{lane}].is_nan() || !log10_nan[{lane}].is_nan() {{ return 5 }}\n",
                ));
            }
            source.push_str("  return 0\n}\n");
        }
    }
    source.push_str("fn main() -> i32 {\n");
    for check in checks {
        source.push_str(&format!("  if {check}() != 0 {{ return 1 }}\n"));
    }
    source.push_str("  return 0\n}\n");
    assert_eq!(
        build_and_run("vec-elementary-special", &source).status.code(),
        Some(0),
    );
}

#[test]
fn integer_vector_math_is_rejected() {
    // The unary float ops are float-only; an integer vector has no `sqrt`.
    assert!(check_errs(
        "vec-int-sqrt",
        "fn main() -> i32 {\n  v: vec4<i32> := [1, 4, 9, 16]\n  w := v.sqrt()\n  return w[0]\n}\n",
    ));
    assert!(check_errs(
        "vec-int-exp",
        "fn main() -> i32 {\n  v: vec4<i32> := [1, 2, 3, 4]\n  w := v.exp()\n  return w[0]\n}\n",
    ));
}

#[test]
fn element_wise_binary_vector_min_max() {
    if !backend_available() {
        return;
    }
    // `a.min(b)` / `a.max(b)` with a vector argument are element-wise (one SIMD instruction each),
    // distinct from the no-arg reduction `v.min()`. Works on float and integer vectors.
    let fmin = concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<f32> := [1.0, 5.0, 3.0, 8.0]\n",
        "  b: vec4<f32> := [4.0, 2.0, 6.0, 7.0]\n",
        "  lo := a.min(b)\n",
        "  return (lo[0] + lo[1] + lo[2] + lo[3]) as i32\n",
        "}\n",
    );
    assert_eq!(build_and_run("vec-bin-min", fmin).status.code(), Some(13)); // [1,2,3,7]
    let imax = concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [1, 5, 3, 8]\n",
        "  b: vec4<i32> := [4, 2, 6, 7]\n",
        "  hi := a.max(b)\n",
        "  return hi[0] + hi[1] + hi[2] + hi[3]\n",
        "}\n",
    );
    assert_eq!(build_and_run("vec-bin-max", imax).status.code(), Some(23)); // [4,5,6,8]
}

#[test]
fn integer_vector_abs() {
    if !backend_available() {
        return;
    }
    // abs vectorizes for integer vectors too (one `pabsd`-style instruction). |[-3,5,-2,4]| → 14.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  v: vec4<i32> := [0 - 3, 5, 0 - 2, 4]\n",
        "  w := v.abs()\n",
        "  return w[0] + w[1] + w[2] + w[3]\n",
        "}\n",
    );
    assert_eq!(build_and_run("vec-int-abs", src).status.code(), Some(14));
}

#[test]
fn binary_vector_min_max_lowers_to_the_vector_intrinsic() {
    if !backend_available() {
        return;
    }
    let ir = emit_llvm(concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [1, 5, 3, 8]\n",
        "  b: vec4<i32> := [4, 2, 6, 7]\n",
        "  hi := a.max(b)\n",
        "  return hi[0] as i32\n",
        "}\n",
    ));
    assert!(ir.contains("llvm.smax.v4i32"), "expected vector smax intrinsic, got:\n{ir}");
}

#[test]
fn pow_on_a_vector_is_rejected() {
    // `pow` lowers to a libcall, not a lane-wise instruction, so it stays scalar-only.
    assert!(check_errs(
        "vec-pow",
        "fn main() -> i32 {\n  a: vec4<f32> := [1.0, 2.0, 3.0, 4.0]\n  w := a.pow(a)\n  return w[0] as i32\n}\n",
    ));
}

#[test]
fn fused_multiply_add_scalar_and_vector() {
    if !backend_available() {
        return;
    }
    // `fma(a, b, c)` = a*b + c with one rounding, a free builtin (like `dot`/`select`).
    // Scalar: 2*3 + 1 = 7.
    let scalar = "fn main() -> i32 {\n  return fma(2.0, 3.0, 1.0) as i32\n}\n";
    assert_eq!(build_and_run("fma-scalar", scalar).status.code(), Some(7));
    // Vector: [1,2,3,4]*10 + 1 = [11,21,31,41] → 104.
    let vec = concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<f32> := [1.0, 2.0, 3.0, 4.0]\n",
        "  b: vec4<f32> := [10.0, 10.0, 10.0, 10.0]\n",
        "  c: vec4<f32> := [1.0, 1.0, 1.0, 1.0]\n",
        "  r := fma(a, b, c)\n",
        "  return (r[0] + r[1] + r[2] + r[3]) as i32\n",
        "}\n",
    );
    assert_eq!(build_and_run("fma-vec", vec).status.code(), Some(104));
}

#[test]
fn fma_lowers_to_the_vector_intrinsic() {
    if !backend_available() {
        return;
    }
    let ir = emit_llvm(concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<f32> := [1.0, 2.0, 3.0, 4.0]\n",
        "  b: vec4<f32> := [10.0, 10.0, 10.0, 10.0]\n",
        "  c: vec4<f32> := [1.0, 1.0, 1.0, 1.0]\n",
        "  r := fma(a, b, c)\n",
        "  return r[0] as i32\n",
        "}\n",
    ));
    assert!(ir.contains("llvm.fma.v4f32"), "expected vector fma intrinsic, got:\n{ir}");
}

#[test]
fn fma_is_float_only_and_takes_three_args() {
    // Integer operands have no fused multiply-add here (float-only).
    assert!(check_errs("fma-int", "fn main() -> i32 {\n  return fma(2, 3, 1)\n}\n"));
    // It needs exactly three operands.
    assert!(check_errs("fma-arity", "fn main() -> i32 {\n  return fma(2.0, 3.0) as i32\n}\n"));
}

// ---------------------------------------------------------------------------
// Lane-wise remainder `%` (M6). The elementwise integer `/`/`%` carry the same divisor guard as
// the scalar path (`lower_int_div` ⇄ `lower_vec_div`): any zero divisor lane aborts, and a signed
// `INT_MIN / -1` lane wraps to the defined two's-complement result. Float `%` is IEEE `frem`, no
// guard. Divisors are passed through `vecN<T>` params so the guard runs at runtime (not const-folded).
// ---------------------------------------------------------------------------

#[test]
fn signed_vector_remainder_lane_wise() {
    if !backend_available() {
        return;
    }
    // `[17,20,33,44] % [5,6,7,8]` = `[2,2,5,4]`; lane 2 = 33 % 7 = 5.
    let src = concat!(
        "fn rem4(a: vec4<i32>, b: vec4<i32>) -> vec4<i32> = a % b\n",
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [17, 20, 33, 44]\n",
        "  b: vec4<i32> := [5, 6, 7, 8]\n",
        "  q := rem4(a, b)\n",
        "  return q[2]\n",
        "}\n",
    );
    let out = build_and_run("vrem-i32", src);
    assert_eq!(out.status.code(), Some(5));
}

#[test]
fn signed_vector_remainder_negative_dividend() {
    if !backend_available() {
        return;
    }
    // C-style truncated remainder keeps the dividend's sign: `-17 % 5 == -2`. `0 - [17,…]` builds a
    // runtime negative vector; `0 - q[0]` returns `2`.
    let src = concat!(
        "fn rem4(a: vec4<i32>, b: vec4<i32>) -> vec4<i32> = a % b\n",
        "fn main() -> i32 {\n",
        "  z: vec4<i32> := [0, 0, 0, 0]\n",
        "  n: vec4<i32> := [17, 17, 17, 17]\n",
        "  a := z - n\n",
        "  b: vec4<i32> := [5, 5, 5, 5]\n",
        "  q := rem4(a, b)\n",
        "  return 0 - q[0]\n",
        "}\n",
    );
    let out = build_and_run("vrem-neg", src);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn unsigned_vector_remainder_lane_wise() {
    if !backend_available() {
        return;
    }
    // `[17,20,100,44] % [5,6,7,8]` unsigned; lane 2 = 100 % 7 = 2.
    let src = concat!(
        "fn rem4(a: vec4<u32>, b: vec4<u32>) -> vec4<u32> = a % b\n",
        "fn main() -> i32 {\n",
        "  a: vec4<u32> := [17, 20, 100, 44]\n",
        "  b: vec4<u32> := [5, 6, 7, 8]\n",
        "  q := rem4(a, b)\n",
        "  return q[2] as i32\n",
        "}\n",
    );
    let out = build_and_run("vrem-u32", src);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn float_vector_remainder_is_frem() {
    if !backend_available() {
        return;
    }
    // `7.5 % 2.0 == 1.5` (IEEE frem, no guard); `1.5 as i32 == 1`.
    let src = concat!(
        "fn rem2(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> = a % b\n",
        "fn main() -> i32 {\n",
        "  a: vec2<f32> := [7.5, 10.0]\n",
        "  b: vec2<f32> := [2.0, 3.0]\n",
        "  q := rem2(a, b)\n",
        "  return q[0] as i32\n",
        "}\n",
    );
    let out = build_and_run("vrem-f32", src);
    assert_eq!(out.status.code(), Some(1));
    // The lowering is a vector `frem`, not a masked/guarded path.
    let ir = emit_llvm(src);
    assert!(ir.contains("frem <2 x float>"), "expected a vector frem, got:\n{ir}");
}

#[test]
fn vector_remainder_zero_lane_aborts() {
    if !backend_available() {
        return;
    }
    // A single zero divisor lane must abort the whole operation (never a silent poison lane).
    let src = concat!(
        "fn rem4(a: vec4<i32>, b: vec4<i32>) -> vec4<i32> = a % b\n",
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [10, 20, 30, 40]\n",
        "  b: vec4<i32> := [1, 2, 0, 4]\n",
        "  q := rem4(a, b)\n",
        "  return q[0]\n",
        "}\n",
    );
    let out = build_and_run("vrem-zero", src);
    assert_eq!(out.status.code(), None, "a zero divisor lane must abort, not exit normally");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("division by zero"),
        "expected a division-by-zero message, got: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn vector_division_zero_lane_aborts() {
    if !backend_available() {
        return;
    }
    // The same guard now also covers `/` (previously an unguarded vector `sdiv`).
    let src = concat!(
        "fn div4(a: vec4<i32>, b: vec4<i32>) -> vec4<i32> = a / b\n",
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [10, 20, 30, 40]\n",
        "  b: vec4<i32> := [1, 0, 3, 4]\n",
        "  q := div4(a, b)\n",
        "  return q[0]\n",
        "}\n",
    );
    let out = build_and_run("vdiv-zero", src);
    assert_eq!(out.status.code(), None);
    assert!(String::from_utf8_lossy(&out.stderr).contains("division by zero"));
}

#[test]
fn vector_int_min_div_rem_neg_one_lane_wraps() {
    if !backend_available() {
        return;
    }
    // A signed `INT_MIN / -1` lane wraps (`/ == INT_MIN`, `% == 0`), lane-wise, like the scalar path;
    // a neighboring `100 / -1 == -100` lane is unaffected. Operands go through params → runtime path.
    let src = concat!(
        "fn div4(a: vec4<i32>, b: vec4<i32>) -> vec4<i32> = a / b\n",
        "fn rem4(a: vec4<i32>, b: vec4<i32>) -> vec4<i32> = a % b\n",
        "fn main() -> Result<(), Error> {\n",
        "  a: vec4<i32> := [-2147483648, 100, -2147483648, 7]\n",
        "  m: vec4<i32> := [-1, -1, -1, -1]\n",
        "  d := div4(a, m)\n",
        "  q := rem4(a, m)\n",
        "  print(d[0])\n",
        "  print(q[0])\n",
        "  print(d[1])\n",
        "  return Ok(())\n",
        "}\n",
    );
    let out = build_and_run("vdiv-imin", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "-2147483648\n0\n-100\n");
}

#[test]
fn vector_remainder_broadcast_scalar_divisor() {
    if !backend_available() {
        return;
    }
    // A broadcast scalar divisor (`v % k`) is splatted before the guard; `[17,20,33,44] % 5` lane 2
    // = 33 % 5 = 3.
    let src = concat!(
        "fn rem_k(a: vec4<i32>, k: i32) -> vec4<i32> = a % k\n",
        "fn main() -> i32 {\n",
        "  a: vec4<i32> := [17, 20, 33, 44]\n",
        "  q := rem_k(a, 5)\n",
        "  return q[2]\n",
        "}\n",
    );
    let out = build_and_run("vrem-broadcast", src);
    assert_eq!(out.status.code(), Some(3));
}

// ---------------------------------------------------------------------------------------------
// Structural masks (#1083). A `maskN<T>` is `<N x i1>` at the machine level, so blend legality is
// lane count + lane bit width, never the element type the producing comparison happened to have.
// `align_sema::mask_gates_vector` is that one rule, shared by sema, checked HIR and the MIR
// producer validator. These owners pin the widened admissions, the unchanged rejections, and that
// the widened blend is still a plain `select` with no conversion instruction introduced.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_float_mask_blends_integer_vectors_of_the_same_lane_width() {
    if !backend_available() {
        return;
    }
    // The masked-index idiom: compare floats, keep the *indices* of the winners.
    // m = a > b = [F, T, F, T]; select(m, x, y) = [1, 20, 3, 40]; sum = 64.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<f32> := [1.0, 5.0, 3.0, 8.0]\n",
        "  b: vec4<f32> := [4.0, 2.0, 6.0, 7.0]\n",
        "  x: vec4<i32> := [10, 20, 30, 40]\n",
        "  y: vec4<i32> := [1, 2, 3, 4]\n",
        "  m := a > b\n",
        "  c := select(m, x, y)\n",
        "  return c[0] + c[1] + c[2] + c[3]\n",
        "}\n",
    );
    let out = build_and_run("vec-mask-f32-gates-i32", src);
    assert_eq!(out.status.code(), Some(64));
}

#[test]
fn a_float_mask_blends_unsigned_vectors_and_an_integer_mask_blends_floats() {
    if !backend_available() {
        return;
    }
    // Both directions of the same rule at 32-bit lanes: `mask4<f32>` gating `vec4<u32>`, and
    // `mask4<i32>` gating `vec4<f32>`. u = [1, 20, 3, 40] → lane 1 = 20; f picks 9.0 at lane 0.
    let src = concat!(
        "fn main() -> Result<(), Error> {\n",
        "  a: vec4<f32> := [1.0, 5.0, 3.0, 8.0]\n",
        "  b: vec4<f32> := [4.0, 2.0, 6.0, 7.0]\n",
        "  x: vec4<u32> := [10, 20, 30, 40]\n",
        "  y: vec4<u32> := [1, 2, 3, 4]\n",
        "  u := select(a > b, x, y)\n",
        "  print(u[1] as i64)\n",
        "  p: vec4<i32> := [9, 1, 1, 1]\n",
        "  q: vec4<i32> := [0, 2, 2, 2]\n",
        "  fa: vec4<f32> := [9.0, 1.0, 1.0, 1.0]\n",
        "  fb: vec4<f32> := [0.0, 2.0, 2.0, 2.0]\n",
        "  f := select(p > q, fa, fb)\n",
        "  print(f[0] as f64)\n",
        "  return Ok(())\n",
        "}\n",
    );
    let out = build_and_run("vec-mask-crosstype", src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "20\n9.0\n");
}

#[test]
fn a_sixty_four_bit_float_mask_blends_sixty_four_bit_integer_vectors() {
    if !backend_available() {
        return;
    }
    // The 64-bit lane family: `mask2<f64>` gating `vec2<i64>`. m = [T, F] → [100, 4]; sum = 104.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec2<f64> := [5.0, 1.0]\n",
        "  b: vec2<f64> := [2.0, 9.0]\n",
        "  x: vec2<i64> := [100, 200]\n",
        "  y: vec2<i64> := [3, 4]\n",
        "  c := select(a > b, x, y)\n",
        "  return (c[0] + c[1]) as i32\n",
        "}\n",
    );
    let out = build_and_run("vec-mask-f64-gates-i64", src);
    assert_eq!(out.status.code(), Some(104));
}

#[test]
fn a_mask_of_a_different_lane_width_or_lane_count_is_still_rejected() {
    // Lane WIDTH mismatch: a 4×32 mask cannot gate 2×64 vectors …
    let width = concat!(
        "fn blend(m: mask4<f32>, a: vec2<f64>, b: vec2<f64>) -> vec2<f64> = select(m, a, b)\n",
        "fn main() -> i32 { return 0 }\n",
    );
    assert!(check_errs("vec-mask-width-mismatch", width));
    // … and a 4-lane mask cannot gate 8-lane vectors of the same lane width.
    let count = concat!(
        "fn blend(m: mask4<f32>, a: vec8<i32>, b: vec8<i32>) -> vec8<i32> = select(m, a, b)\n",
        "fn main() -> i32 { return 0 }\n",
    );
    assert!(check_errs("vec-mask-count-mismatch", count));
    // The diagnostic names the structural rule rather than the element type.
    let rendered = check_diagnostics("vec-mask-width-mismatch-text", width);
    assert!(
        rendered.contains("same lane count and lane width"),
        "want the structural mask rule in the diagnostic:\n{rendered}"
    );
}

#[test]
fn a_cross_typed_mask_also_gates_a_masked_horizontal_sum() {
    if !backend_available() {
        return;
    }
    // One rule, every masked operation: the same relaxation applies to `sum_where`.
    // a > b = [F, T, F, T] → 20 + 40 = 60.
    let src = concat!(
        "fn main() -> i32 {\n",
        "  a: vec4<f32> := [1.0, 5.0, 3.0, 8.0]\n",
        "  b: vec4<f32> := [4.0, 2.0, 6.0, 7.0]\n",
        "  x: vec4<i32> := [10, 20, 30, 40]\n",
        "  return x.sum_where(a > b)\n",
        "}\n",
    );
    let out = build_and_run("vec-sumwhere-crosstype", src);
    assert_eq!(out.status.code(), Some(60));
}

#[test]
fn a_widened_blend_emits_a_plain_select_with_no_conversion() {
    if !backend_available() {
        return;
    }
    // Acceptance: the relaxed case is a plain `select <N x i1>` — no lane conversion is introduced
    // to make the mask "match" the blended element type.
    let src = concat!(
        "pub fn m(a: vec4<f32>, b: vec4<f32>, x: vec4<i32>, y: vec4<i32>) -> vec4<i32> {\n",
        "  mm := a > b\n",
        "  return select(mm, x, y)\n",
        "}\n",
        "fn main() -> i32 { return 0 }\n",
    );
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "vec-mask-ir", src);
    assert!(
        !checked.diags.has_errors(),
        "{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let mir = lower_to_mir(&checked.hir);
    let ir = emit_llvm_ir(&mir, BuildTarget::Baseline, Profile::Release, false, &[], false)
        .expect("emit llvm ir");
    assert!(
        ir.contains("select <4 x i1>"),
        "want a plain lane-wise select:\n{ir}"
    );
    for conversion in ["sitofp", "uitofp", "fptosi", "fptoui"] {
        assert!(
            !ir.contains(conversion),
            "a widened blend must introduce no `{conversion}` conversion:\n{ir}"
        );
    }
}

#[test]
#[cfg(unix)]
fn integer_vector_ir_masks_shift_counts() {
    owned_fixture::run("integer_vector_ir_masks_shift_counts", |_| {
        if !backend_available() {
            return;
        }
        let mut source = String::new();
        for scalar in ["i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64"] {
            for lanes in [2, 4, 8, 16] {
                let vector = format!("vec{lanes}<{scalar}>");
                for (op_id, op) in ["&", "|", "^", "<<", ">>"].iter().enumerate() {
                    for (order, lhs, rhs) in [("vv", "a", "b"), ("vs", "a", "k"), ("sv", "k", "b")]
                    {
                        source.push_str(&format!("pub fn op_{scalar}_{lanes}_{op_id}_{order}(a:{vector},b:{vector},k:{scalar}) -> {vector} = {lhs} {op} {rhs}\n"));
                    }
                }
            }
        }
        source.push_str("fn main() {}\n");
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, "integer-vector-mask-ir", &source);
        assert!(
            !checked.diags.has_errors(),
            "{}",
            align_driver::format_diagnostics(&sm, &checked.diags)
        );
        let mir = lower_to_mir(&checked.hir);
        let ir = emit_llvm_ir(
            &mir,
            BuildTarget::Baseline,
            Profile::Release,
            false,
            &[],
            false,
        )
        .expect("emit integer vector IR");
        let mut shifts = 0;
        for function in ir.split("define ").skip(1) {
            let mut definitions = std::collections::HashMap::new();
            for line in function.lines() {
                if line.trim() == "}" {
                    break;
                }
                let Some((name, instruction)) = line.trim().split_once(" = ") else {
                    continue;
                };
                definitions.insert(name, instruction);
                if !["shl <", "ashr <", "lshr <"]
                    .iter()
                    .any(|prefix| instruction.starts_with(prefix))
                {
                    continue;
                }
                shifts += 1;
                let (_, shape) = instruction.split_once('<').expect("vector shift type");
                let (lanes, rest) = shape.split_once(" x i").expect("integer vector shift type");
                let bits: u32 = rest
                    .split('>')
                    .next()
                    .expect("vector type end")
                    .parse()
                    .expect("integer bits");
                let lanes: usize = lanes.parse().expect("vector lanes");
                let count = instruction.rsplit(", ").next().expect("shift count");
                let mask = definitions
                    .get(count)
                    .expect("shift must consume its width-mask result");
                assert!(
                    mask.starts_with(&format!("and <{lanes} x i{bits}>"))
                        && mask.ends_with(&format!("splat (i{bits} {})", bits - 1)),
                    "{instruction}\n{mask}"
                );
            }
        }
        assert_eq!(shifts, 8 * 4 * 2 * 3);
        for op in ["and", "or", "xor", "shl", "ashr", "lshr"] {
            assert!(ir.contains(&format!(" = {op} <")), "missing vector {op}");
        }
    });
}

#[test]
#[cfg(unix)]
fn scalar_left_vector_division_preserves_lane_guards() {
    owned_fixture::run("scalar_left_vector_division_preserves_lane_guards", |_| {
        if !backend_available() {
            return;
        }
        let mut source = String::new();
        let mut calls = String::from("fn main()->i32 {\n");
        for signed in [false, true] {
            for bits in [8, 16, 32, 64] {
                let ty = format!("{}{bits}", if signed { "i" } else { "u" });
                let minimum = if signed { -(1i128 << (bits - 1)) } else { 0 };
                let maximum = (1i128 << (bits - if signed { 1 } else { 0 })) - 1;
                for lanes in [2, 4, 8, 16] {
                    for (case, numerator) in [minimum, maximum].into_iter().enumerate() {
                        let name = format!("check_{ty}_{lanes}_{case}");
                        source.push_str(&format!("fn {name}(x:{ty},v:vec{lanes}<{ty}>)->bool {{\n q:vec{lanes}<{ty}>:=x/v\n r:vec{lanes}<{ty}>:=x%v\n"));
                        let mut divisors = Vec::new();
                        for lane in 0..lanes {
                            let divisor = if signed && lane % 2 == 0 {
                                -1
                            } else {
                                1 + lane % 3
                            };
                            divisors.push(divisor.to_string());
                            let quotient = numerator / i128::from(divisor);
                            let quotient = if quotient > maximum {
                                minimum
                            } else {
                                quotient
                            };
                            let remainder = numerator % i128::from(divisor);
                            source.push_str(&format!(" if q[{lane}]!={quotient} || r[{lane}]!={remainder} {{ return false }}\n"));
                        }
                        source.push_str(" return true\n}\n");
                        calls.push_str(&format!(
                            " if !{name}({numerator},[{}]) {{ return 1 }}\n",
                            divisors.join(",")
                        ));
                    }
                }
            }
        }
        calls.push_str(" return 0\n}\n");
        source.push_str(&calls);
        for output in [
            build_and_run("scalar-left-vector-div", &source),
            build_per_unit_multi(
                "scalar-left-vector-div-units",
                &[("main.align", &source)],
                "main.align",
            )
            .link_and_run(),
        ] {
            assert!(output.status.success(), "{output:?}");
        }
        for operator in ["/", "%"] {
            let source = format!(
                "fn divide(x:i32,v:vec2<i32>)->vec2<i32> = x{operator}v\nfn main()->i32 {{\n v:vec2<i32>:=[1,0]\n result:=divide(7,v)\n return result[0]\n}}\n"
            );
            for output in [
                build_and_run("scalar-left-vector-zero", &source),
                build_per_unit_multi(
                    "scalar-left-vector-zero-units",
                    &[("main.align", &source)],
                    "main.align",
                )
                .link_and_run(),
            ] {
                use std::os::unix::process::ExitStatusExt;
                assert_eq!(output.status.signal(), Some(libc::SIGABRT), "{output:?}");
                assert!(
                    String::from_utf8_lossy(&output.stderr).contains("division by zero"),
                    "{output:?}"
                );
            }
        }
    });
}
