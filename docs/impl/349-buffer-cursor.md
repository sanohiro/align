# Avoid rewriting an unchanged buffer cursor

`buffer_put_widths_at_logical_cursor` is gone since [plan 469](469-puts-in-the-program.md): a put stands in the program.

[Plan 299](299-runtime-io.md) truncates storage to the logical cursor
before a put. In a sequence of puts, both lengths usually agree.
On arm64 the minimum expression stored the same length back before
writing the new one. Check for an actual shrink first. The generated
put now branches over that store. The guard belongs in storage so
append and filled append use the same rule.

[Rust Vec truncation](https://github.com/rust-lang/rust/blob/1.96.0/library/alloc/src/vec/mod.rs#L1786-L1804)
calls out sensitivity to the equality case. Align's byte storage has
no element destructors. A requested length at or above the current
length leaves it unchanged. To exercise the shrink case,
`buffer_put_widths_at_logical_cursor` places the logical cursor behind
the initialized end for both byte orders and all eight widths.
Keep the initialized prefix, capacity, allocation and self-append rules from
[Plan 143](143-buffer-self-append-storage.md).

## Local comparison

Link the same Align object (release, baseline arm64 macOS, no runtime
LTO) with each release runtime. Check complete results, visible capacity,
input preservation and actual runtime put counts in 439 cases. Time
uninstrumented code over twelve alternating pairs with synthetic inputs.
Median thread CPU includes construction, endpoint checks and free.

| Generated loop | Before | Guarded |
| --- | ---: | ---: |
| Mixed widths, 262,144 reserved puts | 1.325 ms | 0.730 ms |
| align-voice WAV, 576,000 samples | 2.956 ms | 1.650 ms |
| align-media RGB, 786,432 channels | 4.044 ms | 2.397 ms |
| align-llm orientation 6, 512 × 512 RGB | 3.955 ms | 2.022 ms |
| align-llm Q5 expansion, 2,048 values | 10.48 µs | 6.27 µs |

These are isolated loops. A trial storing a full word in private
spare space also improved throughput, but writing only the requested
width with the cursor guard was faster for the orientation loop and
requires no extra storage proof.
