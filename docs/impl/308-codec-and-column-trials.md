# Base64 decoding and column trials

Plans 305 through 308 evaluate ordinary source paths against the same release
runtime. The runtime, compiler-generated calls and executable measurements
share one baseline. Keeping the measured changes together lets the generated
programs exercise the final combination and keeps one ABI and allocation
audit, even if the combined owners and implementation exceed 1,000 lines.
No new language surface, dependency or performance guarantee.

## Implementation closure

| Trial | Invariants and verification |
| --- | --- |
| Base64 | Extend [125](125-base64-quantum-decoding.md) with the existing AArch64 encoder's block discipline. Load only complete 64-byte blocks and two in-bounds halves of the ASCII table. Invalid lanes including non-ASCII reject the block. Interleave 48 bytes into an initialized local array and extend the original exact reservation. The scalar path keeps the suffix, both alphabets, padding and canonical-bit checks. No speculative writes or overlapping stores. Compare every lane and byte against the independent `base64_quantum` oracle, native publication and allocation owners and `m10_encoding`. |
| Dictionary IDs | Measure a private dense representative index against the borrowed-key table in [296](296-dictionary-encoding.md). Verify first-seen IDs, full equality after collisions, duplicate and empty keys, capacity failure and preserved prefix. Use `dict_encode_str` owners for any runtime change. |
| String ordering | Compare stable byte order with a cached big-endian prefix including preparation cost. Full comparisons settle ties including embedded zeros. Preserve input order among equals. Compare complete permutations, including short, common-prefix and duplicated keys. |

The codec uses the same preallocation guards, Vec owner and output publication
on success. An early failure drops the private Vec without publishing. The
column experiments use private scratch only. No change to construction,
typing, move-in, move-out, slot nulling, replacement, Drop, return, joins,
error propagation or generic instances in either compiler mode. No new MIR,
ABI, interface or cache inputs.

## Source notes

- [aklomp/base64](https://github.com/aklomp/base64/blob/v0.5.2/lib/arch/neon64/dec_loop.c#L47-L124)
  and [base64-simd](https://github.com/Nugine/simd/blob/dff9585c080896a9ebdb8d6dcabce17bd69a0874/crates/base64-simd/src/decode.rs#L205-L233)
  motivate block decoding. Keep the runtime's checked writes.
- [CPython](https://github.com/python/cpython/blob/v3.13.0/Objects/dictobject.c#L31-L59)
  separates probe indices from dense entries.
- [Arrow](https://github.com/apache/arrow-rs/blob/60.0.0/arrow-ord/src/rank.rs#L138-L182)
  uses prefixes for variable-length ranking.

### Index promotion

After the constant run, use a 256-byte local table keyed by one hash byte.
Zero means unoccupied. A nonzero value is the one-based index of a
representative already written to the caller's dictionary. Read it with
the same `rep_bytes` rule as short-column aggregation. Compare complete
keys before reuse. On collision or exhaustion, seed the existing general
table from the initialized prefix and retry the current row. Check capacity
before writing a missing key. Never touch a failed row or the unused suffix.
The `dict_encode_str` owners cover null and duplicate views, collisions,
the last one-byte ID, successful and rejected promotion and reuse.

## Local measurements

Apple M1, Rust 1.96.1. These observations compare release builds with
`219b1fc4`. Unmeasured targets retain scalar Base64 decoding.

- Run `bench/base64_decode/main.c` against each archive three times in
  alternating order. The standard alphabet's median over 21 trials fell
  from 57.1 to 38.5 ns for 48 output bytes, 524 to 189 ns for 1 KiB
  and 30.4 to 8.59 µs for 64 KiB. At 47 bytes the scalar path took
  58.9 and 56.4 ns. The harness also checks both alphabets, exact bytes,
  rejection status and null error output. A separate 4 MiB JSON data URL
  trial verified the borrowed string and all 3 MiB of decoded bytes.
  Median decoding time in three runs of 31 samples fell from 1.86–2.63 ms
  to 0.51–0.61 ms. Parsing and string access were timed separately.
- Repeat the 65,536-row comparison in Plan 296 for 16 alternating pairs.
  Eight distinct eight-byte keys fell from 6.60 to 5.77 ns per row.
  Eight distinct 64-byte keys fell from 10.82 to 9.19 ns. At 65,536
  distinct keys the same comparisons were 25.87 to 26.22 ns and 30.14
  to 28.83 ns. An earlier linear-probing variant took 44% longer on a
  64-key case. The direct variant promotes on the first unequal match
  and allocates no temporary map until then.
- **Defer cached sort prefixes.** A standalone stable bottom-up merge
  with 32-element insertion runs, checked against a stable reference
  permutation, benefited on random strings. A 16-byte cached prefix
  doubled each 16-byte view in both working buffers and gave no consistent
  benefit on long common prefixes. Also relinked the generated
  string sort of a probe (removed with [plan 478](478-elements-sorted-by-keys.md)) with two scratch
  comparators that read four or eight initial bytes directly and compare
  the suffix on a tie. Across 63 rotated samples of 16,384 rows, long
  random strings took about 30% less time, but repeated six-byte labels
  took 8–13% more and common-prefix paths took 4–7% more. Keep the
  current byte comparison and memory footprint.
