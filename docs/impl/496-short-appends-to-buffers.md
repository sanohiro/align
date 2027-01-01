# Short appends to buffers and writers

A builder has copied a short text without a call since [plan 421](421-short-text-copies.md). `buffer.append` and `write` of a buffered `writer` still called
`memcpy` for each piece, and `append` first asked in several steps whether the bytes come out of the buffer itself.

## Rule

| Boundary | Rule |
| --- | --- |
| `append` which finds room | It only copies: up to 64 bytes as the first and the last ones (`copy_text`), more with `memmove`. Nothing moves, so bytes out of the buffer itself stay readable, and both ways read before they write where the source lies in the place to which it goes |
| No room, no bytes, a null pointer, a negative length | `buffer_append_far`, which does what was done before. Only there a source inside of the buffer needs care |
| `write` of a buffered writer | The same copy of up to 64 bytes. Flushes and large pieces as before |

## Closure

| Cell | Owner |
| --- | --- |
| Lengths 0 to 140 with just enough room, one byte less and much more, from outside and out of the buffer, also with a source which ends in the destination. The bytes behind the end stay | `an_append_of_every_length_writes_its_bytes_alone` |
| Growth, alignment, a source behind the end, allocations | `buffer_self_append_tests`, also with `alloc-count` |
| The writer | The `io` tests of the runtime, `m9_io` and the others which write |

## Measured

Apple M1:

| | Before | Now | Rust |
| --- | ---: | ---: | ---: |
| `buffer_append`, 4,000 words, cycles for each | 38.5 | 10.0 | 27.5 |
| The same with 16 words and a new buffer each time | 60 | 53 | 45 |
| `write` of eight short texts in turn to a buffered writer, ns for each | 5.0 | 3.3 | |

Real programs, instructions: align-llm tokens to text -3.5 %, tokenizing -1.5 %, all others the same.

## Left

The first bytes of a new buffer. It grows from 8 to 16 and 32 bytes, and its handle is an allocation of its own.
