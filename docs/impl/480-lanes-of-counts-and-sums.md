# Lanes of counts and sums

Candidate 18 of the [survey](468-survey-of-generated-code.md#18-narrow-counters).

`xs.where(p).count()` over bytes added 64 bits for each element, and a vector of 16 bytes holds two of these. So every vector of
bytes was widened to eight. C and Rust get the same code. The sum of small numbers as `i64` is the same work.

## Rule

- **64 elements are counted or added up in lanes as wide as the elements,** and that is added to the result. What is left behind
  the last block is less than one, and fits into such lanes too. There are two loops, and both have vectors.
- **The lanes must hold 64 times the least and the largest number which one element adds.** An element of `count` adds one at most.
  What `sum` adds is known from the types: a number which was cast from a narrower type is one of that type, and `+`, `-`, `*`, an
  `if` with two values and a literal follow from that. Later stages follow from earlier ones. Everything else is any number of its type.
- The first of 8, 16 and 32 bits is taken which is as wide as the widest number read from an element, and holds the sum. If that is not
  narrower than the result, the loop is as it was.
- **`reduce(start, fn a, x { a + … })` is a sum.** What the callable adds to nothing is added up in the lanes.
- Only where the loop has no branches: every callable computes numbers and nobody can tell when it is called
  ([plan 473](473-any-and-all-stop-early.md), [plan 477](477-where-before-other-stages.md)).
- Not for an array of records. Their numbers do not lie side by side, and collecting them is most of the work. Columns of an `soa`
  have lanes.

| Elements | Added | Lanes |
| --- | --- | --- |
| `u8`, `i8` | one, for `count` | 8 bits |
| `i32`, `f32` | one, for `count` | 32 bits |
| `u8`, `i8` | `x as i64`, `(x as i64) * 3 - 7` | 16 bits |
| `u8`, `i8` | `(v.0 as i64) * (v.1 as i64)` | 32 bits |
| `i16`, `u16` | `x as i64`, `(x as i64) * 3` | 32 bits |
| `i16` | `(x as i64) * (x as i64)` | None: 64 of them need 37 bits |
| `i64`, `f64`, `i32` | one, or `x as i64` | None |

What wraps in the type of the result cannot be told from what does not: an element adds the same number modulo `2^64` in both, and so
do 64 of them.

| Cell | Owner |
| --- | --- |
| The lanes for each kind of element, the least and largest which fit and those which do not, chains of stages, `reduce`, callables which may stop the program, texts | `a_block_fits_into_its_lanes` |
| Every length up to 200, with all elements the least or the largest number of their type | `counts_and_sums_in_lanes_are_those_of_a_loop` |
| The vectors have those lanes | `a_block_is_counted_in_lanes_as_wide_as_its_elements` |

1,800 random pipelines over one to three stages gave what the version before gave, with eight kinds of input and lengths up to 500.

## Measured

Apple M1 with other work beside it, cycles for one element, least of 25 runs, `bench/areas`. C is `clang -O2` for this processor, which
has an instruction for the sum of products of bytes. The programs are for every ARM64 processor.

| Case | Elements | Before | After | C |
| --- | ---: | ---: | ---: | ---: |
| `where(x > k).count()`, `u8` | 16 | 0.83 | 0.64 | 0.83 |
| | 4,000 | 0.494 | 0.041 | 0.494 |
| the same, `i16` | 4,000 | 0.475 | 0.083 | 0.475 |
| the same, `i32`, `f32` | 16 | 0.83 | 0.64 | 0.83 |
| | 4,000 | 0.443 | 0.146 | 0.443 |
| White space of a text | 100 | 0.88 | 0.24 | 2.22 |
| | 100,000 | 0.777 | 0.118 | 2.002 |
| Signs of JSON in a text | 100,000 | 0.854 | 0.180 | 3.108 |
| `map(x as i64).sum()`, `u8` | 4,000 | 0.193 | 0.037 | 0.058 |
| the same, `i16` | 16 | 0.83 | 0.89 | 0.58 |
| | 4,000 | 0.193 | 0.068 | 0.258 |
| `map((x as i64) * 3 - 7).sum()`, `i8` | 16 | 1.13 | 0.64 | 1.12 |
| | 4,000 | 0.913 | 0.045 | 0.914 |
| the same, `i16` | 4,000 | 0.914 | 0.104 | 0.914 |
| `where(x > 5).reduce(0, a + x as i64)`, `u8` | 4,000 | 0.225 | 0.068 | 0.080 |
| Products of pairs of `u8` | 4,000 | 0.255 | 0.099 | 0.374 |
| Products of pairs of `i8` | 4,000 | 0.224 | 0.099 | 0.062 |

- 300 random pipelines: with 100 elements 0.86 of the time in the mean, with 40 0.89, with 16 0.96, with 5 1.02.
- A few elements pay up to 6 cycles for the second loop: five of `u8` 8 to 14.
- A predicate which cannot be computed in fewer than 64 bits gains nothing and pays up to 22 %, as `(x as i64) * k > 1000` with a `k`
  from outside. One with a product of two numbers of 64 bits, made from `u32`, had no vectors before and after, and pays 45 %.
- An array of records with lanes was tried: a sum of one field 1.3 to 3.0 cycles with five elements, 0.42 to 0.43 with 2,000.

No program of the consumers has such a loop on its way: outputs, sizes and cycles of the real programs are the same, and so is the
time of a build. Not measured: x86-64 and Linux. The code for x86-64 was looked at: it adds up bytes with `psadbw`.

## Review

One inspection of the commit `517c150a`: two findings, both valid. About 10,000 random pipelines gave what loops over the same
callables give without optimization.

| Finding | Fix |
| --- | --- |
| A `return` inside of the value of a callable gives something else than the value, and was cut to the lane: `xs.map(fn x { (if x > 3 { return 1000000 } else { x }) as i64 + 1 }).sum()` was -31607 in place of 2000009 | Such a callable has no `Number`, and does not only add up |
| "Pays up to 14 %" | 22 % |

## Sources

- [bytecount](https://github.com/llogiq/bytecount/blob/f06647f90a45ab302d9423dbe85019d595abf8c2/src/simd/aarch64.rs#L42-L80) counts
  a byte in four vectors of bytes and adds them up after 255 rounds.
- ClickHouse [counts the bytes of a filter in blocks of 64](https://github.com/ClickHouse/ClickHouse/blob/d14c03aebdd69f692978c47073a612d0ec0b5baf/src/Columns/ColumnsCommon.cpp#L26-L51).

## Rejected

Measured in C, for the same processor floor:

| Trial | Why |
| --- | --- |
| One loop over blocks of at most 192 elements, which has the last ones too | Less code, but LLVM unrolls it less: `i32` 0.23 cycles in place of 0.13, sums of `i16` 0.11 in place of 0.06 |
| The rest behind the blocks as before, with 64 bits | 100 bytes 0.33 cycles in place of 0.17 |
| Blocks of 128 | As fast with many elements, and slower with 100, of which more are left |
| Lanes of a byte for `count` over `i32` | 0.72 cycles as with 32 bits if a float of 64 bits is compared, and never faster |
