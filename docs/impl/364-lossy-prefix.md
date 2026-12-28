# UTF-8 replacement decoding of long valid prefixes

[simdutf's validation with errors](https://github.com/simdutf/simdutf/blob/v7.3.0/src/generic/utf8_validation/utf8_validator.h#L32-L69)
checks each vector block and recovers scalar diagnostics at a failure.
Try [Plan 342](342-neon-utf8-blocks.md)'s existing AArch64 validator
on valid text. Compare whole-input retry against recovering at the first
failed block if late errors regress. Keep the strict short-input and
other-target paths. The AVX2 checker accumulates errors to the end.

| Boundary | Invariant and owner |
| --- | --- |
| Valid | A successful check means a byte copy, no unchecked conversion or retained input. Preserve exact size, checked arithmetic and empty output in [Plan 316](316-utf8-lossy-runs.md). Compare `utf8_lossy_tests`, `utf8_validate_simd_matches_scalar_oracle` and `m10_encoding`. |
| Invalid | Recover the exact valid prefix length and error width with the standard library. Preserve maximal subparts, interrupted and truncated sequences, surrogates, embedded NUL, invalid runs and the same visitor on both passes. Exercise `replacement_vectors_and_every_scalar_split` and malformed suffixes at block seams. No changes to allocation class, initialization, cleanup, ABI, callers or compiler. |
| Comparison | Alternate fixed native cases for valid ASCII, multibyte, mixed, early, middle, late, truncated and dense errors, including the align-llm diagnostic cap of 32,768 bytes and shorter prefixes. Check an independent replacement oracle, exact requests and Drop. |

## First failed block

Whole-input retry on a 32 KiB ASCII prefix with a bad last byte
cost about 22% extra. Instead, return an optional block offset from the
shared NEON check. Keep its boolean consumer and every validation
predicate unchanged. On success, publish a copy. On either per-block
failure report that block's start. On a tail or incomplete final scalar
report the tail start, which can be the input length. A failure on
short input reports zero.

For lossy decoding, step back one byte from the reported boundary
unless it is zero. Continue left over continuation bytes to the lead.
Earlier blocks passed all checks except that their last scalar might
still need bytes. This includes the complete pending scalar, or one
previous valid scalar. Validate the suffix with the standard library,
add its start to the relative valid length, and consume exactly the
reported error width or the remaining truncated tail. Check all split
positions across multi-block inputs against standard replacement.
Keep the existing scalar path below the measured crossover and on
other platforms. No introduced unchecked byte access or new ownership.

## Measurement and decision

Keep the AArch64 path from 128 bytes. Specialize the checker on its
result so ordinary validation still returns a boolean without tracking
offsets. Returning an optional offset for both had slowed 256-byte ASCII
validation by about 29% in time. With separate results this control
measured 1.02× baseline throughput. All 309,591 strict views agreed
through both ABI calls. After a first error, try the long-suffix path
once per pass if the next byte can start a scalar. Further errors use
the original visitor, bounding vector setup for dense errors.

On macOS arm64, 12 alternating release pairs at 32,768 bytes gave
median speedups of 1.85× for ASCII, 5.75× for Japanese and 6.88× for
mixed text. A single bad byte at the beginning, middle or end of
Japanese text gave 5.81×, 5.71× and 5.54× respectively. Late errors
can cost more at short lengths. A truncated 255-byte input went from
33.5 to 38.7 ns. The geometric mean across 737 cases through 64 bytes
was 0.999×, including 0.981× for ASCII and 0.961× for a bad last byte.
The replacement probe gained 1,952 bytes of linked text.

Both ordinary and allocation-observed links agreed with Python replacement
on 2,239 cases. Each observer saw the same 2,238 nonempty requests,
33,740,786 payload bytes and matching frees. These are decoder costs,
excluding model and tokenizer work.
