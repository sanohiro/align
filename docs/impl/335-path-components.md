# Tail search for path components

`path.base` and `path.dir` walk the final component byte by byte.
The LLM repository index reads names for candidates. The media video
and voice speech server paths use both operations. Try the pinned
[memchr reverse byte search](https://github.com/BurntSushi/memchr/blob/a61ac1a3638e8b6bdc42226ad38431e626a02c72/src/arch/generic/memchr.rs#L265-L303)
at the last slash after stripping terminal separators.

## Implementation closure

| Boundary | Invariant and owner |
| --- | --- |
| Search | Input may be empty, slash-only or contain consecutive separators. Trim only the separator runs the existing functions trim. Empty and no-directory results retain the original pointer. Preserve root and UTF-8 byte offsets and the exact first or last component view. Keep extension search as a control. Check runtime `path_base_cases`, `path_dir_cases`, exact subview sweeps and driver `m9_path_env_time`. |
| Effects | Keep `PureArgRead`. Use the compile-time NEON or [SSE2 One](https://github.com/BurntSushi/memchr/blob/a61ac1a3638e8b6bdc42226ad38431e626a02c72/src/arch/x86_64/sse2/memchr.rs#L76-L118) when available, retaining scalar search elsewhere. Both constructors use static target features. Avoid the CPU detection cache of the general dispatcher described in [Plan 216](216-path-extension-search.md). Check `rt_contract_attrs_pin_encoding_and_curation`. |
| Ownership | No retention, copying, allocation, filesystem observation, new unsafe code or altered error handling. Borrowed storage stays tied to the input. Existing movement, Drop, joins, early exits, generics, ABI and compilation modes are unchanged. |
| Cost | Compare native release archives against exact byte and pointer expectations. Include the path extension corpus, long separator runs, short components, long names and deep paths. Check improvements and regressions in nanoseconds as well as relative time. |

## Decision

Keep the change in `path.base` only. Consume the first trailing slash,
then compare eight-byte groups with an all-slash word. With the final
byte in the low bits, each whole trailing zero byte of the XOR is a
separator. Search scalar tails below 16 bytes. Keep the vector search
out of line so small views need no vector setup.

On arm64 macOS, the same caller loaded both release libraries built
against 53ea7947. All three operations matched 100,911 pointer, length
and input-preservation cases per library, including the extension corpus.
Medians in ns per call over 42 pairs (21 in each order) follow.

| Base inputs | Before | After |
| --- | ---: | ---: |
| Short | 5.08 | 4.59 |
| Deep directory | 3.21 | 2.58 |
| Medium name | 10.01 | 4.60 |
| Long name | 126.33 | 8.15 |
| Long extension | 127.59 | 7.77 |
| Short trailing separators | 7.44 | 6.31 |
| Long trailing separators | 92.41 | 21.88 |

The three-export probe added 832 bytes of text. No final cell crossed
both 5% and 0.5 ns of slowdown by paired medians. An earlier all-or-none
word comparison showed +0.5028 ns (+15.58%) on the unchanged extension
control with long separators in 21 pairs (+0.4677 ns between side
medians). Balancing order brought that to +0.0056 ns but exposed a
+0.5195 ns (+6.97%) loss on short trailing runs in base. Counting
partial words removed that loss. The same extension control ended
at +0.0001 ns with 21 wins out of 42.

Sharing the search with `dir` repeatedly hurt short paths. Sharing
even the earlier trimming alone cost 1.26 ns on short paths and 1.27 ns
on deep paths, so retain its existing scalar loops. The x86-64
implementation was inspected but not timed on this host.
