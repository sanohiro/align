# Bulk decoding and sparse escapes

Stay inside the existing runtime entry points. Preserve the input borrow,
return ownership, checked output size and all status and failure paths.
All type validation, MIR, generic bodies, interfaces, caches, linking modes,
moves, replacements, joins, early returns and Drop use the same contracts.
The operations use the original output allocation and no additional heap
storage. Measurements are local, with no new performance guarantee.

## Implementation closure

| Path | Invariants and verification |
| --- | --- |
| Hexadecimal input | [Plan 128](128-hex-group-decoding.md) still owns odd-length rejection before reservation, the exact Vec and scalar tail. The [block discipline](308-codec-and-column-trials.md) only covers full 32-byte inputs. ASCII digits and both cases fit in 64 table entries starting at byte 48. Unsigned subtraction wraps bytes below 48 outside the lookup. Any invalid lane rejects the whole private result. A 16-byte interleaved-pair result extends the original Vec. The `hex_group` oracles check all symbols, tails, publication and actual allocation. |
| Percent and form output trial | Preserve the exact count and no-expansion paths of [178](178-percent-output-prefix.md) and [179](179-form-output-prefix.md). Reuse the current classifier for complete and partial chunks, same-width writers for ordinary runs, and checked scalar writers for expanding chunks. Preserve path slashes, component escapes, form spaces, uppercase digits and arbitrary bytes. Use only safe splits and exact slice writes. Exercise the private destination mismatch and public byte/allocation owners in `encoding_writes_tests`, including multiple disjoint runs. |
| Consumers | Exercise the driver `m10_encoding` owners. Compare the same C callers against both optimized archives, checking bytes and errors outside timing. Cover short, sparse, late, dense and malformed inputs and both sides of block boundaries. |

## Reference implementations

- [hex-simd](https://github.com/Nugine/simd/blob/dff9585c080896a9ebdb8d6dcabce17bd69a0874/crates/hex-simd/src/decode.rs#L150-L168)
  splits full pairs of vectors from short tails. The runtime can reuse its
  reverse table and a baseline NEON deinterleaving load.
- [rust-url](https://github.com/servo/rust-url/blob/a714e477d1c0413a5bc190d50ca6fbca19fd6892/percent_encoding/src/lib.rs#L138-L158)
  resumes literal runs after each escape. Align can use its counted
  destination and narrow reductions to skip scalar writes on clean blocks.

## Local comparison

Use the same release profile and M1 hardware as Plan 308, against
`ce02e332`. Build the two C probes at `-O3` with dead stripping. Use
thread CPU time, 1 ms warmup per case and three runs with alternating
arm order. For hex, extend `bench/hex_decode/main.c` with output sizes
15, 16, 17, 31 and 33. Use a 1 MiB input budget and cap repetitions
at 20,000. For `bench/encoding_writes/main.c`, add all-`a` inputs
with a percent byte at the start, halfway or every 1,024 bytes from
offset zero. Use a 1 MiB budget and at least 16 repetitions. Check
bytes and statuses before timing. The medians below combine 21 hex
samples or 27 writer samples per arm. They include the public allocation
and cleanup paths.

| Operation | Before | After |
| --- | ---: | ---: |
| Lowercase hex, 15 decoded bytes | 41.52 ns | 41.69 ns |
| Lowercase hex, 16 decoded bytes | 41.51 ns | 32.12 ns |
| Lowercase hex, 1 KiB decoded | 689 ns | 201 ns |
| Lowercase hex, 64 KiB decoded | 41.52 µs | 9.42 µs |
| 64 KiB, component, one escape at the start | 50.95 µs | 14.43 µs |
| 64 KiB, component, one escape per KiB | 51.09 µs | 19.96 µs |
| 64 KiB, path, one escape per KiB | 52.76 µs | 21.80 µs |
| 64 KiB, form, one escape per KiB | 73.72 µs | 24.32 µs |
| 64 KiB, component, one escape at the end | 13.10 µs | 13.18 µs |

Keep the existing initial prefix. Select the repeated-run writer on a
remainder of at least 512 bytes with at most one escape per 256 bytes on
average. The trial starting at byte zero and admitting one per 128 bytes
was about 16% slower for both that density and a lone late escape on
64 KiB component inputs. The selected variant still has small costs.
For example, a five-byte dense form input took 30.6 ns versus 28.2 ns.

The linked hex probe's Mach-O `__text` grew by 260 bytes. Linking all
four escaping entries grew that section by 4,168 bytes. Forcing the count
function out of line reduced that growth to 932 bytes but slowed late
escapes by up to 16% and empty component calls from 3.7 to 10.1 ns in a
quiet repeat. Keep ordinary compiler inlining. No x86 SIMD changes.
