# Byte searches and batched builder writes

`builder_write_str_int_str` and its two tests are gone since [plan 483](483-short-texts-in-the-program.md).

The common one-byte case pays the setup cost of a substring search on
short lines. In a separate path the MIR already batches two strings around
an integer, but a new builder can still grow once per piece. Measure both
through generated callers. Retain Plan13's existing engines for general
needles and Plan217's decimal writer.

## Implementation closure

| Boundary | Invariant and owner |
| --- | --- |
| Selection | Dispatch after the existing empty, length and null defenses. Use direct byte search in both directions, including contains. For two bytes below memmem 2.8.2’s 64-byte haystack cutoff, compare fixed-width windows without a rolling hash. Keep offset units, overlap, empty/absent sentinels, raw lengths, prepared plans and UTF-8 slicing contracts. Runtime str_search_simd_matches_scalar_oracle and str_predicates_match_byte_semantics, driver m5. |
| Lifetime | Both searches borrow for the call. Builder inputs may overlap each other but cannot borrow the storage under mutation (Plan210). Format once in a bounded stack array. Check the entire ordinary append before growth. Reserve once with the existing allocator and geometric growth rule. Copy initialized bytes only. Keep the existing sticky failure and piece-by-piece publication on bounded encoders. No new retained pointers or allocation class. |
| Control | Preserve the null receiver, empty pieces, a previously populated builder, sign and i64 extrema, exact and exceeded limits, finish, transfer and Drop. Runtime builder_write_str_int_str_reserves_whole_append, builder_write_str_int_str_matches_three_writes, builder_write_int_matches_format, bounded_stack_builder and stack_builder_header, driver builder_byte_views and text_builder_params. |
| Integration | Same A02/A27/A76 and effect classes. No new external entry, type, syntax or cache format. Branches, joins, loops, propagation, replacement, imports and generic callers retain their current evaluation order and ownership. The runtime archive is relinked. Check one-byte, multi-byte and mixed probes and measure exported name construction for several decimal widths. |

The related changes in Plans 294–296 share one generated-program
qualification run. This keeps the runtime archive, compiler and reference
programs identical for the comparisons. Each plan retains its own regression owners.

## Local comparison

Compare release runtime archives with 3980c45d on Apple M1, Rust 1.96.1
and LLVM 22. Reuse identical baseline-CPU Align objects across each pair.
Report median thread CPU ns per call over ten alternating runs after one
warmup. These probes measure the named operations only.

| Caller | Base | Candidate |
| --- | ---: | ---: |
| Last token via 24 single-byte reverse searches | 616.93 | 133.84 |
| Filename, one digit | 67.79 | 47.22 |
| Filename, three digits | 64.94 | 45.92 |
| Filename, eight digits | 97.72 | 49.34 |

For the first probe check the returned slice against a scalar delimiter
scan of source-line prefixes ending before a dot or open parenthesis.
For filenames use an empty builder, append input-, an integer and .wav,
then finish and release. Check bytes against formatted output. A 64-byte
reservation kept both archives within 43–46 ns. Two-byte reverse misses
in 8, 32 and 63 bytes cost 6.02 / 5.77, 26.02 / 21.36 and 66.82 / 40.44 ns.
At 64 bytes the general path cost 91.23 / 90.89 ns.

The existing bench/builder_decimal/main.c fixture uses exactly reserved
builders. Two ABBA passes with seven samples each showed under 1% change
in the five standalone signed and unsigned groups. Batched small and wide
writes cost 18.27 / 15.34 and 23.33 / 21.45 ns. Keeping separate four-
and twenty-byte local arrays in the shared formatter avoids a regression
observed with an out-of-line formatter returning a slice.
