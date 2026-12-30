# Indexed JSON member traversal

**Current scanner:** [plan 432](432-json-short-strings.md) looks at the first sixteen bytes of
a string as two words, and reads any other string in blocks. The eight-byte scalar prefix and
the second result shape below are gone.

The walk over the whole text was replaced by [plan 412](412-json-rows-in-one-pass.md). The traversal of unknown
values remains.

The [complete grammar walk](187-indexed-json-array-grammar.md) must
finish before indexing. A flat four-field row currently takes eighteen
state dispatches. Try keeping the current closing delimiter in a local
and saving only nonempty parents, following the iterative traversal in
[serde_json](https://github.com/serde-rs/json/blob/a1ae73ac6a6940a4a57c673aebaa13ed4dfe3e8c/src/de.rs#L1102-L1215).
Keep Align's strict string grammar, including surrogate pairing even
in skipped strings. Direct consumers include the LLM history and media
guide angle readers. The voice Unicode verifier uses a distinct string
array path.

## Implementation closure

| Boundary | Invariant and owner |
| --- | --- |
| Root | Preserve UTF-8 and length checks, then require one complete array of objects and EOF apart from JSON whitespace. Count direct objects with checked addition. Never accept a closer directly after a comma. Use the existing AoS and SoA matrix, sentinel and allocation owners in `json_record_array_grammar_tests`. |
| Members | Consume each object key, colon and value together. Arrays accept values without a key. Accept an empty container only immediately after its opener. Every scalar uses the existing validating token readers. After a value require either a comma followed by a member or the matching closer. Pop parents until a sibling or row end. No recursion, new depth limit, string materialization or numeric conversion. Extend the deep owner with mixed nesting, mismatches, sibling values and multiple rows. |
| Storage | One reusable vector of parent closing delimiters, empty for flat rows. Scratch exhaustion retains the terminal runtime policy. No references escape, no syntax metadata enters the index, no changes to output ownership, allocation after validation, staging, cleanup, invalid input precedence, publication, ABI, MIR or generics. Check `json_record_array_grammar`, `json_owned_record_array`, `m5`, `m5_owned_json` and `soa` drivers. |
| Cost | Compare paired native kernels on the same million rows with matching checksums. Check flat grammar scratch allocation and run the sealed `json_decode` and `json_soa` benchmarks. Include full and projected paths, preserving producer identities and samples. |

## Decision

Keep the member walk, a shared string scanner with two result shapes
(end only or validated body and end), and an eight-byte scalar prefix
before the existing SIMD scan. Both shapes use the [same escape
rules](329-json-string-scan.md). The lane owner covers the shifted
prefix and vector boundaries. A local comparison with the previous
walk agreed on all 96,378 inputs made by truncating, inserting,
substituting and deleting bytes in three nested documents. The native
allocation owner observes zero grammar allocations on flat rows and
a positive control with a nested nonempty array.

On arm64 macOS, paired release libraries from feaa29c4 and this change
used identical native kernel objects, one warmup and ten alternating
pairs. All five kernels returned 249,799,604 on the same 53,057,608
bytes (one million rows). Times are median thread CPU milliseconds.
Changes are median paired ratios. The three-export SoA probe gained
2,200 bytes of text.

| Kernel | Before | After | Change |
| --- | ---: | ---: | ---: |
| SoA | 197.65 | 152.11 | −22.89% |
| AoS | 208.19 | 163.15 | −21.66% |
| Projected SoA | 176.90 | 129.05 | −26.79% |
| Full decode | 208.64 | 163.15 | −21.66% |
| Projected decode | 180.63 | 136.47 | −24.47% |

The member walk alone saved 17–19% on the first three kernels. Forced
inlining of the clean string case lost 4–6%. Specializing only the
return value saved a further 2–3%. A local number cursor lost 1–2%.
Splitting the first eighteen digits out of signed integer conversion
also failed to help.

On the document probe, dropping the scalar prefix hurt one-byte keys
by 27% and dense escapes by over 60%. Sixteen bytes hurt long keys by
15–19%. Eight saved 16–26% on four- through seven-byte keys and 24% on
escaped keys. The largest final loss across 28 key widths and the
string controls was 2.70% on a plain 32-byte string.
