# Pre-sizing adjacent text writes

[Go's concatenation routine](https://github.com/golang/go/blob/go1.25.0/src/runtime/string.go#L28-L68)
computes the byte total before copying. After [Plan 358](358-fused-builder-headers.md) the
three-part path joins in align-voice and align-llm still commonly grow
once after the first pair. Try an ordinary capacity hint at the original
constructor, leaving the writes and the ownership path in place.

| Path | Invariant and owner |
| --- | --- |
| Recognition | At a function-body default builder binding require at least three adjacent writes of str literals or local str views to that same slot and an immediate direct return or tail conversion to string. No other expressions, user calls, mutation, effects, interruption, mixed receivers or explicit capacity. Two pieces already share a single reservation. Check positive and exclusion cases in MIR and driver text_batch. |
| Emission | Read only descriptor lengths or literal byte counts. Ordinary wrapping i64 addition supplies a best-effort hint. It cannot substitute for runtime length checks. Every original write, checked growth, evaluation and finalization remains. Keep source span, Move, replacement, Drop, failure, branch and loop paths, stack escape, generic and interface rules unchanged. No ABI or new IR. Run builder owners, expr_depth, and a native byte oracle with empty, NUL, multibyte and long inputs. |
| Measurement | Compare linked kernels, calls, requested bytes and paired timings for two, three and four dynamic inputs and a literal path separator. Use a fixed runtime and an unchanged two-input control. |

## Local comparison

Keep the hint. On macOS arm64, link both release object sets against
the same runtime. Check 550 inputs in each normal and allocation-observer
link, including repeated and overlapping valid views. Measure 16 alternating
pairs of batches in persistent processes, with construction, result byte
sampling and Drop. Values below are per-call median thread CPU time.
Requested bytes include resizes in full.

| Parts in bytes | Requests | Requested bytes | Before ns | After ns | Object `__text` change (bytes) |
| --- | --- | --- | ---: | ---: | ---: |
| 6 + slash + 11 | 2 → 1 | 26 → 18 | 62.40 | 27.74 | +4 |
| 25 + slash + 37 | 2 → 1 | 89 → 63 | 63.97 | 29.33 | +4 |
| 10 + 16 + 7 | 2 → 1 | 78 → 33 | 62.84 | 29.18 | +4 |
| 12 + 1 + 15 + 13 | 2 → 1 | 54 → 41 | 67.57 | 33.15 | +8 |
| 0 + 0 + 0 | 0 → 0 | 0 → 0 | 10.62 | 10.92 | +4 |

Two-part code retained its 116-byte object code and one request on nonempty
representative inputs. An unchanged two-part control varied by up to
about 4.4%. These are isolated concatenations. The hint adds MIR reads
and sums, with no temporary vector in the compiler and no new runtime
helper. The 65,536-byte path case saved 6.7% in paired time.
