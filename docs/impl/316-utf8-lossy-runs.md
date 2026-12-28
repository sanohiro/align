# Replacement decoding after the first error

[Plan 54](54-r69-r76-prerequisite-batch-plan.md) owns maximal-subpart
substitution and [Plan 147](147-utf8-lossy-valid-input.md) owns initial
validation reuse. The align-llm diagnostic decoder passes bounded byte
captures, including incomplete final scalars, to this runtime boundary.

## Closure

| Boundary | Invariant and owner |
| --- | --- |
| Admission | Keep the initial strict validation, direct valid copy, and first error in both passes. Preserve embedded NUL and literal U+FFFD. `utf8_lossy_tests::valid_and_mixed_boundaries_publish_independent_exact_text` |
| Suffix | At a fresh scalar boundary, bytes `80..C1` and `F5..FF` are each a complete one-byte error. Keep every possible lead and its continuation bytes together for strict validation, including interrupted and truncated scalars. Compare every byte to the independent vectors in `batch_byte_transform_tests::replacement_vectors_and_every_scalar_split` and the transition cases in `utf8_lossy_tests::malformed_runs_stop_at_possible_scalar_leads`. |
| Storage | Both passes visit the same parts. Preserve checked sizing, isize/i64 admission, terminal failure, exact initialization and ordinary free. No temporary string, new unsafe operation or ABI change. `utf8_lossy_tests::exact_payload_allocation_and_drop_are_unchanged` and `m10_encoding::lossy_utf8_imported_owned_and_pure` cover independent return, moves, Drop, purity and both import modes. No changes to IR, control flow in the compiler, generics, interfaces or caches. |
| Measurement | Use [the native replacement probe](../../bench/utf8_lossy/README.md) including allocation and free. Compare dense invalid bytes and mixed runs against empty, short, valid text and single errors before and after a long ASCII run. No consumer throughput claim. |

## Local selection

[Rust's replacement decoder](https://github.com/rust-lang/rust/blob/1.96.0/library/alloc/src/string.rs#L608-L650)
visits [UTF-8 chunks](https://github.com/rust-lang/rust/blob/1.96.0/library/core/src/str/lossy.rs#L190-L275),
as in [Plan 307](307-runtime-batching.md). The iterator advances through
ASCII one byte at a time. Keep the strict validator for long suffixes.
Bypass it only for impossible leads after an error and skip empty valid
runs. Preserve the existing write loop for short parts.

Compare the private decoder from `a1a3ccea` and three alternatives using
`rustc -O` 1.96.1 on Apple M1, with a fresh exact-length Vec in place of
the runtime allocator. Use the native probe's seeds and whole repeats.
Check every output against literal vectors and compare all 65,536 inputs
`FF xx yy F4 8F BF BF E0 A0` to CPython UTF-8 replacement. Alternate
order after one warmup and report median thread CPU µs per call over 21
batches of `max(4, floor(131072 / (input_bytes + 64)))` calls. Both middle
columns use `write_copy_of_slice` on the malformed path and skip empty valid
parts. The last column changes only the suffix visitor.

| Input bytes | Original | Chunks | Skip impossible leads and use slice copy | Selected |
| --- | ---: | ---: | ---: | ---: |
| 65,536 dense | 407.05 | 305.47 | 89.94 | 89.80 |
| 65,540 mixed | 176.36 | 169.35 | 214.98 | 177.63 |
| 65,552 early error then ASCII | 5.72 | 44.43 | 5.51 | 5.84 |
| 65,552 late error after ASCII | 3.22 | 3.34 | 3.36 | 3.24 |
| 65,552 valid multibyte | 44.01 | 43.82 | 43.73 | 43.75 |

These results isolate the choice of visitor. Use the release archive to
judge end-to-end runtime cost, especially the short controls.

## Runtime archive check

In a local copy of [the native probe](../../bench/utf8_lossy/main.c),
replace `CLOCK_MONOTONIC` with `CLOCK_THREAD_CPUTIME_ID` and shorten warmup
from 100 to 10 ms per case. Link that copy against each release archive
on Apple M1. Alternate four pairs of runs and take
the median of 28 batches per arm, including output allocation and free.
Check lengths and payload bytes before timing.

| Input | Original (µs) | Selected (µs) |
| --- | ---: | ---: |
| Dense invalid, 8 bytes | 0.062 | 0.026 |
| Dense invalid, 64 bytes | 0.429 | 0.106 |
| Dense invalid, 65,536 bytes | 408.71 | 90.39 |
| Mixed, 65,540 bytes | 180.39 | 180.87 |
| Early error then ASCII, 65,552 bytes | 5.74 | 5.70 |
| Late error after ASCII, 65,552 bytes | 3.48 | 3.33 |
| Valid multibyte, 65,552 bytes | 45.29 | 45.03 |

The linked probe added 168 bytes of Mach-O text. Keep the new visitor
for malformed runs. The mixed case shows no clear change, and this
comparison does not measure a whole diagnostic or model invocation.
