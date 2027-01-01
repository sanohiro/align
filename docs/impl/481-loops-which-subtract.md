# Loops which subtract

A wrong result, found while the reviews of [plan 477](477-where-before-other-stages.md#review) were fixed: one of 900 random pipelines
gave another sum than the compiler before [plan 480](480-lanes-of-counts-and-sums.md), and than C.

```align
loop {
  if i >= xs.len() { break }
  last = (last ^ xs[i]) * 31
  total = total - xs[i]
  i = i + 1
}
```

With 64 numbers whose sum is 2,609 `total` was -69. A pipeline alone could do it too: over records of an `i8` and an `i64`,
`rows.where(fn r { r.a < 127 }).map(fn r { r.a as i64 * r.b }).reduce(1, fn sum, y { 0 - y + sum })` was wrong for 296 of the lengths
from 0 to 299, also before plan 480.

## Cause

LLVM unrolls such a loop four times and gives each copy a total of its own, so that they do not wait for each other. Behind the loop
it joins them with the operation of the loop. For a subtraction that is wrong: each of them holds a negative sum already.
[Up to LLVM 22](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Transforms/Utils/LoopUnroll.cpp#L1259-L1265) the pass
names the reductions which it cannot split, and subtraction, a kind of its own since LLVM 22, is missing there.
[LLVM 23](https://github.com/llvm/llvm-project/commit/cc1dd6bb25d0) names those which it can. The branch of LLVM 22 did not get that.

It happens only

- with the tuning for a processor of Apple, which is the default of `alignc` on macOS and that of clang and rustc there,
- in an innermost loop of one block and a size of at most twelve, whose number of rounds is even or not known, and
- if the vectorizer has not split the total itself, which it does correctly. Something else in the loop has to stop it, like `last`
  above. Or its result is small enough to be unrolled once more, which is what plan 480 led to.

clang 22 makes the same mistake in C, and rustc 1.96, which has LLVM 22, in Rust. Align has LLVM 22 since `c19aca36`, 2026-07-12.

## Fix

Programs do not need it any more: [plan 490](490-llvm-23.md) moved them to LLVM 23, and `keep_one_total` is gone. The option stays for `alignc`, the
runtime and the bodies which are put into programs, as long as rustc has LLVM 22 or older.

`-unroll-add-parallel-reductions=false`: no loop gets more than one total from this pass.

| Where | How |
| --- | --- |
| Programs, until plan 490 | `keep_one_total` in `align_codegen_llvm`, with the first target machine of the process, which every pipeline needs |
| `alignc` and the runtime | `.cargo/config.toml`; `RUSTFLAGS` of the release, since that variable replaces the list |
| The bodies which are put into programs | `align_driver/build.rs` |

Owners: `a_loop_which_subtracts_gives_the_difference`, with the loop above and a pipeline of plan 480, and the same program with
`--thin-lto`, `--pgo-instrument` and `--pgo-use` in `every_pipeline_gives_the_difference`.

The random pipelines had been compared with an older `alignc`, which made the same mistake. 4,300 of them now give what the same
compiler's code gives without any optimization, `llc -O0` over the output of `emit-llvm`. That is the comparison to use.

One of the 570 functions of `bench/areas` has other machine code now, and is as fast. In the runtime it is one of 5,607, which adds up
512 numbers, so the runtime gave no wrong result for this reason; those of the releases were not looked at. The option can go when
rustc has LLVM 23.

## Review

One inspection of the commit `0c193e4b`: three findings, all valid.

| Finding | Fix |
| --- | --- |
| `--thin-lto`, `--pgo-instrument` and `--pgo-use` have pipelines of their own, which did not get the option: still -69 | The first target machine gives it, not one of the pipelines |
| `bench/par_map/run.sh` builds the runtime with `RUSTFLAGS` of its own | They have the option |
| A comment said that an option can be given only once | It can be given again |
