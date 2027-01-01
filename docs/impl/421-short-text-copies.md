# Copy short pieces of a text without a call

Every write to a builder copied its bytes with a call of `memmove`, also a comma. In a
template of 25 bytes that was a fifth of the samples, the largest part after the writers
themselves.

## Rule

| Boundary | Rule |
| --- | --- |
| Up to 64 bytes | The first and the last 2, 4, 8, 16 or 32 bytes of the piece, which overlap unless the length is twice that. One byte is copied alone. |
| Longer | The library, as before. |
| Where | `copy_text`, with which a builder appends pieces, so in every writer of text, templates and `json.encode`. |
| Reads and writes | Only the bytes of the piece and of its destination. Both ends are read before either is written. |

Plan 366 rejected a dispatch over fixed sizes for the elements of an array builder. There
one size repeats and the library predicts it as well; here nearly all lengths are small and
the call itself is what costs.

## Owner

`builder_copies_a_piece_of_every_length` writes pieces of 0 to 140, 199 and 200 bytes after
zero to nine others, alone and as either half of a pair, into exactly the room they need, and
compares the text and the bytes after it. It fails where the class of 8 to 16 or of 33 to 64
bytes is one longer, where three bytes are copied as two, and where the last bytes are read
from the beginning.

## Decision

Keep. Apple M1, release runtime, best of six to eight runs, the versions alternating.

| Case | Before | After |
| --- | ---: | ---: |
| One write of 1, 6, 12, 20 or 50 bytes | 3.2, 5.8, 5.5, 6.4, 5.8 ns | 2.3, 2.6, 2.9, 3.2, 3.5 ns |
| One write, sixteen lengths from 1 to 34 bytes mixed | 5.7 ns | 3.4 ns |
| Two writes joined, of 6 and 2, 8 and 2, 20 and 5 bytes | 7.7, 6.1, 11.2 ns | 3.6, 3.9, 4.5 ns |
| Text of 40, 200, 400, 4,000 bytes from pieces of 6 and 2 | 54, 211, 422, 4,093 ns | 33, 114, 226, 2,048 ns |
| Sixteen digits one by one | 73.5 ns | 46.0 ns |
| Template of 25 bytes with two integers | 37.2 ns | 27.9 ns |
| `json.encode` of a chat request with four messages | 262 ns | 240 ns |
| `json.encode` of 100 records with text | 12.2 us | 11.2 us |

Rejected: three single bytes, the first, the middle and the last, for a length of one to
three. A pair whose second piece had two bytes then took 9.1 ns instead of 3.9 ns, longer
than with the library, though the same piece alone was as fast.
