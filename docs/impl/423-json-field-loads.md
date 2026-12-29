# Read an integer field with a load of its width

`json.encode` of a struct reads an integer field through its descriptor, which holds the
width. The read was a copy whose length is known only at run time, which is a call of the
library for one to eight bytes. The value was then written by a function shared by objects,
unions and arrays of scalars, called once for every field.

## Rule

| Boundary | Rule |
| --- | --- |
| A width of 1, 2, 4 or 8 | One load of that width, zero-extended. The sign is applied as before. |
| Any other width | The copy which was there. The compiler emits none. |
| The writer of one value | Part of each of its callers, so the kind of a field is tested where its name was written. A nested object or array is still a call. |

## Owner

`json_integer_fields_are_read_at_their_width` encodes a field and an array element of every
width, signed and not, at the ends of its range, between bytes with every bit set and with
none. It fails for each of six loads of a wrong width, narrower or wider.

## Decision

Keep. Apple M1, release runtime, best of eight runs, the versions alternating.

| Case | Before | After |
| --- | ---: | ---: |
| 1,000 records of a short string and two integers | 29.3 us | 24.8 us |
| 1,000 records of three integers | 36.9 us | 33.0 us |
| 100 records with an array of strings and one of numbers | 9.5 us | 9.2 us |
| A chat request with four messages | 184 ns | 177 ns |
| 1,000 records of two numbers and a string of one byte | 67.8 us | 67.1 us |

The load alone gave 27.2 us and 34.1 us for the first two.
