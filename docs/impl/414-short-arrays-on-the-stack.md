# Short arrays in a field stay on the stack

A record with three short arrays took 426 ns to decode, and 44 % of the samples of 100 such
rows were in the allocator. An array of scalars or of borrowed strings in a field was staged
in a vector which grew from nothing: three numbers cost one allocation and two
reallocations before the copy into the allocation of the result. A root array has been
staged on the stack since [plan 298](298-json-runtime.md). Each element of a field also
went through the generic field writer with a descriptor made up for it.

## Rule

| Boundary | Rule |
| --- | --- |
| Staging | A field stages as a root does: 64 bytes of scalars or eight string views on the stack, then a vector. The root had 32 bytes. |
| Elements | A field reads its elements with the typed readers of the root (`decode_scalar_elements` since [plan 415](415-json-numbers-in-one-pass.md)). |
| Publication | Unchanged: one exact allocation after the closing bracket, none for an empty array. |
| Element tags | The element of a field must be one of the tags a root array accepts, or a borrowed string. A descriptor outside that set, which the compiler never emits, is now refused even for an empty array; before, it was judged element by element. |
| Not changed | Accepted text, values and errors. Arrays of owned strings, which had four on the stack. A second pass to count the elements, which plan 298 found slower for long arrays. |

## Owners

`json_string_array_root_grammar_and_cleanup` decodes each kind of array at its limit and one
element above it, as a root and in a field, and counts the allocations of the staging: none
at the limit, one above. It fails with a limit of 56 bytes or seven views. It needs the
`alloc-count` feature; without it `json_decode_array_inline_and_spill_bytes` compares every
element of an array of each element loop, of borrowed and of owned strings around the limit
and beyond the first growth of the vector, as a root and in a field, and expects nothing
published when text follows the array. Its neighbouring elements differ, so it fails when
the element which leaves the stack is dropped or put after the others.

A temporary test compared 600,000 results with the runtime before: twelve element types,
25,000 arrays each of 0 to 140 elements with values at the limits of every width, other
tokens and edited bytes, decoded in a field and as a root. Status, count and every byte
agreed; 313,438 were accepted.

## Decision

Keep. Apple M1, release build, best of 10 runs, the versions alternating.

| Case | Before | After |
| --- | ---: | ---: |
| Record of three arrays of 2 or 3 elements | 426 ns | 233 ns |
| 100 rows, each with an array of 3 strings and one of 3 floats | 26.8 us | 17.0 us |
| Record with an array of 1,536 `f64` | 48.9 us | 45.3 us |
| Record with an array of 1,536 `f32` | 47.8 us | 47.3 us |
| Root array of 16 `f64` | 433 ns | 397 ns |
| Root arrays of 3 `f64`, 1,000 `i64`, 1,000 strings | 106 ns, 10.4 us, 15.9 us | the same |
