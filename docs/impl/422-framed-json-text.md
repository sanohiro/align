# Write a JSON string and a field name in one step

**Current writer of a field name:** [plan 453](453-json-fields-in-one-step.md), together with its value.

`json.encode` wrote a string as a quote, its bytes and a quote, and a field name as a comma, a
quote, the name and `":`. Each piece checked for room, and a string or the rest of one below
sixteen bytes was searched for a byte to escape one at a time.

## Rule

| Boundary | Rule |
| --- | --- |
| A string without a byte to escape | One reservation for the text and both quotes. |
| The search | Whole blocks of sixteen bytes and the last sixteen, which may overlap them. A text of 4 to 15 bytes is one block of its first and last four or eight. One to three bytes are read alone. |
| A string with such a byte | The writer which was there, from the first block that holds one. |
| x86-64 with AVX2, 32 bytes and more | As before: that writer searches 32 bytes at a time. |
| A field name | One reservation for the name, what comes before it and `":`. The brace of the object comes with the first name written, or alone when there is none. |
| A bounded builder | Name or string as a whole fits or fails, where a part of it was written before the failure. The finish of a failed encoder returns no text, so nobody sees the difference. |

## Owner

`write_json_str_all_paths_match_byte_by_byte_oracle` gains every length to 36 with each of 46
bytes, those to escape and their neighbours in value, at every position.
`builder_frames_text_of_every_length` writes strings and objects with names of 0 to 140 bytes
into exactly the room they need and up to three bytes less, and under a limit which fits or
lacks one byte, for names of up to 20 bytes under every limit which is shorter. It compares the
text and the bytes after the room.
`json_object_opens_with_the_first_field_it_writes` covers absent fields. They fail where the
last block or the last word is not read, the clean part is taken one block too long, one byte
less is reserved, the closing piece is one byte late, or an empty object lacks its brace.

The paths of x86-64 were run on that architecture: the functions of this plan and of
[plan 421](421-short-text-copies.md), taken from the source as they are, against the same
reference for 235,201 texts, with every clean prefix a caller may pass, under SSE2 and AVX2. The
oracle test itself now drives each vector writer of the host from the count of clean
blocks as well as from the beginning, since a host with AVX2 never passes that count to
the SSE2 writer through the dispatch.

## Decision

Keep. Apple M1, release runtime, best of six runs, the versions alternating.

| Case | Before | After |
| --- | ---: | ---: |
| 1,000 records of a short string and two integers | 42.9 us | 29.3 us |
| 1,000 records of three integers | 40.5 us | 36.8 us |
| 1,000 records of two numbers and a string of one byte | 75.5 us | 67.9 us |
| 100 records with an array of strings and one of numbers | 11.2 us | 9.5 us |
| A chat request with four messages | 240 ns | 184 ns |
| A message with a text of 5, 12, 40, 200, 1,000 bytes | 46, 52, 47, 63, 125 ns | 38, 37, 38, 49, 100 ns |
| The same with one newline, 12, 40, 200, 1,000 bytes | 54, 50, 68, 196 ns | 47, 47, 62, 178 ns |
| 1,000 bytes with seven | 279 ns | 273 ns |

Rejected: the name with the pieces around it as three slices of one append. Their lengths were
then not known to the compiler, and the records of three integers took 45.2 us, longer than
before.
