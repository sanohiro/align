# Avoid decomposition scratch for unchanged Unicode

**Current scratch:** [plan 385](385-nfc-parts.md) sizes it by the changing parts of a text.
The bound for a whole text and its test `unicode_nfc_scratch_layout` are gone.

[Unicode 16 UAX #15 §9](https://www.unicode.org/reports/tr15/tr15-56.html#Detecting_Normalization_Forms)
defines a definite NFC result when every scalar has NFC_QC=Yes
and canonical order is respected. Start conservatively with combining
class zero throughout. Never accept an isolated prefix. This extends
the [ASCII shortcut](304-library-and-compiler-costs.md) to text such
as the Japanese inputs normalized in `align-voice/src/tokenizer.align`.
[Plan 191](191-unicode-nfc.md) owns the native contract.

## Implementation closure

| Boundary | Condition and owner |
| --- | --- |
| Tables | Use the same authenticated Unicode 16.0.0 sources. Reject all nonzero CCC, NFC_QC=No and NFC_QC=Maybe scalars, including class-zero second components. Default unlisted code points to Yes. Deduplicate 256-bit page masks with checked byte indices. Reproduce with `scripts/generate-unicode.py --check`. Independently compare the scalar predicate against the pinned properties, alongside `unicode_nfc_conformance`. Generated Rust tables already participate in runtime identity. |
| Admission | Keep output and input metadata checks, zero on error, complete UTF-8 validation, canonical empty and exact ASCII extent first. For non-ASCII a sufficient bound on scratch units is four per input byte. The generator pins the longest recursive decomposition to four scalars. Algorithmic Hangul emits two or three. If this checked bound cannot establish representability, retain the exact count and the existing general path. Use `unicode_nfc_scratch_layout` to exercise the production decision with synthetic lengths and a lazy exact count. Verify the last fitting bound skips scratch, the next length invokes the exact count and allows a representable layout, and exact overflow alone fails. Check `unicode_nfc_native_admission` and long/late rejections. |
| Construction | Only a fully admitted, definitely unchanged input can skip scratch. Share the checked final byte length and fallible independent copy with ASCII. No retained input, including embedded NUL. A refusal leaves zero output and reports ENOMEM. The fallback owns scratch before acquiring the final result and frees it on failure. Extend `unicode_nfc_allocation_lifecycle` to Japanese, a late combining mark and a class-zero composition. Verify all allocation failures, exact bytes, frees and independence. |
| Source | Same private ABI, Result construction and error order. Keep string ownership, source nulling, replacement, Drop, borrow and return across if, match, else, ?, map_err, loops, joins and early exits. Generic, per-unit and whole-program calls, interfaces, purity and parallel behavior unchanged. Run driver `pkg_unicode`. |
| Cost | Compare release runtimes with one caller, identical allocator and exact output checks. Include ASCII, ordinary Japanese, emoji, decompositions, Hangul and early and late fallback. Measure table bytes, short and long times and actual allocation counts. No universal throughput claim. |

## Local comparison

The two Apple Silicon release archives passed the same admission
checks and 39 byte-exact fixtures. After five warmups, median thread
CPU times across 31 alternating pairs were as follows.

| Input | Before (ns) | After (ns) |
| --- | ---: | ---: |
| 16 ASCII bytes | 21.8 | 21.4 |
| 51 Japanese bytes | 1,044 | 72 |
| 246 Japanese bytes | 5,700 | 315 |
| 4,608 Japanese bytes | 88,997 | 5,137 |
| 31 Japanese and emoji bytes | 555 | 52 |
| 15 bytes with combining dakuten | 295 | 298 |
| Combining mark after a long ASCII prefix | 206,280 | 209,369 |

Keep the unconditional mask test for covered pages. A separate branch
for empty masks helped repeated Japanese text but cost time on short
mixed text. The index and 77 masks add 3,227 bytes of data. The linked
probe's page-rounded Mach-O `__TEXT` grew by 16 KiB. An eligible
nonempty input now needs just the result allocation. Uncertain inputs
still need two allocations and can incur a scan of the unchanged prefix.
