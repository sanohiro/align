# Command-line startup work

Plans [121](121-command-line-text-admission.md), [181](181-cli-float-occurrences.md)
and [206](206-cli-argument-slices.md) own the contracts. At `d4d46791`, native
entry scans argument lengths twice. The parser searches two tables per
explicit option and scans the accumulated values for every default. Media's video command
registers 21 flags. Voice and LLM also use native argument admission.

## Implementation closure matrix

| Boundary | Invariant and owner |
| --- | --- |
| Native entry | Keep the first 32 checked lengths on the stack. Validate all entries in order before allocating or publishing, including any uncached tail. Fill headers with the same borrowed pointers, using the existing stable C strings for tail lengths. Runtime `args_tests` checks both sides of the cutoff, pointer and byte identity, late invalid input, canonical empty/error output and allocation/free parity. Driver `main_abi` and `argv_text` cover wrapper order and pre-body rejection. |
| Registration and lookup | Reject every nonfinite float default, including shadowed ones, before argv access or table allocation. Use the first matching registration for each input and a 64-bit name filter with exact confirmation when filling defaults. Keep the command unchanged for usage and reuse. Resolve each option once into its own slot. Runtime `cli_admission_tests` crosses filter collisions, duplicate names and kinds, absent flags, repeated values, checked count overflow, numeric grammar, NUL and nonfinite precedence. `cli_usage_tests` owns registration order. |
| Construction and errors | Allocate the parsed table after the first accepted option or at default-only completion. Use one slot per registration during parsing. Compact in place while copying each distinct name and omitted default on success. Request a capacity reduction if duplicates leave fewer than half the slots in use. Invalid input publishes no owner and drops accumulated values. Parsed retains no references to input or scratch. Existing getter errors and borrowed views remain unchanged. Runtime `cli_` and driver `m10_cli` cover grammar, error paths, lookup and owner lifetime. |
| Control and identity | No changes to FFI, effects, entry signatures, Move, nulling, Drop, replacement, interface or cache format. Driver `argv_text`, `cli_argument_slices` and `cli_admission` cover generics, imports, array/slice spans, whole/per-unit execution, cache replay, eager exits, joins, loops and Result propagation. The existing runtime fingerprint covers source changes. |
| Performance | Compare matched release builds on small and representative argument lists and registration sets. Separate native argument processing and CLI work from whole-process launch time. No portable timing threshold. |

The implementation review identified an odd-capacity rounding error. Round
half the capacity up before comparing. The collision test checks the retained
capacity, including three registrations of one name.

## Local results

On Apple M1, macOS, Rust 1.96.1, compare the release runtime at `d4d46791`
with the candidate. A native probe alternated seven pairs of runs and
checked argument headers, default and explicit values, and occurrence
counts. The video-shaped command registered 14 string, 5 integer and 2
Boolean flags. The mixed case supplied 12 options in 18 argv entries.
Parser timing includes parsed cleanup. The full path also builds and frees
argv and command, registers flags and reads each value and occurrence count.
Each row shows the median nanoseconds per call.

| Case | Calls per run | Baseline | Candidate |
| --- | ---: | ---: | ---: |
| argv, 1 entry | 300000 | 23.72 | 22.88 |
| argv, 3 entries | 180000 | 53.46 | 48.16 |
| argv, 21 entries | 60000 | 304.75 | 252.95 |
| argv, 257 entries | 4200 | 2352.86 | 2250.48 |
| argv, 3 entries with 8 KiB UTF-8 | 5200 | 4145.19 | 3731.15 |
| Parse 2 flags, mixed | 100000 | 133.51 | 130.70 |
| Parse 21 flags, defaults | 20000 | 964.80 | 643.40 |
| Parse 21 flags, mixed | 13000 | 1426.77 | 1011.77 |
| Full path, 2 flags, mixed | 48000 | 340.19 | 351.02 |
| Full path, 21 flags, defaults | 5500 | 3214.55 | 2759.09 |
| Full path, 21 flags, mixed | 4800 | 3887.50 | 3309.79 |

The small full-path control was 3.2% slower. A separate driver linked the
same Align command object to each runtime and checked successful completion
for 300 alternating warm-cache pairs. Native spawn through wait had medians
of 2.711 and 2.765 ms respectively, with a paired median difference of
−0.021 ms. The measurements establish a reduction in CLI work for the
21-flag case. They establish no whole-process startup improvement.
