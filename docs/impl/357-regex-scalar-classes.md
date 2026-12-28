# Single-scalar regex predicates

The Qwen tokenizer tests letter, mark, number and whitespace classes
on individual scalars. [Plan 341](341-regex-ascii-classes.md) covers
one-byte inputs. Compare sorted range endpoints with a page index
and bitmap leaves inspired by [unicode-ident](https://github.com/dtolnay/unicode-ident/blob/1.0.18/src/lib.rs#L249-L265).
Use only the already translated regex class for membership.

## Implementation closure matrix

| Boundary | Proof and owner |
| --- | --- |
| Admission | Keep pattern length, syntax, HIR translation, full engine construction, size errors and publication order. Reuse the exact one-byte class recognition including anchors and repetition minimum one. No extra capability for byte classes, captures, alternation, optional or multi-scalar matches. |
| Matching | Preserve numerical guards, one-byte validation and the ASCII mask. Validate the entire longer view before checking that it contains exactly one scalar. Any eligible expression then succeeds iff that scalar belongs to the class. Delegate every other input and unsupported representation to the existing engine. Keep spans, captures, repeated search, replacement and splitting untouched. |
| Storage | Bound any optional table at compile time. Own it inside the opaque immutable handle and destroy it with the engine. No lazy cache, retained input, allocation during lookup or new unsafe access. No HIR, MIR, ABI, generic, interface or cache change. |
| Checks | Extend the class membership oracle in `regex_tests` across UTF-8 widths, malformed input, class boundaries, complements, folded classes and multi-scalar controls. Preserve the compiled-size and `std_regex` owners. Compare all scalars for the four core classes, match time, compile and Drop time, allocation, retained bytes and linked text. |

## Selection

Use one byte per 256 code points up to the last matching page.
Codes zero and one mean empty and full. Each mixed page indexes
32 bytes appended to the same byte array. Fill whole interior bytes
at once, merging partial ends into existing masks. The translated
ranges are sorted and disjoint. No full page receives later writes.
At most 4,352 index bytes and 254 mixed pages fit (12,480 retained
bytes). The next mixed page abandons the table. The ASCII mask and
engine are still usable. The class owner checks both sides of that
limit.

## Local comparison

Measure macOS arm64 release archives. All 1,112,064 Unicode scalars
agreed across all four Qwen property checks. Also compare 53 groups
of controls and five rejected patterns. A sorted range search raised
the Qwen astral cost from 32.7 to 38.4 ns. Filling the bitmap one
bit at a time raised compile and Drop time from 304 to 349 µs.
Keeping the index and leaves together avoids a second live allocation
for table storage.

Median thread CPU per scalar over sixteen alternating pairs, replaying
the Qwen check order on synthetic inputs. These figures exclude regex
construction and the rest of tokenization.

| Input | Before (ns) | After (ns) |
| --- | ---: | ---: |
| ASCII | 4.30 | 4.30 |
| Mixed | 18.93 | 10.87 |
| Japanese | 23.82 | 11.97 |
| CJK | 16.91 | 7.23 |
| Astral | 32.65 | 17.72 |

Short multi-scalar controls rose from 14.28 to 14.38 ns anchored
and 17.45 to 18.21 ns unanchored. Compiling and dropping all four
handles went from 307 to 317 µs. The handle grew from 40 to 64
bytes. The four compiled handles together retained 13,875 more
requested bytes including tables. Linked probe text grew 1,444 bytes.
