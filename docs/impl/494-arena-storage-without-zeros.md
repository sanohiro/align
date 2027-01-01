# Arena storage without zeros

Every array which generated code made in an arena was filled with zeros first, and then written. The same array on the heap was not.

## Rule

`align_rt_arena_alloc` gives storage without a value, as `align_rt_alloc` does, and so does the arena storage of `csv.decode`. Its callers write
before they read:

| Caller | Why each byte which is read was written |
| --- | --- |
| `to_array` and its relatives, `partition` | The length of the result counts the elements which were written. On the heap the same code always had storage without a value |
| `to_soa` | One loop writes each column of each row. Nobody reads what lies between two columns |
| `heap.new`, a copy of a box | One store of the whole value |
| `clone_in` | One copy of the whole length |
| `csv.decode` into `soa` | Each row writes each column, or the program ends. The text has its exact size |

A task group keeps its zeros.

A runtime built with debug assertions fills the storage with `0xa5`. The driver tests link such a runtime, so each of them with an arena
holds the rule.

## Closure

| Cell | Owner |
| --- | --- |
| Each caller above | 160 files of driver tests with the filled storage, 4,160 tests: all which name an arena, without those which need a database or the network |
| Alignment, growth, sizes, reset, zeros of the class which a task group uses | The `arena`, `csv`, `json_text` and `json_doc` tests of the runtime |

## Measured

Apple M1, cycles for an element, 4,000 elements:

| | Before | Now | |
| --- | ---: | ---: | --- |
| `memory_arena_arrays` | 34.0 | 21.0 | Rust with `Vec` 42.6 |
| `to_soa` | 4.4 | 2.6 | C 2.7 |
| `group_by` of a `soa` made there | 7.8 | 6.2 | |

16 rows of `group_by` were measured twice, 53 to 47 and 48 to 56, so they say nothing. Real programs take as long as before.

## Left

`to_soa` of 16 rows takes 11.4 cycles for each and C 7.0. That is the arena itself.
