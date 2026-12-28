# Checked regex search validation

Keep [Plan 301](301-loop-regex-validation.md)'s lazy per-loop flag.
The byte engine needs the validity decision for the full input even
when the search starts later. Use [Plan 342](342-neon-utf8-blocks.md)'s
existing UTF-8 validator on AArch64 for checked searches of at least
32 bytes. Keep the standard library check for shorter inputs and on
other targets to preserve early rejection. The AVX2 validator would
scan to the end even for an invalid first byte. As in
[simdutf](https://github.com/simdutf/simdutf/blob/v7.3.0/src/generic/utf8_validation/utf8_lookup4_algorithm.h#L166-L210),
the vector implementation handles carry across ASCII and mixed blocks.

The validation flag changes only on success. Preserve rejection before
offset checks, continuation-byte rejection, full context for anchors
and the existing byte search. No new proof or lifetime for the input.
The loop search owner checks 31, 32, 33 and 128 bytes with a valid
match and invalid input on either side of it. A rejected search leaves
a fresh flag at zero. Keep the stale flag, byte engine and UTF-8
differential controls.

## Local comparison

Link separate macOS arm64 release runtimes. Replay synthetic prompts
using the tokenizer patterns in align-media and align-voice. Check
statuses, spans and flags over 115 fixtures and run nine invalid-offset
controls per executable. Use twelve alternating pairs, excluding regex
compilation and normalization. Median thread CPU per checked search
in the 1,024-byte media cases was 68 → 52 ns for ASCII, 648 → 149 ns
for Japanese and 699 → 135 ns for mixed input.

In an earlier eight-pair trial, using the same validator at all lengths
raised the cost per search in a 31-byte literal mix (two hits and one
miss) from 19 to 24 ns. The short check kept it near 19 ns. The 33-byte
ASCII media case still rose from 41 to 43 ns. With validation already
cached, the 1,024-byte Japanese media case stayed near 54 ns.
The linked probe gained 1,132 bytes of text. These measurements
isolate searches and do not predict full tokenization time.
