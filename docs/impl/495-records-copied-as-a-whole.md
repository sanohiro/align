# Small records copied as a whole

LLVM takes the load and the store of a record apart into one for each field. Above 64 bytes `return_transport.cpp` has long made a copy of memory of the
two ([plan 377](377-large-record-copies.md)). A smaller record with many fields cost a load and a store for each of them: 11 fields in 40 bytes
took 22 accesses, where 6 are enough.

## Rule

A load of a record which is only stored again, or read by field, becomes a copy of memory too if it has more than two fields for each 16 bytes, and if
neither side is a slot of the frame. LLVM removes a slot by taking it apart into its fields, and a copy would keep it in memory. As above 64 bytes, nothing
may write the source between the two.

The copy is a `memcpy` and no `memmove` where the destination is a fresh array which nobody else knows yet. This holds for larger records as well. LLVM
makes one copy of a loop of `memcpy`, but not of a loop of `memmove`, so `to_array` of all records needs it.

clang makes such a copy of each assignment of a struct. rustc also [copies an aggregate which does not fit in registers](https://github.com/rust-lang/rust/blob/16c1e12ad7d2c99998ff054021b22fd862b4ec96/compiler/rustc_codegen_ssa/src/mir/operand.rs#L1036-L1041)
in memory.

## Closure

| Cell | Owner |
| --- | --- |
| Many fields, few fields, a slot on either side, a write between the two, a fresh destination | `large_aggregate_copies_become_block_copies_only_when_the_source_is_unchanged` |
| The same values | `records_wide_where`, `records_wide_to_array` and `records_wide_push` of `bench/areas`, which compare with C and Rust |

## Measured

Apple M1, cycles for a record of 11 fields in 40 bytes:

| | Before | Now | C | Rust |
| --- | ---: | ---: | ---: | ---: |
| `where(..).to_array()`, half of 16 | 9.7 | 7.3 | 6.8 | 27.5 |
| `where(..).to_array()`, half of 4,000 | 3.3 | 2.2 | 2.2 | 5.0 |
| The same with new random numbers each time, 4,000 | 4.1 | 3.0 | 3.0 | 6.9 |
| `to_array()`, 4,000 | 2.5 | 2.0 to 2.5 | 2.0 to 2.5 | 2.0 to 2.5 |

No program of align-llm, align-media or align-voice has such a record in a pipeline, and none changed.

## Rejected

Writing such a record although it may not be kept, as [plan 484](484-filtered-arrays-without-branches.md) does with up to eight parts: 16 records 10.6 to 8.0
cycles, but 4,000 2.2 to 2.9 if their pattern repeats, 2.1 to 2.7 if 2 % are kept, and no gain with random ones.

## Left

`push` of such a record still goes by fields, because the call which makes room lies between the load and the store. Two ways were tried: through a slot of
the frame, and in registers of 16 bytes. For 16 records both won, 30 to 29 and to 26 cycles. For 4,000 both lost in `bench/areas`, 6.8 to 7.5 and to 7.8,
while another driver had the first one win and the second one lose. Without a reason for that neither was kept.
