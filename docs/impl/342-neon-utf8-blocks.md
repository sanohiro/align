# Content-sensitive AArch64 UTF-8 validation

[Plan 13 §6.2](13-string-array-allocation-short-input-audit.md#62-measured-2026-07-16--x86-64-crossover-shipped-apple-m1-neon-rejected)
retains the lookup implementation but rejects a length-only switch. Compare
a scalar prefix dispatch with [simdutf's block classifier](https://github.com/simdutf/simdutf/blob/v7.3.0/src/generic/utf8_validation/utf8_lookup4_algorithm.h#L166-L210).
Validation precedes publishing UTF-8 views in file reads and byte slices.

## Implementation closure

| Scope | Invariant | Owner |
| --- | --- | --- |
| Input | Preserve existing borrowed byte extent, including null/zero-length ABI behavior. No allocation, mutation, error or offset API change. No unchecked string conversions. ARM64 baseline NEON only. Keep x86 and other target dispatch intact. | `ffi_utf8_valid_matches_validator`, `bytes_as_str_validates_and_views`, `m10_encoding` |
| Prefix candidate | Validate a bounded prefix with the scalar oracle. Stop on definite error. Reprocess from valid_up_to for an incomplete final scalar. Enter any suffix validator only at a proven character boundary. | Sweep valid and invalid splits and short lengths in `utf8_validate_simd_matches_scalar_oracle`. |
| Block candidate | Load four consecutive 16-byte vectors only inside a full 64-byte slice. Classify all their high bits together. Skip the block only if it is ASCII and the preceding vector is complete. Otherwise check all four vectors in order with the immediately preceding vector as carry. Reject detected errors before continuing. Track pending leads over the last three bytes of the last vector even when classification changes. | Same oracle with all alignments, adjacent non-ASCII groups, invalid leads, continuations, overlongs, surrogate encodings, U+10FFFF, truncation and consecutive ASCII groups. |
| End | Process remaining complete vectors and the overlapping tail described below within the input bounds. Require no errors and no incomplete sequence at EOF. A scalar suffix is allowed only on a proven boundary. | Same oracle including exact multiples and all tail lengths, `fs_read_file_rejects_non_utf8_content` and `m9_fs`. |
| Integration | No changes to ownership, construction, joins, cleanup, lowering, generics, persisted formats, caches or ABI. Keep malformed input rejection before any string publication. | Measure both validating ABI calls against matched release archives. Include short, dense, sparse, ASCII, mixed and first/middle/last invalid cases. Do not accept full-buffer work for early failures. |

Apply Plan 13 §§4.2 and 6.2 to production decisions. Cover the named byte
lengths through 1 MiB, including the 0–64 byte geometric mean (at most 3%
regression), first-use and warm cases, and require at least a 15% gain
for new infrastructure. Reject a repeatable large ASCII, early-invalid or
late-invalid regression. Include invalid bytes at the prefix boundary and
immediately after it, following both ASCII and valid multibyte characters.
Check for bounded reads and no payload allocation or copy in optimized code.

Selected tail for inputs of at least 32 bytes with a
partial final vector. Use the final 32 in-bounds bytes as two adjacent
16-byte vectors. Check the last vector with its actual predecessor. Each
lane sees the same three preceding bytes it would see in a linear pass.
Accumulate errors with the checks on earlier complete vectors, including
the overlapping positions. Test pending leads against the final vector.
No intermediate incompleteness check may reject a lead whose continuation
is in the tail. Keep the existing bounded path for shorter inputs. Use
all lengths around 16, 32, 64 and 128, every alignment and malformed
sequences straddling both the overlap and the last complete vector as
differential controls.

## Decision and results

Reject scalar prefix dispatch. An error at offset 64 in 1 MiB of Japanese
text took 102 µs because the remaining SIMD scan ran to completion. The
selected validator checks the first lead and initial pair, then reduces
the maximum byte in each 64-byte block. ASCII needs a carry check, a byte
above 0xF4 fails immediately, and the other blocks use four lookup checks.
The same error now takes 9.7 ns against 38.4 ns before. Short inputs below
32 bytes use the ASCII check and the scalar library routine as needed.

Matched Apple M1 release archives against `0bcc2514`. Both validation
and borrowed-view ABIs agreed with the expected status, pointer and
length on 309,591 views. Median paired thread CPU speedups for the
validation ABI over 16 alternating pairs after two warmups follow.

| 1 MiB input | Speedup |
| --- | ---: |
| ASCII | 2.81× |
| Japanese | 6.34× |
| Mixed | 6.98× |
| One Japanese scalar every 256 bytes | 1.75× |
| Invalid first byte | 1.80× |
| Invalid second byte after ASCII | 1.92× |
| Invalid last byte after ASCII | 2.80× |
| Leading surrogate encoding | 1.32× |

Across fixtures of length 0–64 the geometric mean speedup was 1.41×.
Invalid bytes in the middle of short inputs were a weaker case at
0.88×. With the pointer shifted by five bytes, eight further pairs
gave 1.53× overall for 0–64. In 24 fresh-process pairs, the first
1 MiB ASCII and Japanese calls were 2.57× and 6.28× faster. A 15-byte
mixed input regressed from 14.06 to 16.23 ns when warm. First-use
timings exclude loading, input setup and process startup.

The release `utf8_validate_throughput` owner recorded a 1.43× short
dispatch speedup against the scalar oracle, and 3.1 to 10.3 GiB/s on
the 64 MiB mixed control. Optimized IR uses four unaligned vector
loads per full block with no heap allocation, scratch payload or copy.
Dead-stripped text for the two entry points grew by 1,248 bytes.
Measurements cover Apple Silicon only.
