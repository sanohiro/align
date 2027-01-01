# Write the elements of a JSON array of numbers in one loop

`json.encode` wrote an `array<f64>`, an `array<i64>` or an `array<bool>` one element at a
time, each through the path of a single value. An element checked the failure of the text,
appended its comma as a slice of one byte, chose its kind and its width again, read its
bytes through a copy of that width, and appended its text through a call which looked for
room again. A thousand `f64` with random digits took 14.3 ns an element where the text alone
takes 12; a thousand integers below 1,000 took 7.0 ns; a thousand truth values 4.9 ns.

## Rule

| Boundary | Rule |
| --- | --- |
| Text and failure | Unchanged. The bytes, the sticky failure and the count of elements read are those of a loop over single values, in any storage and under any limit. |
| Arrays | Integers of 1, 2, 4 or 8 bytes, `bool`, `f32` and `f64`. Every other tag keeps the loop over single values; the strings kept it until [plan 430](430-json-string-arrays-in-one-loop.md). |
| The kind | Chosen once for an array, not for each element. |
| An element in place | After the first one, where the free bytes of the builder hold it: a comma and the text, stored at the end of the text with what the text is stored with. A float needs a comma, its length and the room which its text is stored with, 16 bytes on AArch64 for its block and none on the other targets ([plan 425](425-float-digits-in-one-block.md)); an integer below 10^16 needs a comma, a sign and two words, 18 bytes; a truth value needs the 8 bytes of one word, which holds its comma. |
| Any other element | The first one, one whose bytes are not free, an integer of 17 digits or more, and a float which is no JSON number: appended as before, after its comma. This is where the builder grows and where a limit fails. |
| The end of the text | Held in registers while elements are written in place, and stored into the builder before anything else appends. A byte stored into the text may be a byte of the builder for all the compiler knows, so a length kept in the builder was loaded again for every element. |
| Bounded builders | The capacity of one never exceeds its limit, so an element in place lies under the limit, and the room after a text is free bytes of the builder: never bytes after the limit or after the storage. |

## Owner

`json_scalar_array_is_a_loop_over_single_values` encodes 16 arrays: each width of integer,
signed and not, with the numbers at which a digit, a word or a width begins, among them
10^16, the largest of each width and sixteen digits after a sign; truth values of bytes
other than 0 and 1; `f64` and `f32` with the longest texts; and floats with a NaN or an
infinity first, in the middle and last. For 0, 1, 2, 3, 5 and all elements of each it
compares the text with the standard formatter, and then the bytes, the failure and the
count of elements read with the loop which an array had before, element by element through
the functions of a single value: from storage of every size between none and more than the
text and the room of an element, and under every limit from none to as much, in storage
which holds the limit, in none, and in 24 bytes which the text leaves under it. After each it finds the
bytes after the storage and after the limit as they were.
`r63_failed_encoder_stops_descriptor_traversal` reads no element of a million after a
failure and each one once without it.
`json_integer_fields_are_read_at_their_width` compares an array of one element of each
width and sign with the standard formatter.

Mutation of the loop, of the three kinds and of the choice of a kind: 22 changes, all found
by these owners. One was not found at first, an integer written in place with a byte less
than its room: only a number of sixteen digits after a sign fills that room, and the arrays
had none. Two were added.

## Decision

Keep. Apple M1, release runtime, best of six runs, the versions alternating. Nanoseconds for
an element of `json.encode` of an array of 1,000.

| Elements | Before | After | |
| --- | ---: | ---: | ---: |
| `f64`, n / 7 | 14.3 | 11.9 | -17 % |
| `f64`, whole numbers | 9.8 | 8.6 | -12 % |
| `f32`, n / 7 | 12.4 | 10.8 | -13 % |
| `i64` below 1,000 | 7.0 | 4.5 | -36 % |
| `i64` of every size, with signs | 9.4 | 7.6 | -18 % |
| `i64` of 16 digits | 10.1 | 8.4 | -17 % |
| `i32` with signs | 7.4 | 4.7 | -37 % |
| `u8` | 6.3 | 2.2 | -66 % |
| `bool` | 4.9 | 1.0 | -80 % |
| Strings, which keep their loop | 6.3 | 6.3 | 0 % |

The twelve arrays of floats which plans 425 and 426 were measured with are 10 to 16 %
faster. Documents without such an array are within 1 % of what they were: 1,000 records of
two numbers and a string, 46.0 us before and 46.1 us after.

Tried on the way and not kept:

| Trial | Result |
| --- | --- |
| The code of a kind out of line, as the compiler left it when it was not told otherwise | Floats 3 to 12 % slower than before the plan. |
| The end of the text kept in the builder | 4.1 ns for a `u8` against 2.1, 2.8 ns for a truth value against 1.3. |
| One loop which chooses for each element between in place and single | Floats 4 to 9 % slower and truth values 22 % slower than a loop of elements in place inside the loop of single ones. |
| Room for the longest float, 360 bytes, asked before the text is known | Floats 3 to 5 % slower. Every time the builder doubles, the last 360 bytes take the single path, about 30 elements. |
