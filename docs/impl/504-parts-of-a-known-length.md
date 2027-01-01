# Parts of a known length

Candidate 10 of the [survey of the libraries](500-survey-of-the-libraries.md): `builder_slices`, which writes `text[at..at + 1]` into a builder,
took 1.5 times as long as in Rust. Since [plan 469](469-puts-in-the-program.md) and the plans after it a program writes a number, a character and a short
literal behind the last byte by itself. A part of a text was still a call, although its length can be read in the source.

Programs write such parts for hexadecimal digits, `out.write(HEX_DIGITS[low..low + 1])`, and for pixels, `output.append(pixels[p..p + 3])`. The
consumers have 21 of them.

## Rule

| Part | Rule |
| --- | --- |
| Which parts | `x[start..start + n]` of a text or of bytes, with a literal `n` from 1 to 32, `SHORT_TEXT`, and `x[2..5]` |
| The same start | The same value, or two reads of one variable in one block with no statement between them which could write it. `cursor::parts` decides, and a statement which it does not know counts as one which writes |
| The write | As for a literal: if there is room, a copy of `n` bytes and the new length. If there is none, the call of before |
| In a loop | Such a write also makes a cursor, which keeps the address, the length and the room in registers |
| The checks | Range and character boundaries are checked in front of the write, as before |

LLVM does not find the length by itself: it has to prove that the two reads are equal before it chooses between the copy and the call, and that choice
is made when the call is emitted.

## Measurements

Apple M1, cycles for each byte of the input:

| Case | Elements | Before | After | Rust |
| --- | ---: | ---: | ---: | ---: |
| `builder_slices` | 100 | 5.07 | 2.54 | 7.71 |
| `builder_slices` | 4,000 | 4.15 | 1.75 | 2.69 |
| `builder_hex` | 32 | 11.9 | 4.2 | 12.7 |
| `builder_hex` | 4,000 | 10.0 | 2.7 | 3.1 |
| `buffer_append_parts` | 100 | 2.40 | 1.36 | 1.09 |
| `buffer_append_parts` | 4,000 | 1.92 | 0.50 | 0.62 |

`builder_hex` and `buffer_append_parts` are new. The real programs which are measured run few such writes: none has as much as 0.6 % fewer or more
instructions. Building the largest one takes as many instructions as before.

## What others do

`String::push_str` and [`Vec::extend_from_slice`](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/alloc/src/vec/mod.rs)
of Rust are in the library as source, so they are compiled into the program, where the optimizer sees the length and makes the copy a load and a store.
Here the library is compiled before, and the compiler has to write the short case itself.

## Owners

| Rule | Owner |
| --- | --- |
| Which parts have a known length | `parts_of_a_known_length_are_written_in_place` in `parts_in_place` of the driver |
| Lengths from 1 to 34, with and without room, in a loop and outside of one, beside the same bytes one by one | `parts_are_written_as_byte_by_byte` |
| Such a write makes a cursor | `a_loop_of_parts_has_a_cursor` |
| A buffer which writes parts of itself, with room and without | `a_buffer_writes_parts_of_itself` |
| The checks stay | `a_part_outside_of_the_text_still_ends_the_program` |

## Review

One independent reading found no defect in the code. Three rows of the owners are from it. It also showed that `data[2..2 + 3]` was still a call for a
buffer, though not for a builder.

## Left

A part whose length is a variable, `x[at..at + width]`, is a call.
