# Random numbers in the program

Candidate 7 of the [survey of the libraries](500-survey-of-the-libraries.md). `r.next()` is fourteen instructions, and each was a call. The noise of
align-media takes two for each try of a pair, 8 % of its time by samples. The call itself cost more than the samples of the function say: the state went to
memory and back, and so did what the loop had in registers.

## Rule

| Part | Rule |
| --- | --- |
| `r.next()` | `gen_random_next` writes one step of xoshiro256++ where it is called. The sequence of a seed is the same |
| The state | 32 bytes in the slot of the variable, as before. `range`, `shuffle`, `sample` and the seeds are calls which use the same bytes |
| `align_rt_rng_next` | Removed from the runtime |

## Measurements

Apple M1.

| | Before | After |
| --- | ---: | ---: |
| A sum of 200,000,000 numbers, cycles for each | 10.4 | 4.2 |
| Noise of align-media, 100 times, millions of cycles | 378 | 311 |
| The same, millions of instructions | 959 | 821 |

The noise takes 18 % fewer cycles, twice the estimate. The other programs do not change.

## What others do

The step is that of the [authors](https://prng.di.unimi.it/xoshiro256plusplus.c). The
[`rand` crate](https://github.com/rust-random/rand/blob/80a2baf83e45ff921fa21bb882a024fcf297d9fc/src/rngs/xoshiro256plusplus.rs) has the same generator with `#[inline]` on `next_u64`, so Rust
programs have it in their loops as well.

## Owners

| Rule | Owner |
| --- | --- |
| The step of the program and that of the runtime advance one state in the same way, for 100 turns of `next` and `range` beside a model | `next_and_range_take_turns` in `m10_rand` of the driver |
| The first numbers of a seed | `seed_with_is_deterministic_and_pinned` there, and `seed_with_is_deterministic_and_advances` in the runtime |

## Left

`range` stays a call. It divides in rare cases and ends the program for an empty range, and no consumer calls it in a loop which was measured.
