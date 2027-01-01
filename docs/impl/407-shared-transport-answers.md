# Share the target's answers about aggregate transport

`return_transport.cpp` asks LLVM how a signature is passed: it lowers a call with
that signature and reads the size of the call frame. The answers were kept per type
and per module. Modules are compiled in contexts of their own, and records which
differ only in name are different types, so the align-llm main program asked 45,845
times about 1,399 different structures. This was 2.9 % of its compile profile.

## Rule

| Boundary | Rule |
| --- | --- |
| Key | Target triple, CPU, features, data layout, ABI name, float ABI, relocation and code model; calling convention; function attributes; each type with its attributes. |
| Types | Written by structure: field, element and packed layout. Names are left out, since two contexts can give one name different layouts. Types in attributes such as `sret` are written the same way. |
| Other types | A type without such a description is asked about each time. |
| Answer | Which parameters go to memory, and whether the result does. Sizes and alignments still come from the module's own types. |
| Refusals | Not stored. The checks on unsupported signatures run for a stored answer too. |
| Threads | Packages are emitted in parallel, so one lock guards the table. The target is asked outside it. |
| No size rule | The target still decides; no threshold is written down. |

**Current rewrite:** [plan 451](451-one-module-for-returns.md) removed the clone, and with it what is
said about it below.

The rewrite first runs on a clone, so that a refusal leaves the module as it was
(plan 71). Replacing copies of large aggregates (plan 403) refuses nothing, so it no
longer runs on the clone. The module is still verified after it.

The owner is `equal_type_names_in_two_modules_keep_their_own_transport`; the other
tests of `return_transport.rs` now also meet stored answers.

## Decision

Keep. Apple M1, `emit-obj` with the release profile, user seconds, alternating runs.
Objects and diagnostics are identical.

| Program | Before | Shared answers | Also without the copies on the clone |
| --- | ---: | ---: | ---: |
| align-llm main program, all units | 42.6 | 41.4 | 41.1 |
| align-pipeline main program | 17.0 | 16.9 | 16.7 |
| align-media `gpu-owner` | 3.42 | 3.43 | not measured |

Cloning, verifying and destroying the preflight module remains, about 2.5 % of the
profile. It carries the promise of plan 71 and was left alone.
