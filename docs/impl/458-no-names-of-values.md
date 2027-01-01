# No names of values in LLVM

Candidate 3 of the [survey](456-survey-of-real-programs.md#3-no-names-of-values-in-llvm).

LLVM keeps a string for every named instruction, block and argument, and makes a new unique one for each copy which a
pass creates. An object holds none of them. rustc
[drops them](https://github.com/rust-lang/rust/blob/ded5c06cf21d2b93bffd5d884aa6e96934ee4234/compiler/rustc_codegen_llvm/src/lib.rs#L389-L434)
unless somebody reads the IR.

## Rule

| Output | Names of values | Where |
| --- | --- | --- |
| Objects: units, tests, the test harness, profiles | none | `object_context` in `align_codegen_llvm` |
| Bitcode for ThinLTO: units, functions, support | none | the same |
| Objects of the ThinLTO backend | none | `align_thinlto_backend` in `thinlto_shim.cpp` |
| `emit-llvm`, `explain-opt` | kept, people read them | `Context::create` as before |

Names of functions, globals and types are not concerned. Nothing in the code generator finds a value by its name. The
message of the verifier, and the module which `ALIGN_DUMP_IR` prints with it, number the values. `emit-llvm` builds the
same module with names.

The rule reads no environment. ThinLTO puts a hash of the bitcode, names included, into the symbols which it promotes
(`name.llvm.hash`), so output depends on the names there. A first form kept them under `ALIGN_DUMP_IR`, which no cache
key holds, and a cache filled that way gave other objects to later builds.

## Measurements

align-llm from nothing, `ALIGNC_CACHE=off`, Apple M1, `trials/build_switches.py`, plan 457 before and this after:

| | Before | After |
| --- | ---: | ---: |
| Instructions, thousand million | 341.9 | 336.3 |

The 29 objects of align-pipeline are the same bytes with `release`, `small` and `fast`, and so is a program of two
units with `--thin-lto`. The objects of that program are not: their promoted symbols have another hash. Peak memory was
306 to 336 MB before and 287 to 297 MB after, too close to its spread to count.

## Owners

`g3_counted_fact_reaches_per_unit_and_function_partition_codegen` read the name of the exit of a loop in bitcode. It
looks at the form now: a branch, in that function, on the equality of two 64-bit values, neither of them a constant. The library tests of `align_codegen_llvm`,
`function_thin_lto`, `thin_lto`, `thin_lto_sv`, `pgo`, `pgo_sv`, `rt_lto` and `loop_facts` pass. That names are dropped
has no owner, because no output depends on it.
