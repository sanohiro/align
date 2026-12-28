# Build argv pointers only at the native call boundary

[Rust's CStringArray](https://github.com/rust-lang/rust/blob/1.96.1/library/std/src/sys/process/unix/common/cstring_array.rs#L13-L19)
reserves space for the terminating null. Align already has separate owned
command strings. Keep those owners and make a borrowed pointer list once
at launch. Today the marshaller also collects pointers and grows that
vector for the sentinel even where the caller immediately discards it.

## Closure matrix

| Path | Invariant | Owner |
| --- | --- | --- |
| All constructors | Keep range, UTF-8, empty command, nonempty argv, explicit argv[0], empty argument, interior NUL and error order per [native process contract](49-native-process-contract.md). Partial construction drops the same strings. No pointer list on validation failure. | `process_spawn_bad_args`, `m11_process_command`, malformed native probes |
| Spawn, command, verified image | Move owned C strings alone into the same Command. No borrowed argv pointer survives construction. Preserve descriptor duplication and cleanup, unsupported-platform checks, launch and replacement. | `m11_process`, `m11_process_command`, `m11_process_verified` |
| Prepared | Use one shared helper to borrow the ordered pointers from Command, with room for one null. A slice of CString elements fits the extra pointer count. Derive before any child creation. Command stays live and unchanged through spawn. No change to environment, PATH, actions, child code, cleanup or retention. | `prepared_target_search_and_environment`, `prepared_path_allocation_probe`, `spawned_child_gets_the_argv_including_argv0` |
| Current process | Keep both CString owners live across execvp. Use the same terminated list, casting only at the existing extern declaration. Read errno before any Drop on failure. Success replaces the process. | `process_exec_failure_returns_errno`, `m11_process`, direct pointer and terminator check |
| Resources | Alternate release command creation and Drop for short, media and long argv. Check allocation, resize, byte requests and frees separately. Time excludes process launch. | Native command probe and prepared-path owner |

Private runtime implementation only. No change to public signatures,
compiler control flow, serialized data, library identity or cache keys.

## Local result

Keep both changes. With 16 alternating release pairs on macOS arm64,
constructing and freeing a 14-argument probe command took 499 to 441 ns
and a 22-argument decode command took 709 to 633 ns (per-arm medians).
Each of seven valid shapes lost one allocation and one resize. The two
media shapes requested 336 and 528 fewer bytes respectively, with the
same live command bytes. All eight malformed inputs still aborted with
the expected diagnostic. The command probe's linked text shrank by 516
bytes. These figures exclude child launch, argument construction in the
caller and the cost of the invoked tool.
