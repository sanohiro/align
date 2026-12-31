# What LLVM knows about the length of a view

Candidate 2 of the [survey](468-survey-of-generated-code.md#2-loops-of-wide-reads).

A loop which reads four bytes at a time was 15 times slower than in Rust:

```align
loop {
  if i + 4 > raw.len() { break }
  total = total + raw.i32_le(i)
  i = i + 4
}
```

`i + 4` wraps in Align. LLVM knew only that a length is not negative, so `i + 4` could be negative for an `i` just below
the length. It kept the check of the read, and a loop with a call in it gets no vectors. For a view passed by value it did
not even know the sign: a `{ptr, i64}` parameter has no place for an attribute of one field.

The survey wanted a second version of the loop in `loop_facts.rs`. Two facts are enough, and they help every other loop.

## Rule

**A length is below `2^62`.** Each element takes one byte at least, and no process maps as many: an address has at most 57
bits on x86-64 and 56 on ARM64. So `i + 8` cannot wrap for any `i` below a length. The bound is on the loads of lengths,
on the lengths of `buffer`, and on parameters.

| A length comes from | Why it is below `2^62` |
| --- | --- |
| Memory of the program: literals, `array`, `string`, `buffer`, builders, arenas, decoders, mapped files, shared memory | It is mapped |
| A part of a view, `as_bytes`, `as_slice` | It is not longer than the memory below it |
| `resource.view_from_raw`, `resource.view_mut_from_raw` | They refuse a longer one with `None`, before they read the memory. They refused only those above `2^63` divided by the alignment |
| A caller outside of Align, of a function of `--export` | It passes a view, which is the address and number of elements which exist. The wrapper passes it on |

Elements without a size, as an empty record, have no memory which counts them. Their views keep `[0, 2^63)`, and so does the length
of an `array_builder`, whose instruction does not name the element. The second field of `json.doc`, of a scanner and of
the columns of a codec is no length and has no range, as [before](69-loop-facts-plan.md#22-the-ir-facts-named).

**A view by value is two parameters**, the pointer and the length, and the length has the attribute `range`. That holds
for by-value and `out` parameters of functions, lambdas, imports and the adapters of function values. The entry
block joins the two. The wrapper of an exported function takes `{ptr, i64}` as before and splits it: C has rules of its
own for a structure which does not fit into the registers which are left. LLVM also learns that a function which only reads through its views reads only the memory of its arguments.

Rust passes a slice [the same way](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/compiler/rustc_codegen_llvm/src/abi.rs#L453),
with `isize::MAX` divided by the size of the element as the bound. That is enough there, because its indices have no sign and `i + 4`
has the whole upper half to go to. Its own bound for one object is
[`2^61` bytes](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/compiler/rustc_abi/src/lib.rs#L603-L625).

`llvm.assume` was measured and does less: `stepped` below kept its check. It stays
[refused](../open-questions.md) as a general means.

| Cell | Owner |
| --- | --- |
| Definition, import, export, function value, lambda with captures, `par_map`; attributes of the parameters behind a view; elements without a size | `a_view_passed_by_value_states_its_length_at_every_boundary` |
| `main(args)` | `main_abi_matrix` |
| Loads of lengths | `g1_len_range_on_borrowed_and_fixed_lengths`, `g1_len_range_on_indexed_array_fields`, `g1_len_range_on_record_fields_and_retained_views` |
| No check and vectors, by value and borrowed | `wide_steps_need_only_the_check_of_the_loop` |
| Foreign views of `2^62` bytes | `native_views_validate_every_pointer_length_and_encoding_state` |
| Reads past the end still stop the program | `runway_a2_binary_codec`, `out_params` |

## Measurements

Apple M1, `release` at the portable floor, cycles for one element, 16,000 bytes and 4,000 elements:

| `bench/areas` | Before | Now | C | Rust |
| --- | ---: | ---: | ---: | ---: |
| `buffer_read_i32` | 1.80 | 0.119 | 1.37 | 0.118 |
| `buffer_read_by_index` | 1.61 | 0.122 | 0.118 | |
| `vec_axpy_f32` | 0.42 | 0.28 | 0.28 | |
| `soa_where_two` | 3.8 to 5.8 | 2.7 to 3.0 | 1.75 | |
| `buffer_read_i32`, 64 bytes | 1.58 | 0.65 | 1.58 | 0.58 |

`buffer_read_by_index` reads `raw.i32_le(i * 4)` for `i < raw.len() / 4`. LLVM proves it with the new range.

| Real programs | Instructions | Cycles |
| --- | ---: | ---: |
| Guides of align-media | −14.5 % | −4 % |
| Tokenizing, detokenizing | −0.6 to −0.9 % | −2 to +1 % |
| Sampling of align-voice | −0.5 % | −5.6 % |
| WAV of align-voice | +12 % | +7 % |
| Normalizing of align-media | 0 | +31 % |

All programs write the same. Normalizing is the same machine code at another address. The loop of the WAV has the same
operations, but three constants are made again in each turn: the block before it became one instruction shorter, the
code generator copies such a block to the ends of the blocks before it, and then has no place in front of the loop to
which it could move the constants. Neither is caused by what is said about lengths, and no spelling in the IR prevents it.

A build of align-llm takes 0.3 % fewer instructions, and its machine code has the same size. Not measured: x86-64 and
Linux.

## Left

- `if i + 4 > xs.len() { break }` before `xs[i]` to `xs[i + 3]` keeps four checks beside the vectors, `i + 3 >= xs.len()`
  none. LLVM does not conclude `i + 3 < len` from `i + 4 <= len`. `loop_facts.rs` could, for ends of the form `i + c`.
- The place of a hot loop decides up to 31 % of its cycles. An alignment of loops is a candidate.
- A view inside of a record, an `Option` or a result has no range until it is loaded from memory.
- On ARM64 an exported function does not agree with C if an integer comes behind a view which no longer fits into the
  registers, as `(str, str, str, i64, str, i64)`. C then leaves the last register empty, LLVM fills it. That was so before
  this plan. A view as `[2 x i64]` would follow C there.

## Review

An independent reader compared old and new programs in four profiles, called exports from C, and read every place which
calls a function. Four findings:

| Finding | Fix |
| --- | --- |
| An exported function which C calls with a view behind seven words on ARM64, or five on x86-64, got its length from the wrong place: half of the view was in the last register and half on the stack. The text above said that nothing changes for C | The wrapper of an export takes the whole view again. `c_harness_calls_conservative_borrow_mut_exports` calls such functions from C |
| `shm.region.inspect` called its callback with `{ptr, i64}`, three arguments for four parameters. It worked because the registers are the same | It uses the same parts as every indirect call; the test of the example with shared memory looks at the call |
| Two documents gave the old form as the reason why a slice has no `noalias` | Corrected |
| The comment of `operand_for_mode` stood above another function | Moved |
