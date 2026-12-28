# Bounded compiler identity and contiguous cache reads

Plan21's exact compiler image identity is required for both cold and warm
builds. Reading the entire compiler into a Vec faults in private pages and
then scans a working set larger than many data caches. Reuse the existing
length-checked Hash128Stream over one 64 KiB window. Let its two hash lanes
consume complete 48-byte blocks from each input chunk in place. The small
cross-chunk residue, final 16-byte window and exact-length checks stay intact.

| Boundary | Acceptance |
| --- | --- |
| File identity | One open of /proc/self/exe on Linux, current_exe on macOS as before. Same descriptor supplies metadata and all reads. Only a nonempty regular file with representable size qualifies. Read to EOF, retry Interrupted, disable reuse on error, excess or short input. Existing per-process memoization and non-shareable fallback. Cache compiler identity tests cover successful, interrupted, changed-length, unreadable and disabled cases. |
| Byte equivalence | No change to algorithm, seed, byte order, schema or cache namespaces. Previously buffered bytes complete before a direct run. Fold lanes exactly once at the end of the 48-byte prefix. Preserve direct and split boundaries with the existing align_hash reference matrix and the driver's real multi-window tests. Only bytes borrowed during update are read, no retained views or unsafe code. |
| Behavior | No dependence on profile, unit, PGO, ThinLTO or packaging. No change to emitted code, diagnostics, ownership, allocation in the generated program, or CLI. Compare copied and streamed identities and record cold/warm elapsed time and peak memory locally. |

On Apple M1, a standalone release probe read the 16,282,720-byte local
compiler and computed two hash lanes, either by loading the entire file
or by streaming through 64 KiB. All 33 digest pairs matched. Eleven
iterations per configuration gave the following medians, with concurrent
compiler activity. The input, hash algorithm and seeds were held fixed.

| Path | Time (ms) | Process peak RSS (bytes) |
| --- | ---: | ---: |
| Whole file | 6.008 | 18251776 |
| Previous stream | 13.041 | 1933312 |
| Direct blocks | 4.584 | 1933312 |

This isolates image reading and hashing. Normal compilation has additional
memory and time costs. The primary bound is independent of image length.
