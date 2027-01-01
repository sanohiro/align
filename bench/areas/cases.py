"""The cases of run.py: one function in Align, and the same work in C (`clang -O2`) or Rust (`rustc -O`).

A control is what somebody would write there without a thought about vectors. `$T` stands for each
type of `types`, `$W` for the 64-bit type of its kind, `$D` for the point of its literals. `n` is the length of the first input.
"""
import string

CASES = []


class Case:
    def __init__(self, **values):
        self.__dict__.update(values)


def case(area, name, args, align, c=None, rust=None, ret='i64', sizes=(16, 4000), per=1, types=None, view='slice', counts=None):
    for t in types.split() if types else ['']:
        def put(text):
            wide = 'f64' if t[:1] == 'f' else 'u64' if t[:1] == 'u' else 'i64'
            ctype = {'f32': 'float', 'f64': 'double'}.get(t, f'{"u" if t[:1] == "u" else ""}int{t[1:]}_t')
            cwide = {'f64': 'double', 'u64': 'uint64_t', 'i64': 'int64_t'}[wide]
            return text and string.Template(text).substitute(T=t, W=wide, CT=ctype, CW=cwide, D='.0' if t[:1] == 'f' else '')
        CASES.append(Case(area=area, name=f'{area}_{name}' + (f'_{t}' if t else ''), args=put(args), align=put(align), c=put(c), rust=put(rust),
                          ret=put(ret), sizes=sizes, per=per, view=view, counts=counts or {}))


INTS = 'i8 i16 i32 i64 u8 u16 u32 u64'
ALL = INTS + ' f32 f64'
SOME = 'u8 i32 i64 f32 f64'
LOOP = 'for (int64_t i = 0; i < xs_n; i++)'

ALIGN_HEAD = '''
pub P { active: bool, id: i32, x: f64, y: f64 }
pub W { a: i64, b: i64, c: i32, d: i32, e: i32, f: i16, g: i16, h: u8, i: u8, on: bool, off: bool }
fn in_word(c: u8) -> bool = (c >= 97 as u8 && c <= 122 as u8) || (c >= 65 as u8 && c <= 90 as u8) || c == 95 as u8
fn is_json(c: u8) -> bool = c == 123 as u8 || c == 125 as u8 || c == 91 as u8 || c == 93 as u8 || c == 44 as u8 || c == 58 as u8 || c == 34 as u8
Pair { a: i64, b: i64 }
Named { name: str, value: i64 }
fn positive(x: i64) -> bool = x > 0
fn square(x: i64) -> i64 = x * x
fn vec_scale(v: vec4<f32>, k: f32) -> vec4<f32> = v * k
fn vec_clamp(v: vec4<f32>, k: f32) -> vec4<f32> {
  most: vec4<f32> := [k, k, k, k]
  return v.min(most)
}
fn mix(x: i64) -> i64 = ((x ^ (x >> 17)) * 6364136223846793005) + 1442695040888963407
fn rounds(x: i64) -> i64 {
  mut h := x
  mut i := 0
  loop {
    if i >= 64 { break }
    h = mix(h)
    i = i + 1
  }
  return h
}
fn apply(xs: slice<i64>, f: fn(i64) -> i64) -> i64 {
  mut s := 0
  mut i := 0
  loop {
    if i >= xs.len() { break }
    s = s + f(xs[i])
    i = i + 1
  }
  return s
}
'''
C_HEAD = r'''
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef struct { const char *data; int64_t len; } str;
struct view { void *data; int64_t len; };
typedef struct { double x, y; int32_t id; bool active; } P; // Align puts the widest field first
typedef struct { int64_t a, b; int32_t c, d, e; int16_t f, g; uint8_t h, i; bool on, off; } W;
static inline int64_t mix(int64_t x) { return (int64_t)((uint64_t)(x ^ (x >> 17)) * 6364136223846793005u + 1442695040888963407u); }
'''
RUST_HEAD = '''
use std::collections::HashMap;
#[repr(C)] #[derive(Clone, Copy)] pub struct P { pub x: f64, pub y: f64, pub id: i32, pub active: bool }
#[repr(C)] #[derive(Clone, Copy)] pub struct W { pub a: i64, pub b: i64, pub c: i32, pub d: i32, pub e: i32, pub f: i16, pub g: i16, pub h: u8, pub i: u8, pub on: bool, pub off: bool }
fn mix(x: i64) -> i64 { (x ^ (x >> 17)).wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) }
'''
INPUTS = r'''
enum { AREA = 1 << 20 };
#define EACH(X) X(i8, int8_t) X(i16, int16_t) X(i32, int32_t) X(i64, int64_t) X(u8, uint8_t) X(u16, uint16_t) X(u32, uint32_t) X(u64, uint64_t) X(f32, float) X(f64, double)
#define INPUT(T, C) \
  static C xs_##T[AREA], ys_##T[AREA], zs_##T[AREA]; \
  static const C *in_xs_##T(int64_t n) { return xs_##T; } \
  static const C *in_ys_##T(int64_t n) { return ys_##T; } \
  static const C *in_zs_##T(int64_t n) { return zs_##T; }
EACH(INPUT)
static int64_t idx[AREA];
static const int64_t *in_idx_i64(int64_t n) { return idx; }
static P rows[AREA];
static const P *in_rows_P(int64_t n) { return rows; }
static W wide[AREA];
static const W *in_wide_W(int64_t n) { return wide; }
static str words[AREA];
static const str *in_ws_str(int64_t n) { return words; }
static char texts_s[AREA + 64], texts_u[AREA + 64], texts_d[AREA + 64];

// An array of n records in columns.
static const P *in_cols_P(int64_t n) {
  static char *area;
  static int64_t made;
  if (made != n) {
    free(area);
    area = aligned_alloc(64, (n * 21 + 256) / 64 * 64);
    char *id = area + (n + 3) / 4 * 4, *x = area + (id + 4 * n - area + 7) / 8 * 8, *y = x + 8 * n;
    for (int64_t i = 0; i < n; i++) {
      area[i] = rows[i].active;
      memcpy(id + 4 * i, &rows[i].id, 4), memcpy(x + 8 * i, &rows[i].x, 8), memcpy(y + 8 * i, &rows[i].y, 8);
    }
    made = n;
  }
  return (const P *)area;
}

static void fill(void) {
#define FILL(T, C) for (int64_t i = 0; i < AREA; i++) { \
    double a = (int)(next() % 201) - 100, b = (int)(next() % 201) - 100; \
    if ((C)0.5 != 0) a += next() % 64 / 64.0, b += next() % 64 / 64.0; \
    if ((C)-1 > 0) a += 100, b += 100; \
    xs_##T[i] = (C)a, ys_##T[i] = (C)b, zs_##T[i] = (C)(1 + next() % 100); }
  EACH(FILL)
  for (int64_t i = 0; i < AREA; i++) {
    idx[i] = next() % 256;
    rows[i] = (P){next() % 1000 / 8.0, next() % 1000 / 8.0, next() % 1000, next() % 2};
    wide[i] = (W){i, rows[i].id, i, i, i, i, i, i, i, rows[i].active, !rows[i].active};
  }
  // Text: words of 1 to 12 letters, a line of 4 to 11 words; the same with letters of two and three bytes; numbers.
  int64_t at = 0, left = 6;
  while (at < AREA) {
    int length = 1 + next() % 12;
    while (length--) texts_s[at++] = 'a' + next() % 26;
    texts_s[at++] = --left ? ' ' : (left = 4 + next() % 8, '\n');
  }
  for (at = 0; at < AREA;) {
    int kind = next() % 8;
    const char *letter = kind < 5 ? (char[]){'a' + next() % 26, 0} : kind < 6 ? "\u00e9" : kind < 7 ? "\u3042" : " ";
    memcpy(texts_u + at, letter, strlen(letter)), at += strlen(letter);
  }
  for (at = 0; at < AREA;) at += sprintf(texts_d + at, "%d,", (int)(next() % 1000000) - 300000);
  at = 0;
  for (int64_t i = 0; i < AREA; i++) {
    int64_t end = at;
    while (texts_s[end] != ' ' && texts_s[end] != '\n') end++;
    words[i] = (str){texts_s + at, end - at};
    at = end + 1 < AREA - 64 ? end + 1 : 0;
  }
}
'''

# ---- Pipelines over numbers -------------------------------------------------------------------

PIPE = 'pipeline'
case(PIPE, 'sum', 'xs:$T', '= xs.sum()', f'$CT s = 0; {LOOP} s += xs[i]; return s;', 'xs.iter().fold(0 as $T, |a, x| a.wrapping_add(*x))', '$T', types=INTS)
case(PIPE, 'sum', 'xs:$T', '= xs.sum()', f'$CT s = 0; {LOOP} s += xs[i]; return s;', ret='$T', types='f32 f64')
case(PIPE, 'sum_relaxed', 'xs:$T', '= float(reassoc) { xs.sum() }', f'_Pragma("clang fp reassociate(on)") $CT s = 0; {LOOP} s += xs[i]; return s;', ret='$T', types='f32 f64')
case(PIPE, 'sum_wide', 'xs:$T', '= xs.map(fn x { x as $W }).sum()', f'$CW s = 0; {LOOP} s += xs[i]; return s;', ret='$W', types='i8 i16 i32 u8 u16 u32')
case(PIPE, 'sum_scaled', 'xs:$T', '= xs.map(fn x { (x as i64) * 3 - 7 }).sum()', f'int64_t s = 0; {LOOP} s += (int64_t)xs[i] * 3 - 7; return s;', types='i8 i16 i32 u8')
case(PIPE, 'where_reduce', 'xs:$T', '= xs.where(fn x { x > 5 }).reduce(0, fn a, x { a + x as i64 })', f'int64_t s = 0; {LOOP} if (xs[i] > 5) s += xs[i]; return s;', types='i16 i32 u8')
case(PIPE, 'min', 'xs:$T', '= xs.min()', f'$CT m = xs[0]; {LOOP} m = xs[i] < m ? xs[i] : m; return m;', '*xs.iter().min().unwrap()', '$T', types=INTS)
case(PIPE, 'max', 'xs:$T', '= xs.max()', f'$CT m = xs[0]; {LOOP} m = xs[i] > m ? xs[i] : m; return m;', ret='$T', types='f32 f64')
case(PIPE, 'map_sum', 'xs:$T k=3:$T', '= xs.map(fn x { x * k + 1$D }).sum()', f'$CT s = 0; {LOOP} s += ($CT)(xs[i] * k + 1); return s;', ret='$T', types=ALL)
case(PIPE, 'where_sum', 'xs:$T k=7:$T', '= xs.where(fn x { x > k }).sum()', f'$CT s = 0; {LOOP} if (xs[i] > k) s += xs[i]; return s;', ret='$T', types=ALL)
case(PIPE, 'where_count', 'xs:$T k=7:$T', '= xs.where(fn x { x > k }).count()', f'int64_t c = 0; {LOOP} if (xs[i] > k) c++; return c;', 'xs.iter().filter(|x| **x > k).count() as i64', types=ALL)
case(PIPE, 'where_max', 'xs:$T k=50:$T', '= xs.where(fn x { x < k }).max()', f'$CT m = -100; {LOOP} if (xs[i] < k && xs[i] > m) m = xs[i]; return m;', 'xs.iter().filter(|x| **x < k).fold(-100 as $T, |a, x| a.max(*x))', '$T', types='i32 i64 f32 f64')
case(PIPE, 'where_map_max', 'xs:$T k=50:$T', '= xs.where(fn x { x < k }).map(fn x { x * 3$D }).max()', f'$CT m = -1000; {LOOP} if (xs[i] < k) {{ $CT x = xs[i] * 3; m = x > m ? x : m; }} return m;', 'xs.iter().filter(|x| **x < k).map(|x| *x * (3 as $T)).fold(-1000 as $T, |a, x| a.max(x))', '$T', types='i32 i64 f32 f64')
case(PIPE, 'any_none', 'xs:$T k=126:$T', '{ return if xs.any(fn x { x == k }) { 1 } else { 0 } }', f'{LOOP} if (xs[i] == k) return 1; return 0;', 'xs.iter().any(|x| *x == k) as i64', types='i8 u16 i32 i64 f32 f64')
case(PIPE, 'any_early', 'xs:$T k=5:$T', '{ return if xs.any(fn x { x > k }) { 1 } else { 0 } }', f'{LOOP} if (xs[i] > k) return 1; return 0;', 'xs.iter().any(|x| *x > k) as i64', types='u8 i64')
case(PIPE, 'any_long', 'xs:u8', '= xs.any(fn x { (x > 201 as u8 && x < 210 as u8) || (x > 211 as u8 && x < 220 as u8) || (x > 221 as u8 && x < 230 as u8) || x == 240 as u8 || x == 250 as u8 })', None, 'xs.iter().any(|&x| (x > 201 && x < 210) || (x > 211 && x < 220) || (x > 221 && x < 230) || x == 240 || x == 250)', ret='bool', sizes=(16, 36, 4000))
case(PIPE, 'any_product', 'xs:i64', '= xs.any(fn x { x*x*x*5 + x*x*7 + x*x*x*x*3 + x*11 - x*x*13 == 78 })', f'{LOOP} {{ int64_t x = xs[i]; if (x*x*x*5 + x*x*7 + x*x*x*x*3 + x*11 - x*x*13 == 78) return 1; }} return 0;', ret='bool', sizes=(17, 100, 4000))
case(PIPE, 'where_product_rare', 'xs:i64', '= xs.where(fn x { x > 1000 && x*x*x*5 + x*x*7 != 78 && x*x*x*11 + x*x*3 != 99 }).count()', f'int64_t c = 0; {LOOP} {{ int64_t x = xs[i]; c += x > 1000 && x*x*x*5 + x*x*7 != 78 && x*x*x*11 + x*x*3 != 99; }} return c;')
case(PIPE, 'any_text', 'ws:str', '{ return if ws.any(fn w { w == "cat!" }) { 1 } else { 0 } }', None, 'ws.iter().any(|w| *w == "cat!") as i64')
case(PIPE, 'any_text_early', 'ws:str', '{ return if ws.any(fn w { w < "m" }) { 1 } else { 0 } }', None, 'ws.iter().any(|w| *w < "m") as i64')
case(PIPE, 'any_record', 'rows:P', '{ return if rows.any(fn p { p.id < 0 }) { 1 } else { 0 } }', 'for (int64_t i = 0; i < rows_n; i++) if (rows[i].id < 0) return 1; return 0;', 'rows.iter().any(|p| p.id < 0) as i64')
case(PIPE, 'any_where', 'xs:i64', '{ return if xs.where(fn x { x > 0 }).any(fn x { x % 500 == 499 }) { 1 } else { 0 } }', f'{LOOP} if (xs[i] > 0 && xs[i] % 500 == 499) return 1; return 0;')
case(PIPE, 'all_true', 'xs:$T k=126:$T', '{ return if xs.all(fn x { x != k }) { 1 } else { 0 } }', f'{LOOP} if (xs[i] == k) return 0; return 1;', 'xs.iter().all(|x| *x != k) as i64', types='u16 i64')
case(PIPE, 'reduce_xor', 'xs:$T', '= xs.reduce(0, fn a, x { a ^ x })', f'$CT s = 0; {LOOP} s ^= xs[i]; return s;', ret='$T', types='u8 i32 i64')
case(PIPE, 'reduce_hash', 'xs:i64', '= xs.reduce(7, fn a, x { a * 31 + x })', f'int64_t s = 7; {LOOP} s = s * 31 + xs[i]; return s;')
case(PIPE, 'reduce_largest', 'xs:$T', '= xs.reduce(0$D, fn a, x { if x > a { x } else { a } })', f'$CT s = 0; {LOOP} s = xs[i] > s ? xs[i] : s; return s;', ret='$T', types='i32 i64 f64')
case(PIPE, 'dot', 'xs:$T ys:$T', '= zip(xs, ys).map(fn v { v.0 * v.1 }).sum()', f'$CT s = 0; {LOOP} s += ($CT)(xs[i] * ys[i]); return s;', ret='$T', types='i16 i32 i64 f32 f64')
case(PIPE, 'dot_wide', 'xs:$T ys:$T', '= zip(xs, ys).map(fn v { (v.0 as i64) * (v.1 as i64) }).sum()', f'int64_t s = 0; {LOOP} s += (int64_t)xs[i] * ys[i]; return s;', types='i8 i16 i32 u8')
case(PIPE, 'three_maps', 'xs:i64 k=3:i64', '= xs.map(fn x { x + k }).map(fn x { x * x }).map(fn x { x ^ k }).sum()', f'int64_t s = 0; {LOOP} {{ int64_t x = xs[i] + k; x *= x; s += x ^ k; }} return s;')
case(PIPE, 'where_map_where', 'xs:i64 k=3:i64', '= xs.where(fn x { x > k }).map(fn x { x * x }).where(fn x { x % 3 == 0 }).sum()', f'int64_t s = 0; {LOOP} if (xs[i] > k) {{ int64_t x = xs[i] * xs[i]; if (x % 3 == 0) s += x; }} return s;')
case(PIPE, 'named_stages', 'xs:i64', '= xs.where(positive).map(square).sum()', f'int64_t s = 0; {LOOP} if (xs[i] > 0) s += xs[i] * xs[i]; return s;')
case(PIPE, 'table_lookup', 'idx:i64 ys:i64', '= idx.map(fn i { ys[i] }).sum()', 'int64_t s = 0; for (int64_t i = 0; i < idx_n; i++) s += ys[idx[i]]; return s;', 'idx.iter().map(|i| ys[*i as usize]).sum()', counts={'ys': 256})

case(PIPE, 'chunk_sums', 'xs:i64', '= xs.chunks(8).map(fn c { c.sum() }).max()', None, 'xs.chunks(8).map(|c| c.iter().sum::<i64>()).max().unwrap_or(i64::MIN)')
case(PIPE, 'nested', 'idx:i64 ys:i64', '= idx.map(fn i { ys.map(fn y { y ^ i }).sum() }).sum()', 'int64_t s = 0; for (int64_t i = 0; i < idx_n; i++) for (int64_t j = 0; j < ys_n; j++) s += ys[j] ^ idx[i]; return s;', counts={'ys': 64}, sizes=(1000,), per=64)
case(PIPE, 'function_value', 'xs:i64 k=3:i64', '{ f := fn x: i64 { x * k + 1 }\n  return apply(xs, f) }', 'int64_t s = 0; for (int64_t i = 0; i < xs_n; i++) s += xs[i] * k + 1; return s;')
case(PIPE, 'float_choose', 'xs:f32', '= xs.map(fn x { if x < 0.0 { 0.0 } else { x * 2.0 } }).max()', None, 'xs.iter().map(|x| if *x < 0.0 { 0.0 } else { x * 2.0 }).fold(f32::NEG_INFINITY, f32::max)', ret='f32')

INTO = 'map_into'
case(INTO, 'scale', 'xs:$T k=3:$T out:$T', '{ xs.map(fn x { x * k }).map_into(out)\n  return 0 }', f'{LOOP} out[i] = xs[i] * k; return 0;', types=ALL)
case(INTO, 'zip_add', 'xs:$T ys:$T out:$T', '{ zip(xs, ys).map(fn v { v.0 + v.1 }).map_into(out)\n  return 0 }', f'{LOOP} out[i] = xs[i] + ys[i]; return 0;', types='u8 i32 f32 f64')
case(INTO, 'clamp', 'xs:$T out:$T', '{ xs.map(fn x { x.max(10$D).min(50$D) }).map_into(out)\n  return 0 }', f'{LOOP} {{ $CT x = xs[i] < 10 ? 10 : xs[i]; out[i] = x > 50 ? 50 : x; }} return 0;', types='u8 i32 i64 f32 f64')
case(INTO, 'choose', 'xs:$T out:$T', '{ xs.map(fn x { if x > 10$D { x - 10$D } else { 0$D } }).map_into(out)\n  return 0 }', f'{LOOP} out[i] = xs[i] > 10 ? xs[i] - 10 : 0; return 0;', types='u8 i32 i64 f32 f64')
case(INTO, 'to_f32', 'xs:$T out:f32', '{ xs.map(fn x { x as f32 * 0.5 }).map_into(out)\n  return 0 }', f'{LOOP} out[i] = (float)xs[i] * 0.5f; return 0;', types='u8 i16 i32 i64')
case(INTO, 'from_f32', 'xs:f32 out:$T', '{ xs.map(fn x { x as $T }).map_into(out)\n  return 0 }', rust='for i in 0..xs.len() { out[i] = xs[i] as $T } 0', types='u8 i16 i32 i64')
case(INTO, 'from_f64', 'xs:f64 out:$T', '{ xs.map(fn x { x as $T }).map_into(out)\n  return 0 }', rust='for i in 0..xs.len() { out[i] = xs[i] as $T } 0', types='u8 i16 i32 i64 f32')
case(INTO, 'narrow', 'xs:$T out:u8', '{ xs.map(fn x { x as u8 }).map_into(out)\n  return 0 }', f'{LOOP} out[i] = (uint8_t)xs[i]; return 0;', types='i32 i64')
case(INTO, 'sqrt', 'zs:$T out:$T', '{ zs.map(fn x { x.sqrt() }).map_into(out)\n  return 0 }', 'for (int64_t i = 0; i < zs_n; i++) out[i] = sqrt(zs[i]); return 0;', types='f32 f64')
case(INTO, 'divide', 'xs:$T zs:$T out:$T', '{ zip(xs, zs).map(fn v { v.0 / v.1 }).map_into(out)\n  return 0 }', f'{LOOP} out[i] = xs[i] / zs[i]; return 0;', 'for i in 0..xs.len().min(zs.len()).min(out.len()) { out[i] = xs[i] / zs[i] } 0', types='i32 i64 f64')
case(INTO, 'divide_by_7', 'xs:$T out:$T', '{ xs.map(fn x { x / 7 }).map_into(out)\n  return 0 }', f'{LOOP} out[i] = xs[i] / 7; return 0;', types='u8 i32 i64')
case(INTO, 'exp', 'zs:$T out:$T', '{ zs.map(fn x { (x * 0.01).exp() }).map_into(out)\n  return 0 }', 'for (int64_t i = 0; i < zs_n; i++) out[i] = exp(zs[i] * ($CT)0.01); return 0;'.replace('exp(zs', '($CT)exp(zs'), types='f64')

TO = 'to_array'
END = 'int64_t r = a[xs_n - 1]; free(a); return r;'
case(TO, 'map', 'xs:$T k=3:$T', '{ a := xs.map(fn x { x * k + 1$D }).to_array()\n  return a[a.len() - 1] as i64 }', f'$CT *a = malloc(xs_n * sizeof *a); {LOOP} a[i] = xs[i] * k + 1; {END}', types='u8 i32 i64 f64')
case(TO, 'where', 'xs:$T k=7:$T', '{ a := xs.where(fn x { x > k }).to_array()\n  return a.len() + (a[a.len() - 1] as i64) }', f'$CT *a = malloc(xs_n * sizeof *a); int64_t c = 0; {LOOP} if (xs[i] > k) a[c++] = xs[i]; int64_t r = c + (int64_t)a[c - 1]; free(a); return r;', 'let a: Vec<$T> = xs.iter().copied().filter(|x| *x > k).collect(); a.len() as i64 + a[a.len() - 1] as i64', types='u8 i32 i64 f64')
case(TO, 'where_map', 'xs:i64 k=7:i64', '{ a := xs.where(fn x { x > k }).map(fn x { x * 2 }).to_array()\n  return a.len() + a[a.len() - 1] }', f'int64_t *a = malloc(xs_n * 8), c = 0; {LOOP} if (xs[i] > k) a[c++] = xs[i] * 2; int64_t r = c + a[c - 1]; free(a); return r;')
for name, test, c_test, rust_test in (
        ('bytes_where', 'c >= 97 as u8', 'c >= 97', 'c >= 97'),
        ('bytes_where_map', 'c != 32 as u8', 'c != 32', 'c != 32'),
        ('bytes_where_one_of', 'c == 32 as u8 || c == 9 as u8 || c == 44 as u8 || c == 58 as u8 || c == 34 as u8', 'c == 32 || c == 9 || c == 44 || c == 58 || c == 34', 'matches!(c, 32 | 9 | 44 | 58 | 34)')):
    mapped = name.endswith('map')
    case(TO, name, 's:text', '{ a := s.bytes().where(fn c { ' + test + ' })' + ('.map(fn c { c ^ 32 as u8 })' if mapped else '') + '.to_array()\n  return a.len() }',
         'uint8_t *a = malloc(s_n); int64_t n = 0; for (int64_t i = 0; i < s_n; i++) { uint8_t c = s[i]; a[n] = c' + (' ^ 32' if mapped else '') + '; n += (' + c_test + '); } __asm__ volatile("" :: "r"(a) : "memory"); free(a); return n;',
         'let a: Vec<u8> = s.bytes().filter(|&c| ' + rust_test + ')' + ('.map(|c| c ^ 32)' if mapped else '') + '.collect(); a.len() as i64')
# Every call sees other numbers, since a processor learns the way through a few thousand branches.
case(TO, 'fresh_where', 'xs:$T k=fresh:i64', '{ a := xs.where(fn x { (mix((x as i64) ^ k) & 1023) < 512 }).to_array()\n  return a.len() }', f'$CT *a = malloc(xs_n * sizeof *a); int64_t c = 0; {LOOP} if ((mix((int64_t)xs[i] ^ k) & 1023) < 512) a[c++] = xs[i]; __asm__ volatile("" :: "r"(a) : "memory"); free(a); return c;', 'let a: Vec<$T> = xs.iter().copied().filter(|x| mix(*x as i64 ^ k) & 1023 < 512).collect(); a.len() as i64', types='i32 i64')
case(TO, 'fresh_where_few', 'xs:i64 k=fresh:i64', '{ a := xs.where(fn x { (mix(x ^ k) & 1023) < 20 }).to_array()\n  return a.len() }', f'int64_t *a = malloc(xs_n * 8), c = 0; {LOOP} if ((mix(xs[i] ^ k) & 1023) < 20) a[c++] = xs[i]; __asm__ volatile("" :: "r"(a) : "memory"); free(a); return c;', 'let a: Vec<i64> = xs.iter().copied().filter(|x| mix(*x ^ k) & 1023 < 20).collect(); a.len() as i64')
case(TO, 'fresh_where_map', 'xs:i64 k=fresh:i64', '{ a := xs.where(fn x { (mix(x ^ k) & 1023) < 512 }).map(fn x { x * 3 + 1 }).to_array()\n  return a.len() }', f'int64_t *a = malloc(xs_n * 8), c = 0; {LOOP} if ((mix(xs[i] ^ k) & 1023) < 512) a[c++] = xs[i] * 3 + 1; __asm__ volatile("" :: "r"(a) : "memory"); free(a); return c;', 'let a: Vec<i64> = xs.iter().copied().filter(|x| mix(*x ^ k) & 1023 < 512).map(|x| x * 3 + 1).collect(); a.len() as i64')
case(TO, 'scan', 'xs:$T', '{ a := xs.scan(0$D, fn a, x { a + x }).to_array()\n  return a[a.len() - 1] as i64 }'.replace('.to_array()', ''), f'$CT *a = malloc(xs_n * sizeof *a), s = 0; {LOOP} a[i] = s += xs[i]; {END}', types='i64 f64')
case(TO, 'partition', 'xs:i64', '{ (a, b) := xs.partition(positive)\n  return a.len() * 3 + b.len() + a[0] }', f'int64_t *a = malloc(xs_n * 8), *b = malloc(xs_n * 8), c = 0, d = 0; {LOOP} if (xs[i] > 0) a[c++] = xs[i]; else b[d++] = xs[i]; int64_t r = c * 3 + d + a[0]; free(a), free(b); return r;')
case(TO, 'fresh_partition', 'xs:i64 k=fresh:i64', '{ (a, b) := xs.partition(fn x { (mix(x ^ k) & 1023) < 512 })\n  return a.len() * 3 + b.len() }', f'int64_t *a = malloc(xs_n * 8), *b = malloc(xs_n * 8), c = 0, d = 0; {LOOP} if ((mix(xs[i] ^ k) & 1023) < 512) a[c++] = xs[i]; else b[d++] = xs[i]; __asm__ volatile("" :: "r"(a), "r"(b) : "memory"); free(a), free(b); return c * 3 + d;', 'let (a, b): (Vec<i64>, Vec<i64>) = xs.iter().copied().partition(|x| mix(*x ^ k) & 1023 < 512); (a.len() * 3 + b.len()) as i64')
case(TO, 'records', 'xs:i64', '{ a := xs.map(fn x { Pair { a: x, b: x * 2 } }).to_array()\n  return a[a.len() - 1].b }', f'struct pair {{ int64_t a, b; }} *a = malloc(xs_n * 16); {LOOP} a[i] = (struct pair){{xs[i], xs[i] * 2}}; int64_t r = a[xs_n - 1].b; free(a); return r;')

SORT = 'sort'
MANY = (16, 1000, 100000)
case(SORT, 'plain', 'xs:$T', '{ a := xs.sort()\n  return (a[0] as i64) + a[a.len() / 2] as i64 }', None, 'let mut a = xs.to_vec(); a.sort(); a[0] as i64 + a[a.len() / 2] as i64', types='u8 i32 i64', sizes=MANY)
case(SORT, 'plain', 'xs:f64', '{ a := xs.sort()\n  return (a[0] as i64) + a[a.len() / 2] as i64 }', None, 'let mut a = xs.to_vec(); a.sort_by(f64::total_cmp); a[0] as i64 + a[a.len() / 2] as i64', sizes=MANY)
case(SORT, 'mixed', 'xs:i64', '{ a := xs.map(mix).sort()\n  return a[0] ^ a[a.len() / 2] }', None, 'let mut a: Vec<i64> = xs.iter().map(|x| mix(*x)).collect(); a.sort(); a[0] ^ a[a.len() / 2]', sizes=MANY)
case(SORT, 'distinct', 'xs:i64', '{ a := xs.scan(1, fn a, x { mix(a + x) }).sort()\n  return a[0] ^ a[a.len() / 2] }', None, 'let mut s = 1; let mut a: Vec<i64> = xs.iter().map(|x| { s = mix(s + x); s }).collect(); a.sort(); a[0] ^ a[a.len() / 2]', sizes=MANY)
case(SORT, 'fresh', 'xs:i64 k=fresh:i64', '{ a := xs.map(fn x { mix(mix(x ^ k)) as $T }).sort()\n  return (a[0] as i64) ^ (a[a.len() / 2] as i64) }', None, 'let mut a: Vec<$T> = xs.iter().map(|x| mix(mix(x ^ k)) as $T).collect(); a.sort_unstable(); a[0] as i64 ^ a[a.len() / 2] as i64', types='u8 i16 i32 i64', sizes=(16, 100, 1000, 100000))
case(SORT, 'fresh', 'xs:i64 k=fresh:i64', '{ a := xs.map(fn x { mix(mix(x ^ k)) as $T }).sort()\n  return (a[0] as i64) ^ (a[a.len() / 2] as i64) }', None, 'let mut a: Vec<$T> = xs.iter().map(|x| mix(mix(x ^ k)) as $T).collect(); a.sort_unstable_by($T::total_cmp); a[0] as i64 ^ a[a.len() / 2] as i64', types='f32 f64', sizes=(16, 100, 1000, 100000))
case(SORT, 'fresh_records', 'xs:i64 k=fresh:i64', '{ a := xs.map(fn x { Pair { a: x, b: mix(mix(x ^ k)) } }).sort_by_key(fn p { p.b as $T })\n  return a[0].b ^ a[a.len() / 2].b }', None, 'let mut a: Vec<(i64, i64)> = xs.iter().map(|x| (*x, mix(mix(x ^ k)))).collect(); a.sort_by_key(|p| p.1 as $T); a[0].1 ^ a[a.len() / 2].1', types='u8 i32 i64', sizes=(16, 100, 1000, 100000))
case(SORT, 'nearly', 'xs:i64', '= xs.scan(0, fn a, x { a + x + 90 }).sort().reduce(0, fn a, x { a * 31 + x })', None, 'let mut at = 0i64; let mut v: Vec<i64> = xs.iter().map(|x| { at += x + 90; at }).collect(); v.sort_unstable(); v.iter().fold(0i64, |a, x| a.wrapping_mul(31).wrapping_add(*x))', sizes=(16, 1000, 100000))
case(SORT, 'fresh_small', 'xs:i64 k=fresh:i64', '{ a := xs.map(fn x { (mix(mix(x ^ k)) >> 20) & 1023 }).sort()\n  return a[0] ^ a[a.len() / 2] }', None, 'let mut a: Vec<i64> = xs.iter().map(|x| (mix(mix(x ^ k)) >> 20) & 1023).collect(); a.sort_unstable(); a[0] ^ a[a.len() / 2]', sizes=(16, 100, 1000, 100000))
case(SORT, 'by_key', 'xs:i64', '{ a := xs.sort_by_key(fn x { 0 - x })\n  return a[0] + a[a.len() / 2] }', None, 'let mut a = xs.to_vec(); a.sort_by_key(|x| -x); a[0] + a[a.len() / 2]', sizes=MANY)
case(SORT, 'by', 'xs:i64', '{ a := xs.sort_by(fn a, b { a > b })\n  return a[0] + a[a.len() / 2] }', None, 'let mut a = xs.to_vec(); a.sort_by(|a, b| b.cmp(a)); a[0] + a[a.len() / 2]', sizes=MANY)
case(SORT, 'fresh_by', 'xs:i64 k=fresh:i64', '{ a := xs.map(fn x { mix(mix(x ^ k)) }).sort_by(fn a, b { a > b })\n  return a[0] ^ a[a.len() / 2] }', None, 'let mut a: Vec<i64> = xs.iter().map(|x| mix(mix(x ^ k))).collect(); a.sort_by(|a, b| b.cmp(a)); a[0] ^ a[a.len() / 2]', sizes=(16, 100, 1000, 100000))
case(SORT, 'fresh_by_field', 'xs:i64 k=fresh:i64', '{ a := xs.map(fn x { Pair { a: x, b: mix(mix(x ^ k)) } }).sort_by(fn p, q { p.b < q.b })\n  return a[0].b ^ a[a.len() / 2].b }', None, 'let mut a: Vec<(i64, i64)> = xs.iter().map(|x| (*x, mix(mix(x ^ k)))).collect(); a.sort_by(|p, q| p.1.cmp(&q.1)); a[0].1 ^ a[a.len() / 2].1', sizes=(16, 100, 1000, 100000))
case(SORT, 'fresh_by_two', 'xs:i64 k=fresh:i64', '{ a := xs.map(fn x { r := mix(mix(x ^ k))\n Pair { a: r & 15, b: r >> 8 } }).sort_by(fn p, q { p.a < q.a || (p.a == q.a && p.b > q.b) })\n  return a[0].b ^ a[a.len() / 2].b }', None, 'let mut a: Vec<(i64, i64)> = xs.iter().map(|x| { let r = mix(mix(x ^ k)); (r & 15, r >> 8) }).collect(); a.sort_by(|p, q| p.0.cmp(&q.0).then(q.1.cmp(&p.1))); a[0].1 ^ a[a.len() / 2].1', sizes=(16, 100, 1000, 100000))
case(SORT, 'words_by_key', 'ws:str', '{ a := ws.sort_by_key(fn w { w.trim() })\n  return a[0].len() + a[a.len() / 2].len() }', None, 'let mut a = ws.to_vec(); a.sort_by_key(|w| w.trim()); (a[0].len() + a[a.len() / 2].len()) as i64', sizes=MANY)
case(SORT, 'words', 'ws:str', '{ a := ws.sort()\n  return a[0].len() + a[a.len() / 2].len() }', None, 'let mut a = ws.to_vec(); a.sort(); (a[0].len() + a[a.len() / 2].len()) as i64', sizes=MANY)

# ---- Records and columns -----------------------------------------------------------------------

ROWS = 'records'
EACH = 'for (int64_t i = 0; i < rows_n; i++)'
case(ROWS, 'field_sum', 'rows:P', '= rows.map(fn p { p.id }).sum() as i64', f'int32_t s = 0; {EACH} s += rows[i].id; return s;')
case(ROWS, 'where_field', 'rows:P', '= rows.where(fn p { p.active }).map(fn p { p.id }).sum() as i64', f'int32_t s = 0; {EACH} if (rows[i].active) s += rows[i].id; return s;')
case(ROWS, 'where_ranges', 'rows:P', '= rows.where(fn p { (p.id > 100 && p.id < 200) || (p.id > 500 && p.id < 600) || (p.id > 900 && p.id < 950) }).count()', f'int64_t c = 0; {EACH} {{ int32_t id = rows[i].id; if ((id > 100 && id < 200) || (id > 500 && id < 600) || (id > 900 && id < 950)) c++; }} return c;')
case(ROWS, 'lambda', 'rows:P k=2.5:f64', '= rows.where(fn p { p.active }).map(fn p { p.x * p.y + k }).sum()', f'double s = 0; {EACH} if (rows[i].active) s += rows[i].x * rows[i].y + k; return s;', ret='f64')
case(ROWS, 'where_to_array', 'rows:P', '{ a := rows.where(fn p { p.active }).to_array()\n  return a.len() + (a[a.len() - 1].id as i64) }', f'P *a = malloc(rows_n * sizeof *a); int64_t c = 0; {EACH} if (rows[i].active) a[c++] = rows[i]; int64_t r = c + a[c - 1].id; free(a); return r;', 'let a: Vec<P> = rows.iter().copied().filter(|p| p.active).collect(); a.len() as i64 + a[a.len() - 1].id as i64')
case(ROWS, 'fresh_where', 'rows:P k=fresh:i64', '{ a := rows.where(fn p { (mix((p.id as i64) ^ k) & 1023) < 512 }).to_array()\n  return a.len() }', f'P *a = malloc(rows_n * sizeof *a); int64_t c = 0; {EACH} if ((mix(rows[i].id ^ k) & 1023) < 512) a[c++] = rows[i]; __asm__ volatile("" :: "r"(a) : "memory"); free(a); return c;', 'let a: Vec<P> = rows.iter().copied().filter(|p| mix(p.id as i64 ^ k) & 1023 < 512).collect(); a.len() as i64')
WIDE = EACH.replace('rows', 'wide')
LAST = 'int64_t r = c + a[c - 1].b; free(a); return r;'
case(ROWS, 'wide_where', 'wide:W', '{ a := wide.where(fn w { w.on }).to_array()\n  return a.len() + a[a.len() - 1].b }', f'W *a = malloc(wide_n * sizeof *a); int64_t c = 0; {WIDE} if (wide[i].on) a[c++] = wide[i]; {LAST}', 'let a: Vec<W> = wide.iter().copied().filter(|w| w.on).collect(); a.len() as i64 + a[a.len() - 1].b')
for name, bound in (('fresh_where', 512), ('fresh_where_few', 20)):
    case(ROWS, f'wide_{name}', 'wide:W k=fresh:i64', f'{{ a := wide.where(fn w {{ (mix(w.a ^ k) & 1023) < {bound} }}).to_array()\n  return a.len() }}', f'W *a = malloc(wide_n * sizeof *a); int64_t c = 0; {WIDE} if ((mix(wide[i].a ^ k) & 1023) < {bound}) a[c++] = wide[i]; __asm__ volatile("" :: "r"(a) : "memory"); free(a); return c;', f'let a: Vec<W> = wide.iter().copied().filter(|w| mix(w.a ^ k) & 1023 < {bound}).collect(); std::hint::black_box(&a); a.len() as i64')
case(ROWS, 'wide_to_array', 'wide:W', '{ a := wide.to_array()\n  return a.len() + a[a.len() - 1].b }', f'W *a = malloc(wide_n * sizeof *a); int64_t c = wide_n; {WIDE} a[i] = wide[i]; {LAST}', 'let a = wide.to_vec(); a.len() as i64 + a[a.len() - 1].b')
case(ROWS, 'wide_push', 'wide:W', """{
  mut b: array_builder<W> := array_builder()
  mut i := 0
  loop {
    if i >= wide.len() { break }
    b.push(wide[i])
    i = i + 1
  }
  a := b.build()
  return a.len() + a[a.len() - 1].b
}""", None, 'let mut a: Vec<W> = Vec::new(); for w in wide { a.push(*w) } a.len() as i64 + a[a.len() - 1].b')
COLS = 'soa'
C_COLS = 'const char *base = (const char *)cols; const int32_t *id = (const int32_t *)(base + (cols_n + 3) / 4 * 4); const double *x = (const double *)(base + ((const char *)(id + cols_n) - base + 7) / 8 * 8), *y = x + cols_n; (void)x, (void)y, (void)id;'
OVER = 'for (int64_t i = 0; i < cols_n; i++)'
case(COLS, 'field_sum', 'cols:P', '= cols.id.sum() as i64', f'{C_COLS} int32_t s = 0; {OVER} s += id[i]; return s;', view='soa')
case(COLS, 'where_field', 'cols:P', '= cols.where(.active).id.sum() as i64', f'{C_COLS} int32_t s = 0; {OVER} if (base[i]) s += id[i]; return s;', view='soa')
case(COLS, 'where_two', 'cols:P', '= cols.where(.active).x.where(fn x { x > 50.0 }).count()', f'{C_COLS} int64_t c = 0; {OVER} if (base[i] && x[i] > 50) c++; return c;', view='soa')
case(COLS, 'zip_columns', 'cols:P', '{ x := cols.x\n  y := cols.y\n  a := zip(x, y).map(fn v { v.0 * v.1 }).to_array()\n  return a[a.len() - 1] as i64 }', f'{C_COLS} double *a = malloc(cols_n * 8); {OVER} a[i] = x[i] * y[i]; int64_t r = a[cols_n - 1]; free(a); return r;', view='soa')
case(COLS, 'to_soa', 'xs:i64', '{ return arena { a := xs.map(fn x { Pair { a: x, b: x * 2 } }).to_array()\n  s := a.to_soa()\n  s.b.sum() } }', f'struct pair {{ int64_t a, b; }} *a = malloc(xs_n * 16); {LOOP} a[i] = (struct pair){{xs[i], xs[i] * 2}}; int64_t *c = malloc(xs_n * 16), s = 0; {LOOP} c[i] = a[i].a, c[xs_n + i] = a[i].b; {LOOP} s += c[xs_n + i]; free(a), free(c); return s;')
case(COLS, 'group_sum', 'idx:i64 ys:i64', '{ return arena { a := zip(idx, ys).map(fn v { Pair { a: v.0, b: v.1 } }).to_array()\n  s := a.to_soa()\n  g := s.group_by(.a).sum(.b)\n  g.0.len() + g.1.sum() } }', None, 'let a: Vec<(i64, i64)> = idx.iter().copied().zip(ys.iter().copied()).collect(); let mut m: HashMap<i64, i64> = HashMap::new(); for (k, v) in &a { *m.entry(*k).or_insert(0) += v } m.len() as i64 + m.values().sum::<i64>()')
case(COLS, 'group_texts', 'ws:str', '{ a := ws.map(fn w { Named { name: w, value: w.len() } }).to_array()\n  g := a.group_by(.name).sum(.value)\n  return g.0.len() + g.1.sum() }', None, 'let a: Vec<(&str, i64)> = ws.iter().map(|w| (*w, w.len() as i64)).collect(); let mut m: HashMap<&str, i64> = HashMap::new(); for (k, v) in &a { *m.entry(*k).or_insert(0) += v } m.len() as i64 + m.values().sum::<i64>()')

# ---- Arrays of text ----------------------------------------------------------------------------

WORDS = 'texts'
case(WORDS, 'len_sum', 'ws:str', '= ws.map(fn w { w.len() }).sum()', 'int64_t s = 0; for (int64_t i = 0; i < ws_n; i++) s += ws[i].len; return s;')
case(WORDS, 'equal', 'ws:str', '= ws.where(fn w { w == "cat" }).count()', None, 'ws.iter().filter(|w| **w == "cat").count() as i64')
case(WORDS, 'starts_with', 'ws:str', '= ws.where(fn w { w.starts_with("ab") }).count()', None, 'ws.iter().filter(|w| w.starts_with("ab")).count() as i64')
case(WORDS, 'contains', 'ws:str', '= ws.where(fn w { w.contains("ab") }).count()', None, 'ws.iter().filter(|w| w.contains("ab")).count() as i64')
case(WORDS, 'lengths', 'ws:str', '{ a := ws.map(fn w { w.len() }).to_array()\n  return a[a.len() - 1] }', None, 'let a: Vec<i64> = ws.iter().map(|w| w.len() as i64).collect(); a[a.len() - 1]')

# ---- Loops written by hand ---------------------------------------------------------------------

LOOPS = 'loop'
WALK = '\n  mut i := 0\n  loop {\n    if i >= xs.len() { break }\n'
case(LOOPS, 'sum', 'xs:$T', '{\n  mut s: $T := 0$D' + WALK + '    s = s + xs[i]\n    i = i + 1\n  }\n  return s\n}', f'$CT s = 0; {LOOP} s += xs[i]; return s;', ret='$T', types='u8 i32 i64 f64')
case(LOOPS, 'sum_until_equal', 'xs:$T', '{\n  mut s: $T := 0$D' + WALK.replace('>=', '==') + '    s = s + xs[i]\n    i = i + 1\n  }\n  return s\n}', f'$CT s = 0; {LOOP} s += xs[i]; return s;', ret='$T', types='u8 i32 i64 f64')
case(LOOPS, 'dot', 'xs:i32 ys:i32', '{\n  if ys.len() != xs.len() { return 0 }\n  mut s: i32 := 0' + WALK + '    s = s + xs[i] * ys[i]\n    i = i + 1\n  }\n  return s as i64\n}', f'if (ys_n != xs_n) return 0; int32_t s = 0; {LOOP} s += xs[i] * ys[i]; return s;')
case(LOOPS, 'write', 'xs:$T k=3:$T out:$T', '{\n  if out.len() != xs.len() { return 0 }' + WALK + '    out[i] = xs[i] * k\n    i = i + 1\n  }\n  return 0\n}', f'{LOOP} out[i] = xs[i] * k; return 0;', 'if xs.len() != out.len() { return 0 } for i in 0..xs.len() { out[i] = xs[i].wrapping_mul(k) } 0', types='u8 i32 i64')
case(LOOPS, 'write_f64', 'xs:f64 k=3:f64 out:f64', '{\n  if out.len() != xs.len() { return 0 }' + WALK + '    out[i] = xs[i] * k\n    i = i + 1\n  }\n  return 0\n}', f'{LOOP} out[i] = xs[i] * k; return 0;')
case(LOOPS, 'reverse', 'xs:i64 out:i64', '{\n  n := xs.len()' + WALK + '    out[i] = xs[n - 1 - i]\n    i = i + 1\n  }\n  return 0\n}', f'{LOOP} out[i] = xs[xs_n - 1 - i]; return 0;', 'let n = xs.len(); for i in 0..n { out[i] = xs[n - 1 - i] } 0')
case(LOOPS, 'neighbours', 'xs:i32 out:i32', '{\n  n := xs.len()\n  mut i := 1\n  loop {\n    if i + 1 >= n { break }\n    out[i] = xs[i - 1] + xs[i] * 2 + xs[i + 1]\n    i = i + 1\n  }\n  return 0\n}', 'for (int64_t i = 1; i + 1 < xs_n; i++) out[i] = xs[i - 1] + xs[i] * 2 + xs[i + 1]; return 0;', 'let n = xs.len(); for i in 1..n - 1 { out[i] = xs[i - 1].wrapping_add(xs[i] * 2).wrapping_add(xs[i + 1]) } 0')
case(LOOPS, 'blur_clamped', 'xs:f64 ys:f64 out:f64', """{
  n := xs.len()
  mut i := 0
  loop {
    if i >= n { break }
    mut s := 0.0
    mut k := 0
    loop {
      if k >= 9 { break }
      s = s + xs[(i + k - 4).max(0).min(n - 1)] * ys[k]
      k = k + 1
    }
    out[i] = s
    i = i + 1
  }
  return 0
}""", f'{LOOP} {{ double s = 0; for (int64_t k = 0; k < 9; k++) {{ int64_t at = i + k - 4; at = at < 0 ? 0 : at; at = at > xs_n - 1 ? xs_n - 1 : at; s += xs[at] * ys[k]; }} out[i] = s; }} return 0;', counts={'ys': 9})
case(LOOPS, 'histogram', 'xs:u8 out:i64', '{\n  out.map(fn x { 0 }).count()' + WALK + '    at := xs[i] as i64\n    out[at] = out[at] + 1\n    i = i + 1\n  }\n  return 0\n}'.replace('  out.map(fn x { 0 }).count()\n', ''), f'{LOOP} out[xs[i]]++; return 0;', counts={'out': 256})
case(LOOPS, 'matrix', 'xs:f64 ys:f64 out:f64', """{
  mut i := 0
  loop {
    if i >= 32 { break }
    mut j := 0
    loop {
      if j >= 32 { break }
      mut s := 0.0
      mut k := 0
      loop {
        if k >= 32 { break }
        s = s + xs[i * 32 + k] * ys[k * 32 + j]
        k = k + 1
      }
      out[i * 32 + j] = s
      j = j + 1
    }
    i = i + 1
  }
  return 0
}""", 'for (int i = 0; i < 32; i++) for (int j = 0; j < 32; j++) { double s = 0; for (int k = 0; k < 32; k++) s += xs[i * 32 + k] * ys[k * 32 + j]; out[i * 32 + j] = s; } return 0;', sizes=(1024,), per=32)
case(LOOPS, 'small_table', 'xs:i64 ys:u8', """{
  mut s := 0
  mut i := 0
  loop {
    if i >= xs.len() { break }
    weights := [3, 1, 4, 1, 5, 9, 2, 6, 5, 3, 5, 8, 9, 7, 9, 3]
    s = s + xs[i] * weights[(ys[i] & 15) as i64]
    i = i + 1
  }
  return s
}""", f'int64_t s = 0; {LOOP} {{ const int64_t weights[] = {{3, 1, 4, 1, 5, 9, 2, 6, 5, 3, 5, 8, 9, 7, 9, 3}}; s += xs[i] * weights[ys[i] & 15]; }} return s;')
case(LOOPS, 'matrix_rows', 'xs:f64 ys:f64 out:f64', """{
  mut i := 0
  loop {
    if i >= 32 { break }
    mut j := 0
    loop {
      if j >= 32 { break }
      out[i * 32 + j] = 0.0
      j = j + 1
    }
    mut k := 0
    loop {
      if k >= 32 { break }
      x := xs[i * 32 + k]
      mut m := 0
      loop {
        if m >= 32 { break }
        out[i * 32 + m] = out[i * 32 + m] + x * ys[k * 32 + m]
        m = m + 1
      }
      k = k + 1
    }
    i = i + 1
  }
  return 0
}""", 'for (int i = 0; i < 32; i++) { for (int j = 0; j < 32; j++) out[i * 32 + j] = 0; for (int k = 0; k < 32; k++) for (int j = 0; j < 32; j++) out[i * 32 + j] += xs[i * 32 + k] * ys[k * 32 + j]; } return 0;', sizes=(1024,), per=32)
case(LOOPS, 'rows_of_caller', 'xs:f64 ys:f64 mut_out:f64', """{
  mut k := 0
  loop {
    if k >= 32 { break }
    x := xs[k]
    mut m := 0
    loop {
      if m >= 32 { break }
      mut_out[m] = mut_out[m] * 0.5 + x * ys[k * 32 + m]
      m = m + 1
    }
    k = k + 1
  }
  return 0
}""", 'for (int k = 0; k < 32; k++) for (int j = 0; j < 32; j++) mut_out[j] = mut_out[j] * 0.5 + xs[k] * ys[k * 32 + j]; return 0;', sizes=(1024,))
case(LOOPS, 'find_first', 'xs:i32 k=126:i32', '{' + WALK + '    if xs[i] == k { return i }\n    i = i + 1\n  }\n  return 0 - 1\n}', f'{LOOP} if (xs[i] == k) return i; return -1;')
case(LOOPS, 'binary_search', 'idx:i64 xs:i64', """{
  mut found := 0
  mut q := 0
  loop {
    if q >= idx.len() { break }
    mut low := 0
    mut high := xs.len()
    loop {
      if low >= high { break }
      middle := (low + high) / 2
      if middle * 2 < idx[q] { low = middle + 1 } else { high = middle }
    }
    found = found + low + xs[low.min(xs.len() - 1)]
    q = q + 1
  }
  return found
}""", 'int64_t found = 0; for (int64_t q = 0; q < idx_n; q++) { int64_t low = 0, high = xs_n; while (low < high) { int64_t middle = (low + high) / 2; if (middle * 2 < idx[q]) low = middle + 1; else high = middle; } found += low + xs[low < xs_n - 1 ? low : xs_n - 1]; } return found;', sizes=(4000,))
case(LOOPS, 'collatz', 'idx:i64', """{
  mut steps := 0
  mut i := 0
  loop {
    if i >= idx.len() { break }
    mut x := idx[i] + 1
    loop {
      if x == 1 { break }
      x = if x % 2 == 0 { x / 2 } else { x * 3 + 1 }
      steps = steps + 1
    }
    i = i + 1
  }
  return steps
}""", 'int64_t steps = 0; for (int64_t i = 0; i < idx_n; i++) for (int64_t x = idx[i] + 1; x != 1; steps++) x = x % 2 == 0 ? x / 2 : x * 3 + 1; return steps;', sizes=(1000,), per=50)

# ---- vecN and maskN ------------------------------------------------------------------------------

VEC = 'vec'
V4 = 'typedef float v4 __attribute__((vector_size(16), aligned(4))); '
VLOOP = '\n  mut i := 0\n  loop {\n    if i + 4 > xs.len() { break }\n'
case(VEC, 'sum_f32', 'xs:f32', '{\n  mut s: vec4<f32> := [0.0, 0.0, 0.0, 0.0]' + VLOOP + '    v: vec4<f32> := xs.load(i)\n    s = s + v\n    i = i + 4\n  }\n  return s[0] + s[1] + s[2] + s[3]\n}', V4 + 'v4 s = {0}; for (int64_t i = 0; i + 4 <= xs_n; i += 4) s += *(const v4 *)(xs + i); return s[0] + s[1] + s[2] + s[3];', ret='f32')
case(VEC, 'dot_f32', 'xs:f32 ys:f32', '{\n  if ys.len() != xs.len() { return 0.0 }\n  mut s: vec4<f32> := [0.0, 0.0, 0.0, 0.0]' + VLOOP + '    a: vec4<f32> := xs.load(i)\n    b: vec4<f32> := ys.load(i)\n    s = fma(a, b, s)\n    i = i + 4\n  }\n  return s[0] + s[1] + s[2] + s[3]\n}', V4 + 'v4 s = {0}; for (int64_t i = 0; i + 4 <= xs_n; i += 4) s = __builtin_elementwise_fma(*(const v4 *)(xs + i), *(const v4 *)(ys + i), s); return s[0] + s[1] + s[2] + s[3];', ret='f32')
case(VEC, 'dot_f32_wide', 'xs:f32 ys:f32', '{\n  if ys.len() != xs.len() { return 0.0 }\n  zero := 0.0 as f32\n  mut s: vec16<f32> := [zero, zero, zero, zero, zero, zero, zero, zero, zero, zero, zero, zero, zero, zero, zero, zero]' + VLOOP.replace('4', '16') + '    a: vec16<f32> := xs.load(i)\n    b: vec16<f32> := ys.load(i)\n    s = fma(a, b, s)\n    i = i + 16\n  }\n  return s.max()\n}', V4.replace('16', '64').replace('v4', 'v16') + 'v16 s = {0}; for (int64_t i = 0; i + 16 <= xs_n; i += 16) s = __builtin_elementwise_fma(*(const v16 *)(xs + i), *(const v16 *)(ys + i), s); float m = s[0]; for (int i = 1; i < 16; i++) m = s[i] > m ? s[i] : m; return m;', ret='f32')
case(VEC, 'mask_sum_f32', 'xs:f32 k=7:f32', '{\n  mut s: vec4<f32> := [0.0, 0.0, 0.0, 0.0]' + VLOOP + '    v: vec4<f32> := xs.load(i)\n    s = s + select(v > k, v, 0.0)\n    i = i + 4\n  }\n  return s[0] + s[1] + s[2] + s[3]\n}', V4 + 'typedef int i4 __attribute__((vector_size(16))); v4 s = {0}; for (int64_t i = 0; i + 4 <= xs_n; i += 4) { v4 v = *(const v4 *)(xs + i); s += (v4)((i4)v & (v > k)); } return s[0] + s[1] + s[2] + s[3];', ret='f32')
case(VEC, 'sum_where', 'xs:i32 k=7:i32', '{\n  mut s: i32 := 0' + VLOOP + '    v: vec4<i32> := xs.load(i)\n    s = s + v.sum_where(v > k)\n    i = i + 4\n  }\n  return s as i64\n}', f'int32_t s = 0; {LOOP} if (xs[i] > k) s += xs[i]; return s;')
case(VEC, 'axpy_f32', 'xs:f32 ys:f32 k=3:f32 out:f32', '{\n  if ys.len() != xs.len() || out.len() != xs.len() { return 0 }' + VLOOP + '    a: vec4<f32> := xs.load(i)\n    b: vec4<f32> := ys.load(i)\n    out.store(i, a * k + b)\n    i = i + 4\n  }\n  return 0\n}', V4 + 'for (int64_t i = 0; i + 4 <= xs_n; i += 4) *(v4 *)(out + i) = *(const v4 *)(xs + i) * k + *(const v4 *)(ys + i); return 0;')
def vec_case(name, lanes, t, args, align, c, ret='i64', step=None, **more):
    size = {'8': 1, '16': 2, '32': 4, '64': 8}[t[1:]] * lanes
    ctype = {'f32': 'float', 'f64': 'double'}.get(t, f'{"u" if t[:1] == "u" else ""}int{t[1:]}_t')
    def put(text):
        return text.replace('$V', f'vec{lanes}<{t}>').replace('$N', str(lanes)).replace('$T', t).replace('$CT', ctype)
    head = f'typedef {ctype} vt __attribute__((vector_size({size}), aligned({size // lanes}))); '
    case(VEC, name, args, '{\n' + put(align) + '\n}', head + put(c), ret=ret, **more)
NEXT = '  mut i := 0\n  loop {\n    if i + $N > xs.len() { break }\n'
EVERY = 'for (int64_t i = 0; i + $N <= xs_n; i += $N)'
vec_case('div_i32', 4, 'i32', 'xs:i32 ys:i32 out:i32', '  if ys.len() != xs.len() || out.len() != xs.len() { return 0 }\n' + NEXT + '    a: $V := xs.load(i)\n    b: $V := ys.load(i)\n    out.store(i, a / (b | 1))\n    i = i + $N\n  }\n  return 0', EVERY + ' { vt a = *(const vt *)(xs + i), b = *(const vt *)(ys + i) | 1; for (int j = 0; j < $N; j++) out[i + j] = a[j] / b[j]; } return 0;')
vec_case('max_i32', 4, 'i32', 'xs:i32', '  mut best: $V := [-9, -9, -9, -9]\n' + NEXT + '    v: $V := xs.load(i)\n    best = best.max(v)\n    i = i + $N\n  }\n  return best.max() as i64', 'vt best = {-9, -9, -9, -9}; ' + EVERY + ' best = __builtin_elementwise_max(best, *(const vt *)(xs + i)); return __builtin_reduce_max(best);')
vec_case('threshold_u8', 16, 'u8', 'xs:u8 k=7:u8 out:u8', '  if out.len() != xs.len() { return 0 }\n  white := 255 as u8\n' + NEXT + '    v: $V := xs.load(i)\n    out.store(i, select(v > k, v ^ white, 0 as u8))\n    i = i + $N\n  }\n  return 0', EVERY + ' { vt v = *(const vt *)(xs + i); *(vt *)(out + i) = (vt)(v > k) & ~v; } return 0;')
vec_case('dot_each', 4, 'f32', 'xs:f32 ys:f32', '  if ys.len() != xs.len() { return 0.0 }\n  mut s: f32 := 0.0\n' + NEXT + '    a: $V := xs.load(i)\n    b: $V := ys.load(i)\n    s = s + dot(a, b)\n    i = i + $N\n  }\n  return s', 'float s = 0; ' + EVERY + ' { vt p = *(const vt *)(xs + i) * *(const vt *)(ys + i); s += ((p[0] + p[1]) + p[2]) + p[3]; } return s;', ret='f32')
vec_case('rows', 4, 'f32', 'idx:i64 ys:f32 out:f32', '  mut r := 0\n  loop {\n    if r >= idx.len() || (r + 1) * 64 > ys.len() || r >= out.len() { break }\n    zero := 0.0 as f32\n    mut s: $V := [zero, zero, zero, zero]\n    mut c := 0\n    loop {\n      if c >= 64 { break }\n      v: $V := ys.load(r * 64 + c)\n      s = s + v * v\n      c = c + $N\n    }\n    out[r] = s[0] + s[1] + s[2] + s[3]\n    r = r + 1\n  }\n  return r', 'int64_t r = 0; for (; r < idx_n && (r + 1) * 64 <= ys_n && r < out_n; r++) { vt s = {0}; for (int c = 0; c < 64; c += $N) { vt v = *(const vt *)(ys + r * 64 + c), p = v * v; s += p; } out[r] = s[0] + s[1] + s[2] + s[3]; } return r;', counts={'ys': 6400, 'out': 100}, sizes=(100,), per=64)
vec_case('by_block', 4, 'i32', 'xs:i32', '  mut s: $V := [0, 0, 0, 0]\n  mut b := 0\n  loop {\n    if b >= xs.len() / $N { break }\n    v: $V := xs.load(b * $N)\n    s = s + v * v\n    b = b + 1\n  }\n  return (s[0] + s[1] + s[2] + s[3]) as i64', 'vt s = {0}; for (int64_t b = 0; b < xs_n / $N; b++) { vt v = *(const vt *)(xs + b * $N); s += v * v; } return (int32_t)(s[0] + s[1] + s[2] + s[3]);')
vec_case('sqrt_f64', 2, 'f64', 'xs:f64 ys:f64 out:f64', '  if ys.len() != xs.len() || out.len() != xs.len() { return 0 }\n' + NEXT + '    x: $V := xs.load(i)\n    y: $V := ys.load(i)\n    out.store(i, x / (x * x + y * y + 1.0).sqrt())\n    i = i + $N\n  }\n  return 0', EVERY + ' { vt x = *(const vt *)(xs + i), y = *(const vt *)(ys + i); *(vt *)(out + i) = x / __builtin_elementwise_sqrt(x * x + y * y + 1.0); } return 0;')
vec_case('helpers', 4, 'f32', 'xs:f32 k=3:f32 out:f32', '  if out.len() != xs.len() { return 0 }\n' + NEXT + '    v: $V := xs.load(i)\n    out.store(i, vec_clamp(vec_scale(v, k), 90.0))\n    i = i + $N\n  }\n  return 0', EVERY + ' { vt v = *(const vt *)(xs + i) * k; vt m = (vt){90, 90, 90, 90}; *(vt *)(out + i) = __builtin_elementwise_min(v, m); } return 0;')
vec_case('mix_u32', 4, 'u32', 'xs:u32 out:u32', '  if out.len() != xs.len() { return 0 }\n  five := 5 as u32\n  rest := 27 as u32\n' + NEXT + '    v: $V := xs.load(i)\n    out.store(i, ((v << five) | (v >> rest)) ^ (v * (2654435761 as u32)))\n    i = i + $N\n  }\n  return 0', EVERY + ' { vt v = *(const vt *)(xs + i); *(vt *)(out + i) = ((v << 5) | (v >> 27)) ^ (v * 2654435761u); } return 0;')
vec_case('wide_blend', 16, 'f32', 'xs:f32 ys:f32 out:f32', '  if ys.len() != xs.len() || out.len() != xs.len() { return 0 }\n' + NEXT + '    a: $V := xs.load(i)\n    b: $V := ys.load(i)\n    out.store(i, select(a > b, a * 0.5, b * 0.25 + a))\n    i = i + $N\n  }\n  return 0', 'for (int64_t i = 0; i < xs_n / 16 * 16; i++) { float half = xs[i] * 0.5f, part = ys[i] * 0.25f; out[i] = xs[i] > ys[i] ? half : part + xs[i]; } return 0;')
vec_case('with_tail', 4, 'f32', 'xs:f32 ys:f32', '  if ys.len() != xs.len() { return 0.0 }\n  zero := 0.0 as f32\n  mut s: $V := [zero, zero, zero, zero]\n' + NEXT + '    a: $V := xs.load(i)\n    b: $V := ys.load(i)\n    s = fma(a, b, s)\n    i = i + $N\n  }\n  mut t := s[0] + s[1] + s[2] + s[3]\n  loop {\n    if i >= xs.len() { break }\n    t = t + xs[i] * ys[i]\n    i = i + 1\n  }\n  return t', 'vt s = {0}; int64_t i = 0; for (; i + 4 <= xs_n; i += 4) s = __builtin_elementwise_fma(*(const vt *)(xs + i), *(const vt *)(ys + i), s); float t = s[0] + s[1] + s[2] + s[3]; for (; i < xs_n; i++) t += xs[i] * ys[i]; return t;', ret='f32', sizes=(19, 4003))

# ---- Text ----------------------------------------------------------------------------------------

TEXT = 'text'
BIG = (100, 100000)
case(TEXT, 'find_byte', 's:text', '{ return s.find("#") else { 0 - 1 } }', None, "s.find('#').map_or(-1, |at| at as i64)", sizes=BIG)
case(TEXT, 'find_word', 's:text', '{ return s.find("needle in it") else { 0 - 1 } }', None, 's.find("needle in it").map_or(-1, |at| at as i64)', sizes=BIG)
case(TEXT, 'rfind_word', 's:text', '{ return s.rfind("needle in it") else { 0 - 1 } }', None, 's.rfind("needle in it").map_or(-1, |at| at as i64)', sizes=BIG)
case(TEXT, 'split_lines', 's:text', '{\n  lines := s.split("\\n")\n  return lines.map(fn l { l.len() }).reduce(lines.len(), fn a, x { a ^ x })\n}', None, "let lines: Vec<&str> = s.split('\\n').collect(); lines.iter().fold(lines.len(), |a, l| a ^ l.len()) as i64", sizes=BIG)
case(TEXT, 'split_words', 's:text', '{\n  words := s.split(" ")\n  return words.map(fn l { l.len() }).reduce(words.len(), fn a, x { a ^ x })\n}', None, "let words: Vec<&str> = s.split(' ').collect(); words.iter().fold(words.len(), |a, l| a ^ l.len()) as i64", sizes=BIG)
case(TEXT, 'lines_by_find', 's:text', """{
  mut rest := s
  mut count := 0
  loop {
    at := rest.find("\\n") else { break }
    if rest[..at].starts_with("ab") { count = count + 1 }
    rest = rest[at + 1..]
  }
  return count
}""", None, "s.split('\\n').filter(|l| l.starts_with(\"ab\")).count() as i64", sizes=BIG)
case(TEXT, 'lines_by_place', 's:text', """{
  mut at := 0
  mut count := 0
  loop {
    if at >= s.len() { break }
    end := match s[at..s.len()].find("\\n") { Some(found) => at + found, None => s.len() }
    if s[at..end].starts_with("ab") { count = count + 1 }
    at = end + 1
  }
  return count
}""", None, "s.split('\\n').filter(|l| l.starts_with(\"ab\")).count() as i64", sizes=BIG)
case(TEXT, 'bytes_count', 's:text', '= s.bytes().where(fn b { b == 32 }).count()', 'int64_t c = 0; for (int64_t i = 0; i < s_n; i++) if (s[i] == 32) c++; return c;', "s.bytes().filter(|b| *b == b' ').count() as i64", sizes=BIG)
case(TEXT, 'count_space', 's:text', '= s.bytes().where(fn c { c == 32 as u8 || c == 9 as u8 || c == 10 as u8 || c == 13 as u8 }).count()', 'int64_t c = 0; for (int64_t i = 0; i < s_n; i++) c += s[i] == 32 || s[i] == 9 || s[i] == 10 || s[i] == 13; return c;', "s.bytes().filter(|&c| c == 32 || c == 9 || c == 10 || c == 13).count() as i64", sizes=BIG)
case(TEXT, 'count_json', 's:text', '= s.bytes().where(fn c { c == 123 as u8 || c == 125 as u8 || c == 91 as u8 || c == 93 as u8 || c == 44 as u8 || c == 58 as u8 || c == 34 as u8 }).count()', 'int64_t c = 0; for (int64_t i = 0; i < s_n; i++) c += s[i] == 123 || s[i] == 125 || s[i] == 91 || s[i] == 93 || s[i] == 44 || s[i] == 58 || s[i] == 34; return c;', "s.bytes().filter(|&c| c == 123 || c == 125 || c == 91 || c == 93 || c == 44 || c == 58 || c == 34).count() as i64", sizes=BIG)
case(INTO, 'mark_json', 'xs:u8 out:u8', '{ xs.map(fn c { if c == 123 as u8 || c == 125 as u8 || c == 91 as u8 || c == 93 as u8 || c == 44 as u8 || c == 58 as u8 || c == 34 as u8 { 1 as u8 } else { 0 as u8 } }).map_into(out)\n  return 0 }', None, 'for i in 0..xs.len() { let c = xs[i]; out[i] = (c == 123 || c == 125 || c == 91 || c == 93 || c == 44 || c == 58 || c == 34) as u8; } 0')
case(INTO, 'mark_json_local', 'xs:u8 out:u8', '''{ xs.map(fn c {
    hit := is_json(c)
    if hit { 1 as u8 } else { 0 as u8 }
  }).map_into(out)
  return 0 }''', None, 'for i in 0..xs.len() { let c = xs[i]; out[i] = (c == 123 || c == 125 || c == 91 || c == 93 || c == 44 || c == 58 || c == 34) as u8; } 0')
case(TEXT, 'words_to_array', 's:text', '{ a := s.bytes().where(in_word).to_array()\n  return a.len() + a[a.len() - 1] as i64 }', None, "let a: Vec<u8> = s.bytes().filter(|&c| c.is_ascii_alphabetic() || c == b'_').collect(); a.len() as i64 + a[a.len() - 1] as i64", sizes=BIG)
case(TEXT, 'loop_json', 's:text', """{
  b := s.bytes()
  mut n := 0
  mut i := 0
  loop {
    if i >= b.len() { break }
    if is_json(b[i]) { n = n * 3 + i }
    i = i + 1
  }
  return n
}""", 'int64_t n = 0; for (int64_t i = 0; i < s_n; i++) if (s[i] == 123 || s[i] == 125 || s[i] == 91 || s[i] == 93 || s[i] == 44 || s[i] == 58 || s[i] == 34) n = (int64_t)((uint64_t)n * 3 + i); return n;', None, sizes=BIG)
case(TEXT, 'words_by_call', 's:text', """{
  b := s.bytes()
  mut words := 0
  mut i := 0
  loop {
    if i >= b.len() { break }
    start := i
    loop {
      if i >= b.len() { break }
      if !in_word(b[i]) { break }
      i = i + 1
    }
    if i > start { words = words + 1 } else { i = i + 1 }
  }
  return words
}""", 'int64_t words = 0; for (int64_t i = 0; i < s_n;) { int64_t start = i; for (; i < s_n; i++) { uint8_t c = s[i]; if (!((c >= 97 && c <= 122) || (c >= 65 && c <= 90) || c == 95)) break; } if (i > start) words++; else i++; } return words;', None, sizes=BIG)
case(TEXT, 'upper', 's:text', """{
  b := s.bytes().map(fn c { if c >= 97 && c <= 122 { c - 32 } else { c } }).to_array()
  return b[b.len() - 1] as i64
}""", None, 'let b = s.to_ascii_uppercase(); b.as_bytes()[b.len() - 1] as i64', sizes=BIG)
case(TEXT, 'copy_validated', 'u:text', """{
  b := u.bytes().to_array()
  checked := b[..].as_str() else { return 0 - 1 }
  return checked.len()
}""", None, 'let b = u.as_bytes().to_vec(); std::str::from_utf8(&b).map_or(-1, |t| t.len() as i64)', sizes=BIG)
case(TEXT, 'numbers_split', 'd:text', """{
  mut s := 0
  mut rest := d
  loop {
    at := rest.find(",") else { break }
    s = s + (rest[..at].parse_i64() else { 0 })
    rest = rest[at + 1..]
  }
  return s
}""", None, "let mut s = 0; let mut rest = d; while let Some(at) = rest.find(',') { s += rest[..at].parse::<i64>().unwrap_or(0); rest = &rest[at + 1..]; } s", sizes=BIG)
case(TEXT, 'numbers_pipeline', 'd:text', '= d.split(",").map(fn t { t.parse_i64() else { 0 } }).sum()', None, "d.split(',').map(|t| t.parse::<i64>().unwrap_or(0)).sum()", sizes=BIG)
case(TEXT, 'compare', 'ws:str', """{
  mut c := 0
  mut i := 1
  loop {
    if i >= ws.len() { break }
    if ws[i] < ws[i - 1] { c = c + 1 }
    if ws[i] == ws[i - 1] { c = c + 1 }
    i = i + 1
  }
  return c
}""", None, 'let mut c = 0; for i in 1..ws.len() { if ws[i] < ws[i - 1] { c += 1 } if ws[i] == ws[i - 1] { c += 1 } } c')
case(TEXT, 'trim', 'ws:str', '= ws.map(fn w { w.trim().len() }).sum()', None, "ws.iter().map(|w| w.trim_matches(|c: char| c.is_ascii_whitespace()).len() as i64).sum()")
case(TEXT, 'own_trim', 'ws:str', '= ws.where(fn w { w == w.trim() }).count()', None, "ws.iter().filter(|w| **w == w.trim_matches(|c: char| c.is_ascii_whitespace())).count() as i64")
case(TEXT, 'clone', 'ws:str', """{
  mut c := 0
  mut i := 0
  loop {
    if i >= ws.len() { break }
    copy := ws[i].clone()
    c = c + copy.len()
    i = i + 1
  }
  return c
}""", None, 'let mut c = 0; for w in ws { let copy = std::hint::black_box(w.to_string()); c += copy.len() as i64 } c')

BUILD = 'builder'
case(BUILD, 'join', 'ws:str', """{
  mut b := builder()
  mut i := 0
  loop {
    if i >= ws.len() { break }
    if i > 0 { b.write(", ") }
    b.write(ws[i])
    i = i + 1
  }
  t := b.to_string()
  return t.len()
}""", None, 'let mut b = String::new(); for (i, w) in ws.iter().enumerate() { if i > 0 { b.push_str(", ") } b.push_str(w) } b.len() as i64')
case(BUILD, 'numbers', 'xs:i64', """{
  mut b := builder()
  mut i := 0
  loop {
    if i >= xs.len() { break }
    b.write_int(xs[i])
    b.write(",")
    i = i + 1
  }
  t := b.to_string()
  return t.len()
}""", None, 'use std::fmt::Write; let mut b = String::new(); for x in xs { write!(b, "{},", x).unwrap() } b.len() as i64')
case(BUILD, 'template', 'xs:i64 ws:str', """{
  if ws.len() != xs.len() { return 0 }
  mut c := 0
  mut i := 0
  loop {
    if i >= xs.len() { break }
    t := template "id={xs[i]} name={ws[i]};"
    c = c + t.len()
    i = i + 1
  }
  return c
}""", None, 'let mut c = 0; for i in 0..xs.len() { let t = format!("id={} name={};", xs[i], ws[i]); c += t.len() as i64 } c')
case(BUILD, 'chars', 's:text', """{
  mut b := builder()
  mut i := 0
  loop {
    if i >= s.len() { break }
    b.write_char('x')
    i = i + 1
  }
  t := b.to_string()
  return t.len()
}""", None, "let mut b = String::new(); for _ in 0..s.len() { b.push('x') } b.len() as i64", sizes=(100, 4000))
case(BUILD, 'chars_of', 's:text', """{
  c := s.bytes()
  mut b := builder()
  mut i := 0
  loop {
    if i >= c.len() { break }
    b.write_char(c[i] as char)
    i = i + 1
  }
  t := b.to_string()
  return t.len()
}""", None, "let mut b = String::new(); for c in s.bytes() { b.push(c as char) } b.len() as i64", sizes=(100, 4000))
case(BUILD, 'escape', 's:text', """{
  c := s.bytes()
  mut b := builder()
  mut i := 0
  loop {
    if i >= c.len() { break }
    if c[i] == 111 { b.write("&#1;") } else { b.write_char(c[i] as char) }
    i = i + 1
  }
  t := b.to_string()
  return t.len()
}""", None, "let mut b = String::new(); for c in s.bytes() { if c == 111 { b.push_str(\"&#1;\") } else { b.push(c as char) } } b.len() as i64", sizes=(100, 4000))
case(BUILD, 'slices', 's:text', """{
  mut b := builder()
  mut i := 0
  loop {
    if i + 2 > s.len() { break }
    b.write(s[i..i + 2])
    i = i + 2
  }
  t := b.to_string()
  return t.len()
}""", None, "let mut b = String::new(); let mut i = 0; while i + 2 <= s.len() { b.push_str(&s[i..i + 2]); i += 2 } b.len() as i64", sizes=(100, 4000))
case(BUILD, 'fields', 'xs:i64 ws:str', """{
  if ws.len() != xs.len() { return 0 }
  mut b := builder()
  mut i := 0
  loop {
    if i >= xs.len() { break }
    if i > 0 { b.write(",") }
    b.write("{\\"id\\":")
    b.write_int(xs[i])
    b.write(",\\"on\\":")
    if xs[i] > 0 { b.write("true") } else { b.write("false") }
    b.write("}")
    i = i + 1
  }
  t := b.to_string()
  return t.len()
}""", None, 'use std::fmt::Write; let mut b = String::new(); for i in 0..xs.len() { if i > 0 { b.push(\',\') } b.push_str("{\\"id\\":"); write!(b, "{}", xs[i]).unwrap(); b.push_str(",\\"on\\":"); b.push_str(if xs[i] > 0 { "true" } else { "false" }); b.push(\'}\') } b.len() as i64')

# ---- Buffers and array builders --------------------------------------------------------------------

BUF = 'buffer'
for put, type_ in (('put_u8', 'u8'), ('put_i32_le', 'i32'), ('put_f32_le', 'f32'), ('put_f64_be', 'f64')):
    turn = 'to_be_bytes' if put.endswith('be') else 'to_le_bytes'
    case(BUF, put, f'xs:{type_}', f"""{{
  mut b := buffer(0)
  mut i := 0
  loop {{
    if i >= xs.len() {{ break }}
    b.{put}(xs[i])
    i = i + 1
  }}
  return b.len()
}}""", None, f'let mut b: Vec<u8> = Vec::new(); for x in xs {{ b.extend_from_slice(&x.{turn}()) }} std::hint::black_box(&b); b.len() as i64')
case(BUF, 'put_sized', 'xs:f32', """{
  mut b := buffer(xs.len() * 4)
  mut i := 0
  loop {
    if i >= xs.len() { break }
    b.put_f32_le(xs[i] * 0.5)
    i = i + 1
  }
  return b.len()
}""", None, 'let mut b: Vec<u8> = Vec::with_capacity(xs.len() * 4); for x in xs { b.extend_from_slice(&(x * 0.5).to_le_bytes()) } std::hint::black_box(&b); b.len() as i64')
case(BUF, 'append_parts', 'xs:u8', """{
  mut b := buffer(xs.len())
  mut i := 0
  loop {
    if i + 4 > xs.len() { break }
    b.append(xs[i..i + 3])
    i = i + 4
  }
  return b.len()
}""", None, 'let mut b: Vec<u8> = Vec::with_capacity(xs.len()); let mut i = 0; while i + 4 <= xs.len() { b.extend_from_slice(&xs[i..i + 3]); i += 4 } std::hint::black_box(&b); b.len() as i64', sizes=(100, 4000))
case(BUILD, 'hex', 'xs:u8', """{
  digits := "0123456789abcdef"
  mut b := builder()
  mut i := 0
  loop {
    if i >= xs.len() { break }
    high := xs[i] as i64 / 16
    low := xs[i] as i64 % 16
    b.write(digits[high..high + 1])
    b.write(digits[low..low + 1])
    i = i + 1
  }
  t := b.to_string()
  return t.len()
}""", None, 'let digits = "0123456789abcdef"; let mut b = String::new(); for x in xs { let (h, l) = ((x / 16) as usize, (x % 16) as usize); b.push_str(&digits[h..h + 1]); b.push_str(&digits[l..l + 1]) } b.len() as i64', sizes=(32, 4000))
case(BUF, 'append', 'ws:str', """{
  mut b := buffer(0)
  mut i := 0
  loop {
    if i >= ws.len() { break }
    b.append(ws[i])
    i = i + 1
  }
  return b.len()
}""", None, 'let mut b: Vec<u8> = Vec::new(); for w in ws { b.extend_from_slice(w.as_bytes()) } std::hint::black_box(&b); b.len() as i64')
case(BUF, 'read_i32', 's:text', """{
  raw := s.bytes()
  mut t: i32 := 0
  mut i := 0
  loop {
    if i + 4 > raw.len() { break }
    t = t + raw.i32_le(i)
    i = i + 4
  }
  return t as i64
}""", 'int32_t t = 0; for (int64_t i = 0; i + 4 <= s_n; i += 4) { int32_t v; memcpy(&v, s + i, 4); t += v; } return t;', 's.as_bytes().chunks_exact(4).fold(0i32, |t, c| t.wrapping_add(i32::from_le_bytes(c.try_into().unwrap()))) as i64', sizes=(64, 16000), per=0.25)
case(BUF, 'read_by_index', 's:text', """{
  raw := s.bytes()
  n := raw.len() / 4
  mut t: i32 := 0
  mut i := 0
  loop {
    if i >= n { break }
    t = t + raw.i32_le(i * 4)
    i = i + 1
  }
  return t as i64
}""", 'int32_t t = 0; for (int64_t i = 0; i < s_n / 4; i++) { int32_t v; memcpy(&v, s + i * 4, 4); t += v; } return t;', sizes=(64, 16000), per=0.25)

ARR = 'array_builder'
case(ARR, 'push', 'xs:$T', """{
  mut b: array_builder<$T> := array_builder()
  mut i := 0
  loop {
    if i >= xs.len() { break }
    b.push(xs[i])
    i = i + 1
  }
  a := b.build()
  return a.len()
}""", None, 'let mut b: Vec<$T> = Vec::new(); for x in xs { b.push(*x) } std::hint::black_box(&b); b.len() as i64', types='u8 i64 f64')
case(ARR, 'push_sized', 'xs:i64', """{
  mut b: array_builder<i64> := array_builder(xs.len())
  mut i := 0
  loop {
    if i >= xs.len() { break }
    b.push(xs[i])
    i = i + 1
  }
  a := b.build()
  return a.len()
}""", None, 'let mut b: Vec<i64> = Vec::with_capacity(xs.len()); for x in xs { b.push(*x) } std::hint::black_box(&b); b.len() as i64')
case(ARR, 'push_records', 'xs:i64', """{
  mut b: array_builder<Pair> := array_builder()
  mut i := 0
  loop {
    if i >= xs.len() { break }
    b.push(Pair { a: xs[i], b: i })
    i = i + 1
  }
  a := b.build()
  return a.len()
}""", None, 'let mut b: Vec<(i64, i64)> = Vec::new(); for (i, x) in xs.iter().enumerate() { b.push((*x, i as i64)) } std::hint::black_box(&b); b.len() as i64')

case(ARR, 'push_some', 'xs:i64', """{
  mut b: array_builder<i64> := array_builder()
  mut i := 0
  loop {
    if i >= xs.len() { break }
    if i % 4 != 3 { b.push(xs[i]) }
    i = i + 1
  }
  a := b.build()
  return a.len()
}""", None, 'let mut b: Vec<i64> = Vec::new(); for (i, x) in xs.iter().enumerate() { if i % 4 != 3 { b.push(*x) } } std::hint::black_box(&b); b.len() as i64')
case(ARR, 'push_records_in', 'xs:i64', """{
  return arena r {
    mut b: array_builder<Pair> := array_builder(r)
    mut i := 0
    loop {
      if i >= xs.len() { break }
      b.push(Pair { a: xs[i], b: i })
      i = i + 1
    }
    a := b.build()
    a.len()
  }
}""", None, 'let mut b: Vec<(i64, i64)> = Vec::new(); for (i, x) in xs.iter().enumerate() { b.push((*x, i as i64)) } std::hint::black_box(&b); b.len() as i64')

# ---- Memory --------------------------------------------------------------------------------------------

MEM = 'memory'
case(MEM, 'small_arrays', 'xs:i64', """{
  mut t := 0
  mut i := 0
  loop {
    if i + 4 > xs.len() { break }
    a := xs[i..i + 4].map(fn x { x + 1 }).to_array()
    t = t + a[0] + a[3]
    i = i + 4
  }
  return t
}""", None, 'let mut t = 0; let mut i = 0; while i + 4 <= xs.len() { let a: Vec<i64> = std::hint::black_box(xs[i..i + 4].iter().map(|x| x + 1).collect()); t += a[0] + a[3]; i += 4 } t', per=0.25)
case(MEM, 'arena_arrays', 'xs:i64', """{
  mut t := 0
  mut i := 0
  loop {
    if i + 4 > xs.len() { break }
    t = t + arena {
      a := xs[i..i + 4].map(fn x { x + 1 }).to_array()
      a[0] + a[3]
    }
    i = i + 4
  }
  return t
}""", None, 'let mut t = 0; let mut i = 0; while i + 4 <= xs.len() { let a: Vec<i64> = std::hint::black_box(xs[i..i + 4].iter().map(|x| x + 1).collect()); t += a[0] + a[3]; i += 4 } t', per=0.25)

# ---- In parallel ----------------------------------------------------------------------------------------

# `per` is not divided by the threads: cycles are those of all threads together, so look at time here.
PAR = 'par_map'
case(PAR, 'heavy', 'xs:i64', '= xs.par_map(rounds).sum()', None, 'xs.iter().map(|x| { let mut h = *x; for _ in 0..64 { h = mix(h) } h }).fold(0i64, |a, x| a.wrapping_add(x))', sizes=(16, 4000, 1000000))
case(PAR, 'light', 'xs:i64', '= xs.par_map(mix).sum()', None, 'xs.iter().map(|x| mix(*x)).fold(0i64, |a, x| a.wrapping_add(x))', sizes=(16, 4000, 1000000))
