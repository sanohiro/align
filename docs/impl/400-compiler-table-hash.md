# Hash of the compiler's tables

The compiler kept its tables in standard hash maps, whose SipHash protects a
server from chosen keys. A compiler reads one program which its user chose, and
rustc uses a plain hash for the same reason. In align-pipeline's main program
12 % of the compile samples were in hash tables, most of them in the access
analysis of MIR producers, whose keys are a value number with a short path.

`align_hash::HashMap` and `align_hash::HashSet` are the standard tables with
`TableHasher`. It folds each integer into the state with one 128-bit
multiplication, the mixing step of wyhash, and hashes byte slices with wyhash.
`align_sema`, `align_mir`, `align_codegen_llvm`, `align_driver` and
`align_interface` use these types everywhere. They replace the private hasher of
the escape analysis, which hashed every integer as a byte slice.

The hash has no random key, so iteration order now repeats from run to run.
Nothing may depend on it, as before: the order used to differ in every process.
The persisted keys and fingerprints use their own hashes and do not change.

| Boundary | Owner |
| --- | --- |
| Buckets and tags of small, shifted, paired, long and text keys; field order | `table_hash_spreads_small_keys_and_separates_fields` |
| Joins and sharing in the escape state | `escape_fact_map_joins_and_shares_payloads` |
| Same objects and diagnostics | The consumers below, and the driver targets |

## Decision

Keep. Apple M1, `emit-obj` with the release profile, user seconds, alternating
runs. Objects and diagnostics were identical.

| Program | Before | After |
| --- | ---: | ---: |
| align-pipeline main program | 20.7 | 19.0 |
| align-llm main program | 16.5 | 14.5 |
| align-media `gpu-owner` | 5.2 | 4.8 |
