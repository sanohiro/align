# Buffer headers in the frame

Candidate 8 of the [survey of the libraries](500-survey-of-the-libraries.md): `put_*` with few elements took 1.1 to 1.6 times as long as in Rust. The
puts are in the program since [plan 469](469-puts-in-the-program.md). What was left is the buffer itself: a `buffer` was two allocations, one for its
bytes and one for its header. A `Vec` of Rust has its header in the frame.

Builders got this with plans 375 and [420](420-structural-header-audit.md), which found that the header can stay in the frame unless an operation
keeps it. Nothing in that needs a builder.

## Rule

| Part | Rule |
| --- | --- |
| Which buffers | `buffer(...)` and `buffer.filled(...)`, bound once to a local name, of which the function only asks `bytes`, `len` and `capacity`, which it puts or appends to, or gives to `read`, `read_line`, `pread` and `pread_into`. `stack_header_plan` decides as for builders |
| All others | Boxed as before: lent or given to a function, returned, part of a value, assigned again, bound to a second name |
| The bytes | Where they were, allocated with the same checks, alignment and pages. A view of them does not look at the header |
| `align_rt_buffer_init_stack(out, capacity, fill, alignment, pages)` | Both constructors, over 64 bytes of the frame. A negative `fill` is `buffer` |
| `align_rt_buffer_free_stack(buffer)` | Frees the bytes. Null, where the buffer was not made, is nothing |
| Small buffers of a fixed size | [Their bytes are in the frame](469-puts-in-the-program.md) and they have no header. That plan goes first |

In three programs of the consumers 222 of 261 such constructors keep their header in the frame, counted in the MIR.

## Measurements

Apple M1, cycles for each element:

| Case, 16 elements | Before | After | Rust |
| --- | ---: | ---: | ---: |
| `buffer_put_sized` | 7.3 | 4.8 | 4.5 |
| `buffer_put_u8` | 12.6 to 16.5 | 9.3 | 8.5 |
| `buffer_put_i32_le`, `buffer_put_f32_le` | 24.5 | 21.6 | 20.4 |
| `buffer_put_f64_be` | 31.8 | 28.1 | 26.9 |
| `buffer_append` | 42.6 | 39.0 | 38.0 |

With 4,000 elements nothing changes but `buffer_append`, 10.8 to 9.8. That is 40 to 60 cycles for each buffer. In the real programs which are
measured it cannot be seen: none of them has as much as 0.4 % fewer or more instructions.

## What others do

[`Vec`](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/alloc/src/vec/mod.rs) is three words wherever its owner
is. Go decides by [escape analysis](https://github.com/golang/go/blob/82c21dea5c680bcf3128af935e16dea6fad85ffa/src/cmd/compile/internal/escape/escape.go) whether a header and even the
bytes are in the frame, as here in one function, and follows calls too.

## Owners

| Rule | Owner |
| --- | --- |
| A header which is lent, given away, returned, put into a record or an option, bound to a second name or replaced, and all operations after which it stays | `headers_which_stay_are_in_the_frame` in `buffer_headers` of the driver |
| A new buffer in each turn, growth, both constructors, an early return and `?`, and no byte alive after them | `bytes_are_freed_on_every_way_out` |
| Alignment, order of the operands, a constructor which is left half-way, each acquired once and freed once | `aligned_buffer` |
| Fixed small buffers have no header | `runway_a2_binary_codec` |
| The operands of any other operation | `stack_header_audit_rejects_only_the_wrapped_builder` |

## Left

A buffer which is lent with `borrow` to another function is boxed, although a shared borrow cannot replace it. Builders have the same rule.

## Review

One independent reading of the whole change found no defect in the code. The owners did not cover the four reads, and the count of bytes could not see a
buffer which a loop forgets, because each turn has the same header: now the runtime of the tests ends a program which makes one over a live one.
