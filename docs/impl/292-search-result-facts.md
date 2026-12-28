# Integer Option projections and search bounds

R109 counts signed branches across an entire application. A search miss
must still be distinguished from a hit. The removable cost here is
reconstructing the successful integer byte by byte and then checking its
range again. In an LLVM 22 reduction of the trace scanner at
`525be941`, forwarding the integer with a sign test leaves 45 direct
range failures. A single unsigned hit test on nonempty literals removes
ten of them and drops the instruction count from 10,750 to 10,697. Keep
the scalar identity and the comparison together.
[Plan252](252-tagged-option-joins.md) owns tagged completion.

## Implementation closure matrix

| Boundary | Rule and owner |
| --- | --- |
| Formation | In LLVM lowering, record a scalar projection only for integer Options whose exact integer payload already exists before branching, from checked add/subtract/multiply or a string search. Check MIR input, result and width. Refuse a mismatched search operand or payload before extraction. Test malformed producer and consumer types in the codegen owner. No change to HIR, MIR, language or runtime signatures. |
| Publication and use | Keep the completed aggregate, frozen fields, tag test and both control edges. Forward only the exact immutable MIR result to its direct by-value OptionUnwrap, never a slot, different value, aliased borrow, load, phi, call or replacement. The producer dominates the ordinary use. Pass the same defined scalar to construction and projection. No speculative access, new pointer or read of inactive storage. Existing Option tests cover escaping aggregates, loop reuse, early return, match, else and tagged joins. No change to moves, nulling, Drop, errors, map_err or cleanup. |
| Search contract | Find, rfind and find_any return a defined signed i64, -1 for absence on valid inputs. A find_any hit or a match of a proven nonempty literal starts strictly inside the same haystack. Compare the position to that haystack length as unsigned for the actual hit decision. The unsigned maximum sentinel never passes, even for a raw negative length. Preserve both tag outcomes. Never infer a match width from the delimiter set or emit `llvm.assume`. |
| Cost | Keeping the length live across the call can force a spill. Only consider the unsigned form in functions with a bounds or range failure call in MIR. Check this once on demand. This is a cost filter, never the proof. The codegen owner covers a standalone sentinel fallback, a stored Option and indexed consumers. |
| Defensive boundaries | For substrings, use the unsigned decision only with a private nonempty byte literal whose length fits target isize. Nonpositive, null or oversized needles at the runtime boundary can behave like empty strings. Keep the signed tag test for the general case. Only use the -1 lower bound for rfind when the needle length is known positive or the haystack length is known nonnegative. An empty needle can return a raw negative haystack length. Keep UTF-8, other-base and unproven end checks. |
| Acceptance | Codegen search and checked-integer owners check promoted direct use, a stored result, signed/unsigned widths, exact predicates, malformed operands and retained traps. Driver m5, str_find_any, checked_arith and owned_tagged_payloads cover native results, absence, empty and multibyte inputs, overflow, imports, generics and loop reuse. Compiler identity separates cached objects. No new allocation in the generated program. Inspect release objects and compare the linked arm64 images at the two Plan282 revisions, keeping elapsed time and sign counts separate from correctness. |

## Record lengths

The same application loses the nonnegative count when reading a whole
record field. Apply [Plan275](./275-compiler-followup.md) at the existing
read, including the dynamic header read for retained indexed field views.

| Boundary | Rule and owner |
| --- | --- |
| Representation | Resolve the declared field through the physical permutation. Split only the existing two-word length whitelist and matching result type. A signed scalar or a JSON node never earns this fact. The loop_facts G1 record, JSON and borrowed-header controls check the exact scalar range, unchanged alias facts and fixed count. |
| Access and lifetime | Load both words at the original read, with no header caching, alias class or extra payload read. Keep indexed place validation, the outer trap and fixed field addressing. Driver indexed_field_views, indexed_array_field_copy_reads and indexed_array_field_length cover malformed evidence, imports, generics, early exits and control joins. There is no change to owner formation, moves, replacement, source retirement, cleanup, returns, layout, allocation, serialization or per-unit identity. Measure with the same linked images below. |

## Native probes

Compared with `9b616bd5` on Apple M1 with LLVM 22.1.8, 2026-12-28.
Export four functions together with `emit-obj --profile release
--target-cpu baseline`. The combined Mach-O `__text` shrinks from 364 to
260 bytes. Both the range and UTF-8 failure imports remain. The two-byte
separator requires more than the single-byte fact. Using an unsigned
comparison even without a consumer would raise the total to 292 bytes.
The signed check plus the -1 lower bound lets the standalone last-colon
function tail-call the runtime directly. The equality probe includes [Plan291](291-string-equality-guards.md).

| Function | Operation | Before (ns) | After (ns) |
| --- | --- | ---: | ---: |
| split_after | Find comma-space and return the suffix byte count | 8.262 | 8.280 |
| last_colon | Return the last colon's byte position | 6.245 | 6.163 |
| advanced | Checked signed i64 addition followed by wrapping increment | 2.318 | 1.637 |
| equal | Compare dynamic byte strings | 3.022 | 2.479 |

Search misses and addition overflow return -1. Check the exports against
C reference results for 16 short ASCII strings, including empty input,
misses, repeated separators and a trailing separator, plus signed overflow
in both directions. Time 2,097,152 calls per function per sample, cycling
through the strings, comparing position `i % 16` with `7*i % 16`, and
adding 1 to the iteration counter. Discard one warmup pair. Report median
thread CPU time per call from ten alternating pairs with matching
checksums. These measurements include call overhead.

## Linked arm64 replay

Follow the [Plan282 procedure](282-single-use-predicates.md#linked-arm64-replay)
on the same machine and source revisions. Compare `9b616bd5` with
Plans 291 and 292 together. Restrict the following counts to Align
functions. Count bit-63 branches on x registers and direct calls to
the two failure routines separately.


| Source | Bit tests | Bounds failures | Range failures | UTF-8 failures | Instructions |
| --- | ---: | ---: | ---: | ---: | ---: |
| `525be941` | 1,040 → 800 | 959 → 939 | 576 → 563 | 283 → 289 | 751,393 → 748,962 |
| `6958b50e` | 971 → 736 | 879 → 860 | 558 → 544 | 270 → 275 | 715,219 → 712,786 |

These are static sites, including inlined copies. On `525be941`, 309
bit tests occur in functions without a direct branch or call to either
bounds or range failure. Of all 800 tests, 77 test the return register
immediately after a metadata lookup that can return -1 for a missing
key. This count includes application decisions. The original R109 target
below 100 remains unmet. No inference timing or GPU claim follows.

For each source and compiler the cold and warm builds produced identical
executables, with all 229 or 213 frontend and object cache hits on the
warm pass. The 505 or 495 ordered warning lines, help and version output
matched across compilers. Cold builds overlapped other work. No compilation
speed comparison is inferred.
