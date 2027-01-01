# Builder headers beside any operation

[Plan 375](375-builder-header-operand-audit.md) let a local builder keep its header in the
frame beside the operations of a list, because their operands were known. Any other operation
boxed every builder of its function: JSON, templates, files, writers, processes, the clock.
That was a small loss while only the header was at stake. With its text in the frame too
([plan 419](419-local-builder-storage.md)) it is one allocation for the header and one for
each doubling of the text.

`operand_inputs` already enumerates the operands of every MIR statement and terminator. The
macro which declares the types emits the traversal, so a new variant or field cannot be left
out. The list is not needed.

## Rule

| Boundary | Rule |
| --- | --- |
| A header among the operands of a statement or terminator | The slot of that header is boxed; no other is. |
| The one place where it may stand | The builder operand of an operation whose runtime entry uses the header and does not retain it, and the store of the constructed header into its own slot. `log.*` with a builder joins these: its entry reads the text, as the entries for a writer and a file do. |
| The same header in a second operand of such an operation | Boxed. The place is compared by identity, not by value. |
| Everything else | As before: a load which nothing consumes, a second store, an alias and a call reject the slot. Another value of a builder type rejects every slot of that type in the function. |

`audited_operands` and the seven arms which listed operands by hand are gone.

## Closure matrix

| Cell | Owner |
| --- | --- |
| An operand directly, in a list, in an option, in a piece of a template, beside the builder; for the constructed value, the loaded header and a borrowed place | `stack_header_audit_rejects_only_the_wrapped_builder`. Its fixture now consumes the load: before, the unconsumed load rejected the slot in every case and the operands were not tested. |
| Statements other than a definition, and terminators | the same |
| Operations without operands leave both headers | the same |
| Each of the nineteen operations with a builder operand leaves the header in the frame | the same, with each as the only consumer of the load |
| A header given to user code, `?`, loops, early return, recursion | `stack_headers_survive_ordinary_operations`, `stack_headers_across_fallible_loops`, `builder_storage_in_the_frame_matches_a_boxed_builder`, which writes two builders to a writer from the frame |
| Per-unit compilation, artifacts, interfaces | A decision of code generation within one function; the 121 driver targets |

A slot number in an operation, such as the one a decoder fills, names no builder. The
operations which do reach the slot of one by its number are a load, a store, a drop and the
two which null it for a drop flag; none of them passes the header on.

## Decision

Keep. Raw release IR of 51 modules of the five consumers:

| Headers | Before | After |
| --- | ---: | ---: |
| `builder`, boxed | 115 | 15 |
| `builder`, in the frame | 565 | 665 |
| `array_builder`, boxed | 312 | 86 |
| `array_builder`, in the frame | 448 | 674 |

The rest meet one of the remaining conditions. Apple M1, release build, best of six runs, the
versions alternating:

| Case | Before | After |
| --- | ---: | ---: |
| A text of 60 bytes beside `json.encode` of a record of two fields | 129.8 ns | 87.9 ns |
| The seven other cases of plan 419 | | within 0.6 % |
