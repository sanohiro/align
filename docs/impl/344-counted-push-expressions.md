# Counted fills with negated literals and shifted indices

The sampling verifier in align-voice writes `-1000.0` once per logit.
The prefix checkpoint smoke test in align-llm writes `at + 1` for each
token. Compare [Rust's single reservation](https://github.com/rust-lang/rust/blob/1.85.0/library/alloc/src/vec/mod.rs#L3430-L3450)
and [libc++ iota](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/libcxx/include/__numeric/iota.h#L20-L25).
Extend only the pushed value in [Plan 287](287-counted-array-builders.md).

## Implementation closure

| Boundary | Decision and owner |
| --- | --- |
| Recognition | After checked HIR, accept one negation of a same-type integer or float literal, or one i64 addition of the induction local and an i64 literal or by-value parameter in either order. Require all existing guard, count, capacity, step and identity checks. Leave copies, calls, division, nested expressions, aliases, exits, joins and error paths on their existing routes. Extend `m12_array_builder::counted_builder_precision_and_storage` with direct and fallback cases. |
| Execution | Use ordinary expression lowering after the test, including typed negative zero, signed minima and wrapping addition. The pushed expression never affects the index or count. Preserve checked allocation, the negative limit and explicit capacity distinction, one initialized element per iteration and the owned return bit. No changes to movement, source nulling, cleanup, generics, interface, ABI or validation. Check replacement and raw values in `counted_builder_whole_units_and_cache`. |
| Measurement | Compare optimized call sites and object text, then verify length, bytes and cleanup against an independent oracle and time repeated calls with the same runtime. Keep non-unit stride, negated index and multiplication as controls. |

## Local comparison

Compile each consumer function alone for object size and with related
factories for timing. Use baseline arm64 macOS release objects without
runtime LTO. Both versions share one runtime. Check every element
against native expected bits before timing. Time the call, endpoint,
ownership and length checks and release in 12 alternating pairs.

| Factory | Count | Median thread CPU before | After | Isolated text before → after |
| --- | ---: | ---: | ---: | ---: |
| `logits` | 3,072 | 6,625 ns | 212 ns | 148 → 96 B |
| `ids` | 8,192 | 17,726 ns | 1,049 ns | 160 → 208 B |

Both improved in all 12 pairs. LLVM selected a pattern fill for the
negative float and vector stores for the sequence. Control objects were
byte-identical. The eight negation kernels and two sequence kernels
lost all 30 builder call sites. Checks covered both signs of the
offset, all lengths from 8,192 to 8,703 for the sequences, signed
minima at four widths and negative zero at both float widths.
