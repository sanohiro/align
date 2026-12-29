# Write the strings of a JSON array in the loop of a list

`json.encode` wrote an `array<str>` or an `array<string>` one element at a time, each
through the path of a single value: it checked the failure of the text, appended a comma as
a slice of one byte, chose the kind of the element again, copied its pointer and its length
out of the array, and called the writer of a string, which looked for room and loaded and
stored the length of the builder. [Plan 427](427-json-number-arrays.md) took the numbers
and the truth values out of that loop and left the strings in it. After
[plan 429](429-json-string-escapes-in-place.md) a string of a few bytes took 5.4 ns in an
array where its text is two stores.

## Rule

| Boundary | Rule |
| --- | --- |
| Text and failure | Unchanged. The bytes, the sticky failure and the count of elements read are those of a loop over single values, in any storage and under any limit. |
| Arrays | `array<str>` and `array<string>`, as a value and as a field: elements of a pointer and a length. |
| An element in place | After the first one, where the free bytes of the builder hold its comma, its quotes and its text with every escape of it. It is written at the end of the text by the code which writes a string ([plan 429](429-json-string-escapes-in-place.md)), with the end of the text held in registers as for the numbers. |
| Escapes | A text of fewer than sixteen bytes is escaped where it is copied, where 32 bytes are free for its two stores and every byte to escape has a letter. The rest of any other text is written apart, by the code of a string, which here cannot grow: where an escape finds no room it gives up, and the element is appended as before. Nothing which it stored is text then. |
| Any other element | The first one, and one whose text does not fit the free bytes: appended as before, after its comma. This is where the builder grows and where a limit fails. On AArch64 an element which fits is never appended that way. |
| Other targets | x86-64 and the others look at a text before they copy it. One of at most 64 bytes without a byte to escape, as far as that look answers, is copied in place; any other is appended as before. A text with a byte to escape is then looked at again by its writer, up to that byte: a longer text is not looked at for this. With AVX2 the look answers for no text of 32 bytes or more, which its writer reads once: those are appended as before. |
| Bounded builders | The capacity of one never exceeds its limit, so an element in place lies under the limit. |

## Owner

`json_scalar_array_is_a_loop_over_single_values` encodes, besides the arrays of
[plan 427](427-json-number-arrays.md), an `array<str>` and an `array<string>` of twenty
texts: none, one byte, fifteen, sixteen and seventeen, more than two blocks; bytes to
escape first, in the middle, last, in a later block, twenty in a row, with and without a
letter; a text which is JSON; and one of three characters of three bytes. For 0, 1, 2, 3, 5
and all of them it compares the text with the one written out, and the bytes, the failure
and the count of elements read with a loop over single values: from storage of every size
between none and more than the text and the room of an element, and under every limit, in
storage which holds the limit, in none and in 24 bytes. The bytes after the storage and
after the limit are found as they were. Under every limit in storage which holds it, the
elements which were appended as single values are counted, and are exactly the first one,
one which does not fit, where the text fails, and on the other targets one which their
look does not answer for.

19 mutations of the loop of the strings were each run against these tests: 15 are found,
among them an element which asks for a byte more or a byte less than it needs, escapes
which may take the byte of the closing quote or end a byte before it, a string which is not
written in place, and the count of the single values itself. Four are not: an array of
strings or of integers of a width which no array has, which changes nothing that exists;
and a body with a byte more or with sixteen bytes less of room than the free bytes leave
it, which changes neither the text nor what is written in place: a text with its escapes
is at most 30 bytes of the 32 which its two stores take, and one with less room is
escaped a byte at a time where it is.

The path of the other targets was compiled for x86-64 apart from the crate, which is not
built for that target on this machine, and run there: 145,613 arrays of seven texts, with
every byte to escape at every place of texts of up to 100 bytes, in builders with thirteen
sizes of room, are the text of the reference. Two changes of that path are found there by
the comparison, a copy a byte late and a text which is taken for one without a byte to
escape; a third, an element which takes a byte more than is free, writes after the builder
there and does not end.

## Decision

Keep. Apple M1, release runtime, best of six runs, the versions alternating. Nanoseconds for
a string of `json.encode` of an array of them, a comma included.

| A string of the array | Before plan 429 | Before | After | Change |
| --- | ---: | ---: | ---: | ---: |
| `key12`: 4 or 5 bytes, none to escape | 5.29 | 5.41 | 2.33 | -57 % |
| `value123`: 6 to 8 bytes, none to escape | 5.53 | 5.54 | 2.39 | -57 % |
| 5 and 23 bytes in turn, none to escape | 6.34 | 6.07 | 3.06 | -50 % |
| 26 bytes, none to escape | 6.93 | 5.91 | 3.09 | -48 % |
| 40 bytes, none to escape | 9.13 | 7.47 | 5.00 | -33 % |
| 67 bytes, none to escape | 11.6 | 7.63 | 5.72 | -25 % |
| 950 bytes, none to escape | 64.4 | 44.6 | 43.1 | -3 % |
| `ok12\n`: 5 bytes which end in a newline | 11.7 | 7.60 | 5.69 | -25 % |
| 15 bytes, nine of them newlines, returns and tabs | 41.5 | 7.65 | 5.72 | -25 % |
| 20 bytes, a newline in the middle | 14.5 | 11.2 | 9.70 | -14 % |
| 28 bytes, two quotes and a newline | 30.9 | 11.8 | 10.2 | -14 % |
| 30 bytes, two quotes | 26.2 | 11.6 | 9.07 | -22 % |
| a path of 33 bytes, four backslashes | 29.8 | 15.4 | 14.0 | -9 % |
| a JSON object of 44 bytes, ten quotes | 59.1 | 17.2 | 15.6 | -9 % |
| a line of 79 bytes which ends in a newline | 30.0 | 14.0 | 12.2 | -13 % |
| a message of 244 bytes, six to escape | 61.6 | 26.8 | 26.3 | -2 % |
| twelve lines, 950 bytes, a newline in 79 | 151 | 78.8 | 79.6 | +1 % |
| 25 lines of code, 970 bytes, one to escape in eight | 690 | 160 | 160 | -0 % |
| 22 such objects, 970 bytes | 1037 | 161 | 161 | -0 % |

A string of a kilobyte is as it was: its bytes are its cost. The documents of the corpus
have their strings as fields and are within 1 %, but one of 100 events with a list of three
strings each goes from 7.54 to 7.15 us (-5 %).
