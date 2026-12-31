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
| `emit-llvm`, `explain-opt` | kept, people read them | `Context::create` as before |
| Any of the first two with `ALIGN_DUMP_IR` set | kept | A module which fails verification is printed then |

Names of functions, globals and types are not concerned. Nothing in the code generator finds a value by its name. The
message of the verifier names values by number now; the names come back with `ALIGN_DUMP_IR`, which the message tells.

## Measurements

align-llm from nothing, `ALIGNC_CACHE=off`, Apple M1, `trials/build_switches.py`, plan 457 before and this after:

| | Before | After |
| --- | ---: | ---: |
| Instructions, thousand million | 341.9 | 336.3 |
| Peak memory, MB | 312 | 297 |
| Wall, one run each, s | 11.5 | 10.9 |

The 29 objects of align-pipeline are the same bytes with `release`, `small` and `fast`, and so is a program of two
units with `--thin-lto`.

## Owners

`g3_counted_fact_reaches_per_unit_and_function_partition_codegen` read the name of the exit of a loop in bitcode. It
looks at the form now: a branch on the equality of two 64-bit integers. The library tests of `align_codegen_llvm`,
`function_thin_lto`, `thin_lto`, `thin_lto_sv`, `pgo`, `pgo_sv`, `rt_lto` and `loop_facts` pass. That names are dropped
has no owner, because no output depends on it.
