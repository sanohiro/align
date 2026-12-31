# Lists of characters and ranges in pipelines

Found by the inspection of [plan 473](473-any-and-all-stop-early.md#review), from the group "pipelines" of the
[survey](468-survey-of-generated-code.md).

`text.bytes().where(fn c { c == 32 || c == 9 || c == 10 || c == 13 }).count()` had no vectors: `||` was lowered to a branch for
each comparison. LLVM removes such a branch only if one comparison is behind it, and makes a
[`switch`](https://github.com/llvm/llvm-project/blob/1ab49a973e210e97d61e5db6557180dcb92c3e98/llvm/lib/Transforms/Utils/SimplifyCFG.cpp#L5227-L5355)
out of comparisons of one value with several literals or short ranges. A loop with a `switch` gets
[no vectors](https://github.com/llvm/llvm-project/blob/1ab49a973e210e97d61e5db6557180dcb92c3e98/llvm/lib/Transforms/Vectorize/LoopVectorizationLegality.cpp#L1591)
on ARM64 and x86-64. C and Rust have the same loss. The library of Rust writes
[`|` and not `||`](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/core/src/num/mod.rs#L883-L885)
between the ranges of `is_ascii_alphanumeric`.

## Rule

`&&` and `||` evaluate both sides without a branch if all of this holds:

- **A pipeline calls the function** for each element, by name or as a lambda (`pipeline_functions`).
- **The value is wanted,** and not a branch on it. The condition of an `if`, through `!`, `&&` and `||`, keeps its branches.
- **Nobody can tell.** The right side has at most 16 nodes and only computes numbers out of literals, locals and fields of
  locals. A call, an index, a division and a text stay behind the branch. The language still says that the right side is
  evaluated only where it is needed.

Both limits are measured. For a function which a loop calls, `if is_json(text[i])`, the `switch` is the faster form: without
the first limit that loop took 1.85 times longer, and one which finds words 1.10 times. With the condition of an `if`
computed, `map(fn c { if c == 123 || … { 1 } else { 0 } })` took 17 times longer, because LLVM makes the `switch` out of the
computed form as well.

| Cell | Owner |
| --- | --- |
| Lists and ranges in a lambda, a named function and over a field have vectors; a loop keeps the `switch` | `a_list_of_characters_is_computed_where_a_pipeline_calls_it` |
| A right side which prints, divides or reads an array is evaluated only where the left does not decide; nested forms with `!` have the right value | `a_right_side_which_somebody_can_notice_is_left_out` |

## Measured

Apple M1, cycles for one element, least of ten runs in turns.

| Case | Elements | Before | After | C or Rust |
| --- | ---: | ---: | ---: | ---: |
| `where` and `count`, four characters | 100,000 | 1.75 | 0.78 | 2.00 |
| `where` and `count`, seven characters | 100,000 | 2.73 | 0.85 | 3.11 |
| `where` and `count`, seven characters | 100 | 2.89 | 0.98 | 3.25 |
| `any`, three short ranges and two values of `u8` | 4,000 | 2.67 | 0.18 | 2.01 |
| `any`, the same | 36 | 4.04 | 0.45 | 2.29 |
| `where` and `count`, three ranges of a field of a record | 4,000 | 1.16 | 1.07 | 1.07 |
| Unchanged: `map` with `if` over seven characters | 4,000 | 0.18 | 0.18 | 3.47 |
| Unchanged: loop with a function of seven characters | 100,000 | 2.28 | 2.32 | 2.41 |
| Unchanged: loop which finds words with a function | 100 | 2.81 | 2.81 | 2.09 |

The machine code of align-llm, align-media, align-voice and align-pipeline is the same to the byte: their pipelines have no
such predicate. A build of align-llm does the same work, 269.5 G instructions. Not measured: x86-64 and Linux.

## Left

- `count` over bytes takes 0.5 to 0.9 cycles, because every lane is widened to 64 bits at once. Sums of one byte in blocks
  of 255 would take less than 0.1. The same holds for `sum` of `i8` and `u8` into a wide type.
- A predicate of another module which is not inlined is compiled without knowing about the pipeline.
