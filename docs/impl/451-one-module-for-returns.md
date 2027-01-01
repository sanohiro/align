# The module is not copied before its returns are rewritten

The rewrite of parameters and results in `return_transport.cpp` runs once for each module, after lowering. It
verified the module, copied it, rewrote the copy, verified that, rewrote the module in the same way and verified
it again, so that a refusal left the module as it was. In a profile after
[plan 450](450-questions-without-a-list.md) this took an eighth of `emit-llvm` of the main program of align-llm.

A refused module was never used. Each caller returns the error and drops the module, and no file is
written from it.

## Rule

| Boundary | Rule |
| --- | --- |
| Input | A verified module. `build_module` verifies it directly before, with the message for a defect of the lowering |
| Refusal | An error with the same messages, except that a function of another module is now named as that, and that another target is reported before it. The module may be rewritten in part, and its caller drops it |
| Well-formed | Verified after the rewrite, before the copies of large values ask analyses about it, and at the end |
| Unchanged | The rewrite itself, its order, messages and the result |

## Owner

| Cell | Owner |
| --- | --- |
| Results and parameters refused before any change, and owners of another module | `unsupported_call_edges_refuse_before_module_mutation` |
| Refused after a part is rewritten, and the module dropped then | `a_module_refused_after_a_change_can_be_dropped` |
| Another target, or only its layout or triple | `target_mismatch_and_nonlocal_materialization_do_not_guess` |
| The result | The other tests of `return_transport.rs` and all programs of the driver, unchanged |

Five changes are found: a target of which only the layout or only the triple differs, a refusal which is ignored,
no owned functions and large values left as they are. All 5,455 tests of `align_sema`, `align_mir`,
`align_codegen_llvm` and the driver pass in 346 programs. All 801 sources of the consumers give the same raw IR,
exit code and diagnostics, and the 229 objects of the main program of align-llm are the same, byte for byte.
Nothing depends on the target.

## Decision

Keep. Thousand millions of instructions, Apple M1, release profile, on a busy machine.

| Program | Command | Before | After | Change |
| --- | --- | ---: | ---: | ---: |
| align-llm main program | `emit-llvm` | 157.5 | 149.1 | -5 % |
| align-pipeline main program | `emit-llvm` | 45.2 | 42.0 | -7 % |
| align-llm main program | `emit-obj` | 369.1 | 361.3 | -2 % |
| align-pipeline main program | `emit-obj` | 117.2 | 114.1 | -3 % |

No other compiler was read for this: it is work whose result nobody used.
