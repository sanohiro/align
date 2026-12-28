# ASCII delimiter search

[Plan 260](260-string-find-any.md) admits a borrowed Unicode scalar set.
The [.NET ASCII searcher](https://github.com/dotnet/runtime/blob/v10.0.0/src/libraries/System.Private.CoreLib/src/System/SearchValues/IndexOfAnyAsciiSearcher.cs#L1143-L1166)
selects a byte by the low nibble and a bit by the high nibble.
Apply the layout on little-endian AArch64 for inputs of at least 32
bytes with four to twelve ASCII delimiter bytes. To keep early hits
cheap, compare an initial ASCII scalar with up to twelve delimiter
bytes using two in-bounds four- or eight-byte loads. Overlap and duplicate
matches preserve the presence test. Keep shorter prefixes scalar.

## Implementation closure

| Boundary | Invariant and verification |
| --- | --- |
| Dispatch | Retain native admission, empty handling, the first-scalar probe, one to three byte search, larger sets and complete Unicode matching. Restrict NEON to little-endian AArch64 and complete blocks. Keep short scans scalar. A final vector may overlap only rejected bytes and ends at the input boundary. Compare with a scalar Unicode oracle across lengths, offsets and lane boundaries in the runtime str_find_any owners. |
| Membership | OR duplicates into a local 16-byte table. Select no bit for bytes above 127. Return the earliest matching byte within the input or -1 as in [Plan 292](292-search-result-facts.md). Include NUL, shared nibbles, mixed UTF-8, duplicate delimiters, multiple hits and misses. |
| Ownership and integration | No heap scratch, retained pointers, input writes or new ISA dispatch state. Overlapping views remain valid. No typing, construction, transfer, replacement, cleanup, propagation, branch, loop, generic, cache schema or ABI changes. Existing runtime native boundary and allocation tests plus the str_find_any driver exercise whole and per-unit use. |

Compare the same native calls in alternating batches including table setup,
short strings, early hits, late hits and misses. Inspect linked code size.

## Local comparison

Apple M1, Rust 1.96.1 release static runtime against `08094e85`. Call
the native entry on an input at offset three filled with `x` or repeated
`ñ`. Use the first 4, 8 or 12 bytes of the delimiter sequence
`:/.,\n \t\r\0;()`. For hits substitute the last delimiter at the given
byte. Check answers against a scalar search. Median thread CPU time over
16 alternating pairs after two warmups, including table setup.

| Input | Before (ns) | After (ns) |
| --- | ---: | ---: |
| 4 delimiters, 31 bytes, miss | 18.66 | 17.95 |
| 4 delimiters, 32 bytes, miss | 19.10 | 10.36 |
| 4 delimiters, 4096 bytes, first hit at 0 | 4.42 | 3.01 |
| Same, first hit at 1 | 8.63 | 9.72 |
| Same, first hit at 4095 | 1436.84 | 172.89 |
| Same, miss | 1418.74 | 163.84 |
| Same, UTF-8 miss | 1427.88 | 165.63 |
| 8 delimiters, 4096 bytes, miss | 1430.62 | 165.35 |
| 12 delimiters, 4096 bytes, miss | 1427.98 | 167.33 |

The second-byte hit still pays for table setup. An isolated search
probe added 420 bytes of text. The full static probe linked with dead
stripping had 176 fewer bytes of text, including unrelated layout effects.
No speed or size guarantee follows for other builds.
