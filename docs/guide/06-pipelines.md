# Pipelines: the data-processing core

> 🌐 **English** · [Japanese](./ja/06-pipelines.md)

Pipelines describe a transformation over a collection, stage by stage. The compiler fuses supported stages into a loop without intermediate arrays; vectorization depends on the operations, target and profile. Use `loop` for sequential control, as in chapter [02](02-language-basics.md).

## The shape

```align
total := prices.map(with_tax).where(in_stock).sum()
```

Read left to right: transform each price, keep the values that pass the predicate, and add them. `map`, `where`, and `sum` fuse into one loop, passing each value straight to the next operation. **No intermediate arrays are created.**

A pipeline ends with a reduction (`sum`, `count`, `reduce`, …) or materialization (`to_array`, `map_into`). An unfinished `xs.map(f)` is a compile error; pipeline stages cannot be stored or passed as lazy values.

> **Cost:** A fused reduction is O(n) and allocates no intermediate collection. `to_array` makes at most one result allocation (sized to the source upper bound when filtering); `map_into` writes caller-provided storage and allocates nothing.

## Transform stages

```align
xs.map(f)          // transform each element
xs.where(p)        // keep elements where p holds
xs.where(.active)  // field shorthand: keep rows whose bool field is true
xs.price           // field projection: array<Item> → the price of each
xs.scan(0, add)    // running accumulation — a stage, not a terminal
```

Functions passed to stages are named functions or inline lambdas — `fn x { x * 2 }`, with the parameter before the brace. Lambdas can also capture surrounding values; chapter [10](10-closures-and-parallelism.md) covers their lifetime and effect rules.

## Multiple sources with `zip`

Use `zip` when one output element depends on the same index of two or more arrays/slices:

```align
fn combine(a: slice<f32>, b: slice<f32>, c: slice<f32>, out dst: slice<f32>) {
    zip(a, b, c)
        .map(fn v { v.0 + v.1 * v.2 })
        .map_into(dst)
}
```

`zip` is a lazy pipeline head, not an array of tuples. All sources must have equal length (checked
before iteration), and each `v` is an ephemeral SSA tuple for one increasing index. The first
version accepts two or more Copy primitive-scalar arrays/slices. Sources may alias one another;
`map_into` still requires its destination to be disjoint from every source.

## Reduction terminals

```align
xs.sum()                              // add everything
xs.count()                            // how many survived the stages
xs.min()   /  xs.max()                // extrema
xs.any(p)  /  xs.all(p)               // bool: does any / do all satisfy p
xs.reduce(init, f)                    // the general fold — init FIRST, then fn acc, x
```

```align
fn main() -> i32 {
    xs := [1, 2, 3, 4]
    print(xs.reduce(1, fn acc, x { acc * x }))       // 24 — product
    print(xs.scan(0, fn acc, x { acc + x }).max())   // 10 — max prefix sum
    print(xs.map(fn x { x * x }).sum())              // 30
    return 0
}
```

Floating `min()` and `max()` use the scalar methods' NaN and signed-zero rules: a NaN propagates, `min` selects `-0.0` from a mixed-zero pair, and `max` selects `+0.0`. They are not “skip NaNs” reducers. Filter unwanted values explicitly, and decide separately how an empty result should be handled.

## Reordering and splitting

```align
fn main() -> i32 {
    xs := [10, 21, 32, 3]
    sorted := xs.sort_by_key(fn x { -x })            // descending: negate the key
    print(sorted[0])                                 // 32
    compared := xs.sort_by(fn a, b { a > b })
    print(compared[0])                               // 32

    (evens, odds) := [1, 2, 3, 4, 5].partition(fn x { x % 2 == 0 })
    print(evens.count())                             // 2
    print(odds.sum())                                // 9
    return 0
}
```

`sort()` sorts ascending; `sort_by_key(f)` sorts by a computed key; `sort_by(cmp)` uses an explicit `(a, b) -> bool` comparison meaning a precedes b. `partition(p)` splits one pass into two owned arrays: satisfying, then rest.

`sort` accepts scalar Copy Ord elements; a `sort_by_key` key must be an
orderable scalar: an int, float, `char`, `str` or owned `string`.

`sort_by_key` and `sort_by` accept integers, floats, bools, characters, borrowed strings and
independent Copy records without explicit `align(N)`. Such records contain only
independent data through existing nested records, fixed arrays, tuples and
Option/Result/sum fields; no view, callable, pointer, resource or Move field is
allowed, even in an inactive variant or zero-length array. Existing field and
collection formation restrictions apply. For example, a numeric span record
can use text captured by the key function or comparator without storing a text
view in the record. Key-only captures are not retained by the result.
Its comparator uses existing Copy captures and may be Impure in sequential code. Supply a strict weak order
for stable sorted results. An inconsistent terminating comparator still preserves every input
element. Comparator-only captures are not retained by the result; borrowed source text is.
Comparisons follow the fixed insertion/merge procedure in [plan208](../impl/208-comparator-sorting.md),
with no calls on empty/singleton input and no adaptive probes. For `sort_by`, merge scratch
is allocated only above 32 elements, after insertion. Where nobody can tell the calls, a faster
[procedure](../impl/482-sort-by-without-merges.md) with the same result may take its place, and
`xs.sort_by(fn a, b { a < b })` is `xs.sort()`.

> **Cost:** All three sorts are stable under their ordering contract, have O(n log n) worst-case time, and materialize an owned result. Additional working storage is O(n) in the worst case. `sort_by_key` evaluates its key function exactly once per element, in input order. For `sort_by`, O(n log n) bounds comparison count; callback work is additional. Its observable call procedure is fixed; direct/key internal strategy may change while preserving their guarantees.

## Chunking

`chunks(n)` yields consecutive windows as slices (the last may be shorter) — the batch-processing shape:

```align
fn per_chunk(xs: slice<i64>) -> i64 = xs.sum()

fn main() -> i32 {
    xs := [1, 2, 3, 4, 5]
    sums := xs.chunks(2).map(per_chunk).to_array()   // [3, 7, 5]
    print(sums.sum())                                // 15
    return 0
}
```

## Materializing: `to_array` and `map_into`

A reduction can avoid allocating a result collection. Use an explicit materialization when you need to retain the transformed elements:

```align
big := xs.map(fn x { x * 10 }).where(fn x { x > 20 }).to_array()   // owned array<i64>
```

And when the destination already exists, write into it — zero allocation, and the compiler proves source and destination don't alias:

```align
fn dbl(x: i64) -> i64 = x * 2

fn scale(src: slice<i64>, out dst: slice<i64>) {
    src.map(dbl).map_into(dst)      // lengths must match; checked
}

fn main() -> i32 {
    xs := [1, 2, 3, 4]
    mut ys := [0, 0, 0, 0]
    mut d: slice<i64> := ys
    scale(xs, d)
    print(ys.sum())                 // 20
    return 0
}
```

Note the `out` marker on the parameter: a function that writes through a slice says so in its signature. Nothing hidden, including mutation.

## A worked example

Summing the after-tax price of in-stock items, over an array of structs:

```align
Item { price: f64, active: bool }

fn with_tax(p: f64) -> f64 = p * 1.08

fn main() -> i32 {
    items := [
        Item { price: 100.0, active: true },
        Item { price: 50.0,  active: false },
        Item { price: 200.0, active: true },
    ]
    total := items.where(.active).price.map(with_tax).sum()
    print(total)                    // 324.0
    return 0
}
```

In the fused loop, `where(.active)` selects the rows, `.price` reads each selected price, `with_tax` transforms it, and `sum` accumulates the result. Use `alignc emit-llvm` to inspect the loop and check whether it vectorizes for your target and optimization profile.

The diagram compares two alternative endings for this example. The numbers at `.price` and `map` are values passed along inside the loop. Only the `to_array()` route stores them in a result array, here named `taxed`; `taxed.sum()` then scans that array separately.

```mermaid
flowchart TD
    input["items: 3 rows"] --> keep["where(.active): keep the first and third rows"]
    keep --> price[".price: 100.0, 200.0"]
    price --> tax["map(with_tax): 108.0, 216.0"]
    tax --> direct["sum(): 324.0<br/>One pass; no intermediate array"]
    tax --> stored["to_array(): taxed = [108.0, 216.0]<br/>One pass to build the result array"]
    stored --> later["taxed.sum(): 324.0<br/>A second pass over the 2 stored elements"]
```

## Why fusion helps

Processing a collection in separate stages can mean repeated memory scans and intermediate allocations. Fusion combines those stages into one loop and removes the intermediate collections. A loop with known bounds and no aliasing also gives LLVM useful information for vectorization. Use `emit-llvm` to inspect the generated code.

## When to use `loop` or `group_by`

Use `loop` when each iteration determines whether to continue, as in reading a stream to EOF, retrying with backoff, or driving a state machine (chapter [02](02-language-basics.md)). Use `group_by` for grouped aggregation (chapter [11](11-data-oriented.md)). Before writing an indexed traversal inside `loop`, check whether a pipeline expresses the transformation.
