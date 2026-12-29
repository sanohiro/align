# Write a JSON string in one pass, its escapes where they stay

`json.encode` looked at a string twice and wrote one with a byte to escape in pieces. It
read the text for such a byte, and copied it in a second pass where there was none. Where
there was one it appended the bytes before the byte, then its escape, then went on: each
append looked for room and copied, and a text of fewer than sixteen bytes went through a
loop over its bytes. A quote or a newline cost 4 to 6 ns besides its bytes: 31 ns for a line
of 28 bytes with three of them, and a microsecond for a kilobyte of JSON inside a string,
which is what a tool call carries.

## Rule

| Boundary | Rule |
| --- | --- |
| Text | Unchanged: `\"`, `\\`, `\b`, `\t`, `\n`, `\f`, `\r`, and `\u00XX` with lower-case digits for the other bytes below 0x20. |
| Targets | AArch64, where NEON is in every target. x86-64 and the others keep their writers. The step which writes the escapes is `pshufb` there, which x86-64 does not have without SSSE3, and it needs a measurement on that target. |
| Room | The text is reserved as it is, with its quotes. An escape is longer than its byte: the builder grows only where one does not fit before the bytes still to come, and by the rule it grows by anywhere else. A text stays in the storage of its builder exactly while it fits there. |
| One pass | A text is copied as it is looked at: two blocks of sixteen bytes are loaded, stored and compared together. Its end is its last sixteen bytes, which begin in what is copied. A text of fewer than sixteen bytes is its first and its last eight or four, which overlap; one to three are the first, the middle one and the last. No byte after the text is read. |
| A block with bytes to escape | Written again as two halves. The bytes to escape of a half are eight bits, which choose one of 256 shuffles: a backslash before every such byte, and the letter of its escape in its place. Two lookups and two stores for a block, however many bytes it escapes and wherever they are. |
| A short text | One of fewer than sixteen bytes with a byte to escape is a block with spaces after it, written in the same code which copied it: no call and no loop. |
| The rest of a longer text | From the first block with a byte to escape on, apart from the code which copies. After a block with such a byte the next is looked at alone; after one without, two at a time, and of two with one the block which holds it goes to its escapes as it is, without being loaded again. |
| A byte at a time | A block with a control byte which has no letter, and a block with fewer than 32 bytes of room besides the bytes after it, which the two stores may fill. Each byte is written to the byte, an escape after room is made for it. |
| The length | Of a text which is written where it is copied, one without a byte to escape or a short one: counted from the length the builder had and the length of the body, not from the place where the body ended. The next write begins at that length: counted from a place which a comparison chose, it waited for the comparison. The rest of a longer text ends where its escapes put it. |
| Bounded builders | A text is written exactly when it fits its limit. What is kept of one which does not is a beginning of it: on AArch64 as far as it was written when an escape found no room, and nothing of a text which does not fit as it is; on the other targets every piece which fit, as before. The text of a failed builder is not given to the program. |

## Owner

`json_string_is_escaped_where_it_stays` writes 8,017 texts as a string and as a body, from
the beginning and after its clean blocks: every set of bytes to escape of a half block, in
either half, in both, after a block without one, and cut at every length below sixteen;
every byte value at the places where blocks and short ends meet; control bytes with and
without a letter, to the longest text a block has; two blocks after blocks without a byte
to escape, each of the two without one, with a quote or with a byte which has no letter,
before ends of five kinds; and texts of 17 to 96 bytes in which one byte in 1 to 12 is one
to escape. Each is compared with a text written out byte by byte, in storage of every size
from none to 40 bytes more than the text, where it has to stay exactly while it fits, and
under every limit, in storage which holds the limit, in none and in 24 bytes, where it is
written exactly when it fits and what is kept otherwise is its beginning. The bytes after
the storage and after the limit are found as they were. Where the text stays in its
storage, the blocks written a byte at a time are counted, and are exactly those which hold
a control byte without a letter or have fewer than 32 bytes of room besides the bytes after
them.
`write_json_str_all_paths_match_byte_by_byte_oracle` compares the string and its body, from
the beginning and from the first block which is not clean, with the reference for every
byte to escape at every place of every length up to 36, and
`json_body_growth_leaves_room_for_delimiters_within_limit` keeps the room which a growth
leaves after a string for three delimiters, and after a body for its closing quote and
them, as far as a limit has it.

65 mutations of the new code were each run against the tests of the runtime which write a
string or a builder: 64 are found. They cover the reservation and the place of the quotes,
the letters and the two tables, each half of a block, the two blocks which are looked at
together and which of them holds a byte to escape, the end as the last sixteen bytes and
the move of its bytes to the first lanes, every piece of a short text, the 32 bytes of room
on either side, the room after a block, the growth and the count of the blocks written a
byte at a time. The one which was not found changed the room which a growth for an escape
added after the text. No growth could use it: an escape asks for at most five bytes more
than the capacity, and such a growth doubles the capacity. That room is removed; three
changes of the room which a growth leaves after a string, and of what a growth for an
escape asks for, are found.

The x86-64 writers are the same text as before behind their conditions. The crate is not
built for that target on this machine, which lacks its C libraries for it: the writers were
compiled for it apart from the crate and compared with the reference there for 235,201
texts. The build of the crate and its tests on x86-64 are those of CI.

## Sources read

More than two versions in a row were not kept (the table below), so two writers of the
reference list were read before the next candidate was chosen.

| Source | What it does | Difference from Align | Worth a trial |
| --- | --- | --- | --- |
| [sonic-rs 0.5.12 `format_string`](https://github.com/cloudwego/sonic-rs/blob/cec949bef7d4d81cd785fe727f41723fdeb20e53/src/util/string.rs) | Stores a block of 16 bytes (NEON) or 32 before it looks at it. At the first byte to escape of a block it writes that escape from a table of 8-byte texts and loads again from the byte after it. The end of a text is loaded as a whole block past its last byte unless that crosses a page of 4,096 bytes. The caller provides six times the length and 35 bytes. | Its escape step is the first version below, which was slower than the pieces for a text with many escapes: every block waits for the comparison of the one before. Align does not read past a text, and cannot ask for six times its length: a text has to stay in the storage of its builder exactly while it fits, and under a limit. | No: measured as the first version. The store before the look is kept. |
| [simdjson 4.6.11 `write_string_escaped`](https://github.com/simdjson/simdjson/blob/v4.6.11/include/simdjson/generic/builder/json_string_builder-inl.h) | Finds the next byte to escape 16 bytes at a time, copies the bytes before it, writes its escape and goes on; fewer than 16 bytes are a loop over a table. It reserves six times the length. | This is what Align did before this plan, with a larger reservation. | No. |

Neither writes more than one escape of a block from one look at it. The shuffle by a table
of the bits of a half block is the step which the kept version adds.

## Decision

Keep. Apple M1, release runtime, best of six runs, the versions alternating. Nanoseconds for
a string of `json.encode` of an array of them, a comma included.

| A string of the array | Before | After | Change |
| --- | ---: | ---: | ---: |
| `key12`: 4 or 5 bytes, none to escape | 5.28 | 5.41 | +2 % |
| `value123`: 6 to 8 bytes, none to escape | 5.52 | 5.54 | +0 % |
| 26 bytes, none to escape | 6.95 | 5.86 | -16 % |
| 40 bytes, none to escape | 9.16 | 7.42 | -19 % |
| 67 bytes, none to escape | 11.6 | 7.66 | -34 % |
| 950 bytes, none to escape | 64.1 | 44.9 | -30 % |
| `ok12\n`: 5 bytes which end in a newline | 11.7 | 7.59 | -35 % |
| 15 bytes, nine of them newlines, returns and tabs | 41.3 | 7.71 | -81 % |
| 20 bytes, a newline in the middle | 14.6 | 11.2 | -23 % |
| 28 bytes, two quotes and a newline | 31.0 | 11.8 | -62 % |
| 30 bytes, two quotes | 26.2 | 11.6 | -56 % |
| a path of 33 bytes, four backslashes | 30.2 | 15.4 | -49 % |
| a JSON object of 44 bytes, ten quotes | 59.8 | 17.2 | -71 % |
| a line of 79 bytes which ends in a newline | 30.0 | 14.0 | -53 % |
| a message of 244 bytes, six to escape | 61.0 | 27.0 | -56 % |
| twelve lines, 950 bytes, a newline in 79 | 151 | 80.0 | -47 % |
| 25 lines of code, 970 bytes, one to escape in eight | 688 | 160 | -77 % |
| 22 such objects, 970 bytes | 1029 | 162 | -84 % |

A text of fewer than sixteen bytes without a byte to escape is as it was, within the noise
of this machine: it was one append and is one now. Documents with few strings gain little:
an array of 1,000 rows with two strings each 23.1 to 21.8 us (-6 %), four chat messages 169
to 153 ns (-9 %), and the other eight documents of the corpus are within 1 %.

Versions which were not kept:

| Version | Result |
| --- | --- |
| An escape at a time: the first of a block is written from a table, and the block is loaded again from the byte after it. | Against the pieces: lines of code +42 %, short lines with many newlines +78 %. Every block waits for the comparison of the one before. |
| Every escape of a block from one look at it, written an escape at a time. | Short lines with many newlines +21 % against the pieces. |
| A table of the text of every byte, eight bytes stored for each byte of a block with one to escape. | A path +15 %, a paragraph +12 % against the pieces. |
| Two passes: the text is looked at, copied where it has no byte to escape, and written by the shuffles otherwise. | Five bytes which end in a newline +18 % against the pieces: they are classified twice, and written behind a call. A clean text of 40 bytes is not faster. |
| One pass, the length of the builder counted from where the body ended. | A word +11 % to +14 % against the pieces: the next string waits for the comparisons of this one. |
| One pass, the rest of a longer text in the same function. | A word +15 % to +19 % in a harness: the function saves six pairs of registers before it looks at the text. |
| The rest: two blocks with a byte to escape are looked at again, a block at a time. | A paragraph +31 % against the kept version. |
| The rest: the place moves by a selection on the comparison, without a branch. | A paragraph +70 % against the kept version: the address of the next load waits for the comparison. |
| The rest: two blocks first in every round. | Lines of code +37 % against the kept version. |
| The rest: a flag for a block with a byte to escape before this one. | A paragraph +41 %, lines of code +18 % against the kept version. |
| The rest: one copy of the code which writes a block, for a block alone and for one of two. | Lines of code +15 % against the kept version. |
