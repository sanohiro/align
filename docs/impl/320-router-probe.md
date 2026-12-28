# Static sibling selection in pkg.web

[matchit v0.8.6](https://github.com/ibraheemdev/matchit/blob/v0.8.6/src/tree.rs#L580-L599)
checks a child byte before looking up a static edge and retains skipped
alternatives for backtracking. In the existing Align scaling corpus, siblings
share the first byte (g0 through g7 and res0 through res7). Try a final-byte
test and compare against a length-only control. Treat byte equality as
permission to compare, never as evidence of a match.

## Implementation closure

| Boundary | Invariant | Owner |
| --- | --- | --- |
| Formation and layout | Keep one tree with 12 i64 columns, cap and counts unchanged. Store up to two trailing bytes alongside the prefix/pattern selector, with zero for empty. Preserve the selector on every read, including startup deduplication and grouped routes. | Grouped and ungrouped edge probes, apps_web_router |
| Selection | No byte load from empty segments. Check exact label equality after every tag hit, including same length, same trailing bytes, and UTF-8. Keep chains in registration order. | Shipped web_router scaling rows, same-suffix hit/miss and non-ASCII cases |
| Control and method | A static dead end still permits parameter then wildcard recursion. A successful static match keeps its method preference, including 405. Leave segment discovery, input validation, empty path, startup validation, and all method chains unchanged. | apps_web_router, apps_web_validate, apps_web_serve, private edge probes |
| Ownership | Only bounded integer metadata and reads of existing borrowed slices. No new allocations, argument moves, nulling, owner replacement, drop, public types, FFI or compiler behavior. | Source inspection and identical tree lengths. |
| Measurement | Compile identical runtime-selected kernels and the package with the release compiler, baseline CPU. Alternate arms in one process and check accumulated indices for each call. Include startup and teardown once per batch and measure setup separately. | Local script and per-shape medians |

## Result

Keep the last two segment bytes, left-padded with zero for an empty or
one-byte segment. Place the resulting 16-bit integer in bits 1 through 16
of the existing selector. Keep bit zero for prefix vs pattern. Compare
before resolving the complete route. Full equality after a tag hit handles
collisions, including the zero padding. Neither parsing nor byte views
require the sampled suffix to be valid UTF-8 by itself. The existing
sibling walk stays linear in the sibling count.

Use the package and [web_router](../../bench/web_router/README.md) kernel
from 79097baa with the local release compiler including Plan 318. Compile
with baseline CPU on an Apple M1. Link each kernel against the same release
runtime. Add separate runtime-selected routes and compare the exact
accumulated index against the expected result before recording timings.
All 48 paths and methods agree in all tested variants, including grouped and
ungrouped routes, empty segments, Unicode, static dead ends, parameter and
wildcard fallback, method rejection and duplicate paths with two methods.
Extend the driver linear oracle with same-tag hits and misses, empty and
Unicode segments. The extracted four-unit test checks per unit and prints
zero differences when run.

The first comparison used two warmup rounds and ten measured rounds of
120,000 lookups. Rotate and reverse the arm order. The first byte alone
did not help the shared-prefix scaling case. Length alone also failed to
distinguish siblings there. In nanoseconds of thread CPU per lookup,
the 128-route tail took 181.87 unfiltered, 182.07 using the first byte,
180.45 using length, 87.57 using the last byte and 92.54 using both ends.
The 16-route tail /settings took 66.39 unfiltered and 65.15 with the last
byte, as many plural nouns end in s.

A separate comparison used two warmup rounds and twelve measured rounds
of 200,000 lookups with the same rotation. The table reports medians by
arm, with one tree build and release amortized across each batch. The ratio
is the median of the twelve paired last-two vs original CPU ratios.

| Table and request | Original ns | Both ends ns | Last two ns | Ratio |
| --- | ---: | ---: | ---: | ---: |
| Six routes, /v1/models | 32.96 | 32.66 | 32.35 | 1.00 |
| Six routes, /v2/nope | 21.69 | 13.25 | 12.18 | 0.58 |
| Six scaling routes, /api/g0/res0 | 53.58 | 57.25 | 54.20 | 1.05 |
| Six scaling routes, /api/g0/res0/42 | 84.61 | 79.09 | 88.15 | 1.07 |
| Six scaling routes, /api/g7/res7 | 83.88 | 64.16 | 65.99 | 0.78 |
| 128 routes, /api/g0/res0 | 48.63 | 50.01 | 48.48 | 1.02 |
| 128 routes, /api/g7/res7 | 133.98 | 63.40 | 63.60 | 0.48 |
| 128 routes, /api/g7/res7/42 | 142.77 | 73.15 | 76.60 | 0.54 |
| 128 routes, /api/zz/nope | 69.77 | 33.10 | 32.82 | 0.47 |
| 128 flat, /r0 | 20.51 | 20.65 | 22.51 | 1.03 |
| 128 flat, /r127 | 490.76 | 264.88 | 268.65 | 0.55 |
| 32 same ends, /k31x | 196.70 | 197.52 | 70.80 | 0.37 |
| 32 same ends, /k99x miss | 190.56 | 189.19 | 66.76 | 0.35 |
| 16 mixed nouns, /settings | 78.61 | 44.63 | 45.22 | 0.55 |
| Static dead end to parameter, /foo/alt | 74.40 | 48.02 | 48.81 | 0.66 |
| UTF-8, /雪 | 30.13 | 21.24 | 23.38 | 0.81 |
| Empty segment, /foo//more | 65.12 | 47.28 | 47.30 | 0.73 |

The 128-route static tail resolves three full labels instead of seventeen.
Some early hits pay for computing the tag. Shared two-byte suffixes
still require a full comparison on every collision. On 20 zero-lookup
samples, median startup and release was 1.117 vs 1.094 ms at 128 routes
and 2.40 vs 2.38 µs with six. Router object __TEXT grew from 14,864 to
14,904 bytes. Adjacent Mach-O symbols put tree_walk at 916 vs 952 bytes
and build_tree at 2,572 vs 2,576. The cleaned source produced byte-identical
objects to the timed candidate. Local CPU conditions varied across runs.
No claim about an HTTP server or worst-case dispatch time follows.

In a four-arm follow-up, also filtering during tree construction
changed median setup and release from 956 to 965 µs for 128 nested
routes and 426 to 403 µs for 128 flat routes. A further branch to
skip tag extraction on nodes without static edges gave mixed lookup
results. Keep the simpler lookup-only filter. The package still builds
and uses the tree within the same process. No persisted tree changes.
