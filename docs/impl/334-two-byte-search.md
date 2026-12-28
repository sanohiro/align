# Two-byte searches on ordinary text

`align-llm/src/repo_index.align` checks lines for `//`, and its patch
and tokenizer code searches for markers such as `@@` and `<|`.
`align-voice/src/util.align` also searches for `//`. Compare
[Plan 293](293-text-runtime.md) with the
[memchr packed-pair search](https://github.com/BurntSushi/memchr/blob/a61ac1a3638e8b6bdc42226ad38431e626a02c72/src/arch/generic/packedpair.rs#L223-L250).
Both positions of a two-byte needle completely determine each match.

## Implementation closure

| Boundary | Strategy and owner |
| --- | --- |
| Inputs | Preserve the existing native length, empty and null guards and match on the normalized byte slices. Keep byte offsets, overlapping matches, embedded NUL, non-ASCII and absent sentinels. One byte, longer needles and prepared finders remain controls. |
| Forward | Try the pinned memchr `Pair::with_indices(needle, 0, 1)` and safe baseline SSE2 or NEON finder. Require successful construction and its minimum haystack length. No new target requirements. Compare short-only dispatch with all eligible lengths. |
| Either direction | Try safe fixed-width word comparisons at adjacent offsets, little-endian byte lanes and exact zero-byte masks. Scan only complete windows of nine bytes for eight possible starts. Recheck a bounded overlapping tail if needed. Reverse visits the largest offsets first. Preserve scalar or existing library handling outside the measured domain. |
| Lifetime and effects | No new unsafe operations, allocation, retention, alias assumptions, ABI effects or dispatch state. Borrow for the call. No new control exits, moves, nulling, replacement, Drop, generic, interface or per-unit decisions. |
| Acceptance | Extend `str_search_simd_matches_scalar_oracle` for repeated, boundary and overlapping pairs. Run `str_predicates_match_byte_semantics`, prepared-finder controls and driver `m5`. Compare linked release archives against a separate naive oracle across alignments and lengths, then time misses, first and last hits, short and long inputs. Inspect generated code and size. |

## Local comparison

Keep the baseline packed-pair path for forward searches. On x86_64
leave 64-byte and longer inputs with the existing memmem dispatcher
so it can use wider vectors. On arm64 the linked finder contains two
NEON `cmeq.16b` comparisons. Check the starting pair first. Without
that check the median hit at zero on 17–63 bytes cost about 1 ns more.
Reject forward word comparison on long inputs. It took over four times
as long on an 8 KiB miss. For reverse search use a last-pair check and
the exact word mask from nine bytes up.

Two Apple Silicon release archives agreed with a naive byte oracle
on 603,801 views for all three calls. In 21 alternating pairs after
three warmups, median paired thread CPU time for a two-byte miss on
17–63 byte inputs fell by 76% for find and contains and 75% for rfind
(median across fixtures). A 63-byte marker miss went from 31.14 to
5.50 ns forward and 39.48 to 9.45 ns backward. None of the 234 cells
slowed by both 0.5 ns and 5%. Linked probe `__text` grew by 528 bytes.

A separate replay issued one first `//` search per nonempty line after
trimming trailing ASCII whitespace across 93,017 lines of local
`align-llm/src` Align files. There were 89,492 misses. Over 31 alternating
pairs the median sweep fell from 2.070 to 1.026 ms. This excludes file
I/O and the rest of the indexer. Only Apple Silicon was timed.
