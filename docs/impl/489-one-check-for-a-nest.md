# One check for a nest of loops

Candidate 5 of the [survey](468-survey-of-generated-code.md#5-checked-reads-in-nests-of-loops). `loop_facts` proves the places `a * i + b` of one
innermost loop. `x[(i + k - 4).max(0).min(n - 1)]`, `a[r * columns + c]`, `counts[byte]` and everything in an outer loop kept a check in each
round, and a check keeps LLVM from vectors, from moving reads out of the loop and from unrolling.

Now one test in front of a loop, or of a nest of loops, asks for all places in it. If it holds, a copy without checks runs.

## Rule

1. `nests.rs` asks of a place only between which two values it is, whatever the rounds are. A value of a slot is not below what is written to it
   and not above, as far as the comparisons on the way allow. Clamps, `min`, `max`, `&`, `%`, `/`, shifts, `if` and the type of a byte have limits of
   their own.
2. Both values are computed in front of the loop from what the loop does not change. The test there is that the lower one is not negative and the
   upper one below the length. So it is asked once, and each length once.
3. If it does not hold, the loop runs as it was. A wrong place is found in its round, after the output of the rounds before, with the same message.
4. The arithmetic in front cannot wrap: the test also asks that each value is small enough, 2^46, or 2^30 and less for products. What the loop
   computes with `+` and `*` wraps as the language says, so a sum is taken apart only where its parts cannot reach 2^63.
5. A nest is copied as a whole, from the outermost loop inwards, if it has at most `LOOP_FACTS_VERSION_BUDGET` (256) statements. The loops of the
   slow copy are not copied once more. What no nest takes is left to the older pass, whose proofs are finer: it knows each round.
6. A check which can never fail, as `xs[i]` behind `if i >= xs.len() { break }`, is dropped without a copy. Such a loop was copied before.
   That is decided first and done last, because its branch tells the other proofs something.
7. This pass copies no loop in which every check stands beside a call in each round, because such a check takes next to nothing. A function of a few
   steps which LLVM inlines does not count as a call. A loop which counts and has a second way out is left to the older pass, from which LLVM
   learns how far it may read.
8. `a || b` and `a && b` in a condition jump where the whole condition does (`short_circuit.rs`). Lowering kept the result in a slot, and nothing
   said behind it that `a` was false.

`explain-opt` prints three more decisions: `loop versioned as a whole N/256`, `loop versioned with the one around it` and `loop needs no checks`.

## What others do

- CoreCLR [clones a loop](https://github.com/dotnet/runtime/blob/49534a399bb279ffaf296859f7594e669f1c66ec/src/coreclr/jit/loopcloning.h#L12-L50) for the
  places `i` of a counted loop, with the same two copies, up to a [limit of its size](https://github.com/dotnet/runtime/blob/49534a399bb279ffaf296859f7594e669f1c66ec/src/coreclr/jit/loopcloning.cpp#L2974-L3005).
- HotSpot [puts `scale * iv + offset`](https://github.com/openjdk/jdk/blob/5de451f7486616f60b82f122e299e2aebc1ffbdf/src/hotspot/share/opto/loopPredicate.cpp#L582-L600)
  in front of the loop and deoptimizes if it does not hold. There is no slow copy, but there is an interpreter.
- Go [keeps limits of each value](https://github.com/golang/go/blob/371ba8d4f3f1af045923d00f53984f48568b7818/src/cmd/compile/internal/ssa/prove.go) and drops
  what they prove. It copies nothing.

None of them asks in front for a clamped place or for more than one loop. C does not check.

## Closure

| Cell | Owner |
| --- | --- |
| Which loops are copied, as a whole, by themselves, or not at all; each value is made before it is used | `nest_tests::decisions_of_loops` |
| Results, output before the trap and its message, at the limits and one behind them, against a model in Rust | `nest_checks.rs` |
| The older pass and its counted loops | `loop_facts.rs`, `loop_facts` of `align_mir` |
| Values which a call may write, arrays made of elements, borrowed elements | `loop_facts.rs`, `fixed_scalar_borrows.rs`, `move_record_slices.rs` |
| Conditions of `&&` and `\|\|` | `short_circuit.rs`, `loop_expr.rs` |
| Vectors, and a guard per byte read | `vectorize_shapes.rs`, `byte_access_guards.rs`, `bytes_ops.rs` |

Programs made at random, with nests of up to three loops, were run with both compilers, 380 rounds: no output differed. One of the first rounds
found a value made in one loop and used in front of a later one, while both were copied. Three wrong rules were tried. One was found by the
tests, two got a case of their own: a place which is changed between the comparison and the read, and a limit which is one too far.

## Measured

Apple M1, cycles for one round, with 4,000 elements unless the name says another number:

| | Before | Now | C |
| --- | ---: | ---: | ---: |
| A blur with places by `max(0).min(n - 1)` | 17.7 | 8.8 | 8.1 |
| Reversing 16 elements | 1.24 | 0.64 | 0.64 |
| The sum with both neighbours, 16 elements | 1.94 | 1.14 | 1.51 |
| A matrix by a vector, 1,024 | 2.11 | 1.08 | 1.27 |
| Counting bytes into 256 places | 1.15 | 0.90 | 0.90 |
| The sums of rows | 0.49 | 0.46 | 0.19 |

| Real program | Instructions | Cycles |
| --- | ---: | ---: |
| align-media, normalizing | -26.9 % | -9.4 % |
| align-media, PNG | -15.7 % | -2.1 % |
| align-media, finishing | -14.5 % | -10.7 % |
| align-llm, sampler | -12.3 % | -11.1 % |
| align-voice, sampling | -9.9 % | -5.7 % |
| align-media, guides | -8.1 % | -15.7 % |

The others are the same within 1 %, tokenizing takes 1 to 2 % fewer cycles. All give the same output.

In align-llm 241 loops need no checks, 195 are copied as a whole and 58 by the older pass. Its machine code is 0.8 % larger, and its build takes
1.8 % more instructions in the passes of LLVM, in the same time: 10.0 s from nothing, 1.8 s after one changed body. Since plan 469 a build takes
11 % fewer instructions.

## Tried and left

- A budget of 512 statements. Loops of 311 to 364 statements in align-llm cost the strength reduction of LLVM 1.1 G instructions and gained nothing.
- The slow copy marked as rare. No program became faster, the build not shorter, and `media_to_bytes` took 24 % more cycles, because its loop was
  placed elsewhere.
- A limit by statements for each check which is saved. It left out loops with few checks which then had vectors.

## Left

- The sums of rows, and sums of vectors: LLVM 22 may not use more than one total ([plan 481](481-loops-which-subtract.md)).
- `xs[at[i]]` cannot be known in front.
- The older pass still copies loops with a call in each round, where a check costs little.
- Checks outside of loops which can never fail stay in MIR. LLVM finds most of them.
