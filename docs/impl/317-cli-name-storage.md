# Parsed CLI name storage

[Plan 274](274-cli-startup.md) clones one name per distinct flag. The video
command registers 21 unique names totaling 194 UTF-8 bytes. Copy the names
once into a single private byte vector after resolving duplicates. Moving
the names would break command reuse. Sharing them by reference count would
depart from [Plan 206](206-cli-argument-slices.md)'s independent copies.

## Implementation closure

| Boundary | Invariant and acceptance |
| --- | --- |
| Admission | Keep registration, nonfinite-default precedence, argv bounds, lookup, checked occurrence counts and error cleanup. No name payload allocation until parse succeeds. Exercise `cli_admission_tests` and `cli_usage_tests`. |
| Compaction | Store registration indices and lengths for the unique prefix. Check exact equality on filter hits with equal lengths. Keep the first registration, last supplied value and default order. Check total byte length before allocation. Convert indices to byte offsets before publication. Only distinct names contribute storage. `cli_collisions_preserve_first_registration_and_last_value` checks order, duplicates, embedded NUL, empty, Unicode, long names, exact byte coverage, repeated parse and independent Drop. |
| Lookup and ownership | Compare lengths before slicing. No self-reference or retained input. Keep values and their views unchanged. The same opaque handle owns both vectors and drops them together. No ABI, type, validation, move, nulling, replacement, branch, join, early return, generic, interface or cache changes. Driver `m10_cli`, `cli_argument_slices` and `cli_admission` own source, whole/per-unit and imported behavior. |

## Exploratory comparison

Rust 1.96.1 -O, Apple M1. Extract the private parser into a safe Rust probe
with slices and boxed return values. Skip FFI checks and argv construction,
use no float flags. Verify all values and occurrence counts before timing.
Compare parse and destruction alone with registration, parse, two lookups
per key and destruction together. Use the video command's 14 string, five
integer and two Boolean flags, with defaults or 12 options in 18 argv
entries. Alternate eight fresh single-threaded subprocess pairs after warmup.
Measure median child user plus system CPU ns per call, including amortized
launch and verification. This does not measure application startup.

| Work | Calls per process | Original | Packed |
| --- | ---: | ---: | ---: |
| Two flags, parse | 76,000 | 163.4 | 152.5 |
| Two flags, full | 28,000 | 368.7 | 359.0 |
| 21 flags, defaults | 11,000 | 827.4 | 592.1 |
| 21 flags, mixed parse | 9,500 | 1,196.8 | 989.9 |
| 21 flags, full | 3,500 | 3,142.3 | 2,930.0 |
| 21 flags, lookup only | 15,500 | 618.7 | 606.4 |

A separate exploratory run of the packed algorithm before the isize bound
showed less change in the mixed full path (3,141 to 3,075 ns) and a small
lookup cost (641 to 649 ns). On uniform ASCII key lengths of 15, 16, 17
and 256 bytes, the checked full path took 4,576 / 4,498, 4,518 / 4,372,
4,298 / 4,154 and 8,438 / 8,110 ns respectively. With 22-byte multibyte
names it took 5,075 / 4,837 ns. Replacing the video keys with equal-width
keys deliberately increases comparisons.

The 21-flag case requests one 194-byte name buffer in place of 21 separate
buffers totaling 194 bytes. From layout and capacity, the parsed shell and
table together request 1,056 bytes instead of 1,200. The shell grows from
24 to 48 bytes and each entry falls from 56 to 48 bytes, so a two-entry
result costs eight bytes more before allocator rounding. The command stays
48 bytes and each flag stays 56 bytes. All have alignment eight. These values derive
from Rust layouts and capacities before allocator rounding.

A [small-string](https://github.com/rust-analyzer/smol_str/blob/v0.3.2/src/lib.rs#L451-L478)
trial used safe enum storage with 22 inline bytes and boxed long strings.
It reduced mixed parse time from 1,192 to 924 ns but lookup rose from 614
to 771 ns and full cost for 23-byte names rose from 4,491 to 4,777 ns.
A 16-byte cutoff moved that penalty to shorter names. Keep the registration
storage unchanged.

## Linked runtime comparison

Use the same video command names and types as above. Register four
nonempty string defaults, integer defaults of 3 and false switches.
The mixed run supplies five separate string values, five attached
values and both switches. Use the first two string flags for the small
control. Check the sum of occurrence counts, numeric and Boolean values
and string lengths, including a read after freeing the command.
Each binary links one release archive with dead
stripping. Both include [the UTF-8 change](316-utf8-lossy-runs.md).
Measure median thread CPU ns per call over 16 alternating pairs after
two warmups. Use 3,500 calls per batch for parse with parsed cleanup
or read, 1,500 for the full registration, parse, lookup and cleanup.

| Work | Original | Packed |
| --- | ---: | ---: |
| Two flags, mixed parse | 185.32 | 166.02 |
| Two flags, read | 25.25 | 28.17 |
| Two flags, full | 402.72 | 368.00 |
| 21 flags, defaults | 633.99 | 443.14 |
| 21 flags, mixed parse | 932.79 | 712.77 |
| 21 flags, read | 532.97 | 567.88 |
| 21 flags, full | 2,880.88 | 2,720.96 |

Each read queries both occurrence count and typed value for every
name. Repeated lookups cost more in isolation. An alternative using
`get(start..end)` took 583 ns for that 21-flag control against 584 ns
with the selected indexing in a separate run. Keep direct indexing.
The linked probe grew by 160 bytes of Mach-O text. The reduced number
of name allocations and lower full-path cost favor packing for one
parse and one read of each option.
