# JSON string growth

The final Base64 field of align-voice's Audio and Complete records
can dwarf the prefix. Growing exactly to the end of the field body
leaves the next quote to double the buffer again.
[yyjson's string writer](https://github.com/ibireme/yyjson/blob/0.12.0/src/yyjson.c#L9125-L9139)
budgets for punctuation before copying. Align knows the exact length
of each clean run and checks the actual writes individually.

Apply a four-byte capacity hint only to the final clean run, enough
for the closing quote and three delimiters in align-media's nested
image response. Only use it on growth where doubling with the usual
minimum would leave no spare byte. Clamp to the addressable maximum
and the optional output limit. A fitting run never triggers growth.
Ordinary writes still request zero extra bytes.

Test sticky failure first. For every builder, initialized length is
at most capacity. A bounded builder starts at zero capacity and every
growth clamps it to the byte limit. A write within the remaining
capacity therefore fits without another checked addition or limit
test. Keep those checks on the growth path.

`json_body_growth_leaves_room_for_delimiters_within_limit` covers
scalar and dispatched writes, including an exact fit, failure inside
the body and failure on a later delimiter. The existing byte oracle
checks the SIMD tails. Keep the same initialized prefix, sticky failure,
ownership and allocation failure policy. A caller that writes only the
body can retain up to four extra bytes on this growth.

## Local measurement

On arm64 macOS, compare release runtimes on synthetic Base64 data.
The audio fixture has 576,000 PCM16 samples (300 frames), metadata
written in one piece and a typed final string. The image fixture uses
a nested record array with a 2 MiB PNG-sized input. Compare all bytes
against Python JSON, including the committed prefix on one-byte-short
failure, with unbounded, loose, exact and short limits. Count requested
capacities in a separate instrumented build.

| Fresh output | Growth calls including first allocation | Final requested bytes | Thread CPU per encode and release |
| --- | --- | --- | --- |
| Audio, 2 MiB limit | 4 → 3 | 2,097,152 → 1,536,110 | 124.6 → 99.6 µs |
| Image, 3 MiB limit | 6 → 5 | 3,145,728 → 2,796,251 | 181.4 → 181.3 µs |
| WAV, 8 MiB limit | 4 → 3 | 8,388,608 → 6,144,261 | 401.8 → 402.7 µs |

Times are medians over eight alternating pairs without tracing.
Fresh seven-byte and 32-byte fields fell from 52 to 50 ns and 92
to 58 ns. Resetting a warmed private buffer between writes tests
the writer without allocation or release. The same fields fell
from 19.1 to 16.2 ns and 17.9 to 15.6 ns. Reused audio stayed near
100 µs. These results exclude Base64 conversion, transport and
inference. Capacity counts do not measure physical copies or RSS.
