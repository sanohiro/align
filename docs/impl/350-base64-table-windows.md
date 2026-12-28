# Smaller NEON Base64 lookups

[Plan 308](308-codec-and-column-trials.md) used two 64-byte ASCII
tables in registers. The alphabet ranges in
[aklomp/base64](https://github.com/aklomp/base64/blob/v0.5.2/lib/arch/neon64/dec_loop.c#L1-L17)
also bound Align's URL alphabet. Use two disjoint windows of the
existing selected reverse table, bytes 43 through 58 and 59 through
122. This needs five vector registers of table data instead of eight.

Each lane indexes the windows by wrapping subtraction of their
respective starts. TBX leaves the previous value when out of range.
Seed it with the first index. A double miss leaves a value in
80 through 255. Unused positions inside the windows still map to
255. Only valid sextets clear both high bits. OR across the four
vectors and reject any lane above 63 before interleaving.

Read only complete 64-byte blocks. Each successful block fully
overwrites the same initialized 48-byte local before appending.
Keep [Plan 125](125-base64-quantum-decoding.md)'s scalar tail, padding,
reservation and failure behavior. The unaligned second-block oracle
already sweeps every byte at every position for both alphabets.
The native publication and allocation tests also apply.

## Local comparison

Link separate arm64 macOS release runtimes to the same C probe.
Check full decoded bytes or failed publication before timing.
Across 16 alternating pairs, median thread CPU for aligned standard
decode and release fell from 8.34 to 6.63 µs at 64 KiB of output,
402 to 320 µs at 3 MiB and 3.32 to 2.66 ms at 24 MiB (the image
limit in align-llm). URL input offset by five bytes at 24 MiB fell
from 3.36 to 2.65 ms. At 64 KiB, rejection of the first byte moved
from 4.16 to 4.47 ns for standard and 4.40 to 4.09 ns for URL.
The linked decoder body shrank from 1,416 to 1,404 bytes.
These synthetic timings exclude image processing and transport.
