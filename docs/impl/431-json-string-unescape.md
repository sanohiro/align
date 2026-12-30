# Read the escapes of a JSON string from one look at a block

**Current text:** [plan 441](441-json-text-in-one-pass.md) writes the text of a `str` or an owned
`string` in the pass which finds its end. The two passes below are those of `json.doc`, and of what
is longer than the room. `json_escaped_string` has the place of `json_long_string`.

**Current scan:** [plan 432](432-json-short-strings.md) looks at the first sixteen bytes of a
string by themselves. A string which is not read there is scanned as below, from its first
byte and not from its first escape, by `json_long_string` in place of `scan_json_string`.

A JSON string with an escape is read twice: `scan_json_string` finds its end, checks its
escapes and counts the bytes it spells, and `json_unescape_to` writes them into storage of
that size. Both passes started the search for the next quote, backslash or control byte
again after every escape: eight bytes one at a time, then blocks from there. A text with
several escapes in a block looked at the same bytes for each of them, and every run between
two escapes was a call to copy it. An escape took about 17 ns, against 0.06 ns for a byte
without one. This is the text of a chat message, of code, of a path, and of every string
which an encoder has written with `\u` in place of its characters.

## Rule

| Boundary | Rule |
| --- | --- |
| Text and failure | Unchanged. The bytes a string spells, their count, the end of the string, and which strings are none. A raw control byte, a backslash without an escape, a digit which is none and half of a surrogate pair still fail before anything is published. |
| Allocation | Unchanged. The first pass counts and the second writes storage of exactly that size. A clean string is still borrowed, and its first look is the one it was. |
| A block | `JsonSpecials` holds the bytes to stop at of one block of sixteen as a mask. An escape shifts its own bytes out of it, and the next one is the lowest bit left. The block is not looked at again for them. |
| The next block | Blocks follow one another, from the first escape in the scan and from the beginning in the copy, whatever they hold: the address of one does not wait for the escapes of the one before. An escape which ends in the next block has its bytes shifted out of that one. |
| A run without any | After one block without any, the others are passed in a loop which keeps nothing but their count. On x86-64 this is the search of a clean string, which has blocks of 32 bytes with AVX2. |
| The end | Less than a block is read a byte at a time. The first pass looks at the byte after an escape before it takes a block, for a text often ends with one. |
| An escape | One grammar, `json_escape_scalar`, for the scan, the copy, the comparison of a key and the encoder of a document. A table gives the byte of a short escape. The four digits of `\u` are checked and joined as one word, with no branch on a digit. A surrogate pair is read apart. |
| The copy | A run of at most sixteen bytes is one block, and a character is one word of four bytes, where the text and the storage hold them: what follows is written over the bytes after them. Near the end of either they are copied to their length. Nothing is written after the storage. |
| A key | A key with an escape is compared with a name run by run, as before, without storage. |
| Other targets | The mask is of SSE2 on x86-64. A target with neither searches byte by byte, as before. |

## Owner

`json_escapes_are_one_grammar` reads every byte after a backslash, every `\uXXXX` in
either case and cut short, every byte in the place of each digit, every first half of a pair
with the ends of the second, every second half, and four ways to break a pair in the middle;
and compares the bytes of every character with those of the library.

`json_specials_follow_one_another` finds the bytes to stop at in 375 texts of up to 130
bytes, with one in two, four, sixteen and 64 of them and with none, from each of their first
42 places, after escapes of eight lengths and orders, also longer than a block, against a
search from each place.

`json_string_with_escapes_is_the_text_it_spells` puts three of 23 pieces in a row, with runs
of eight lengths around a block between them and four texts after the string: 389,344
strings, of which 79,132 are one. The span, the end, the count, the bytes and the failure
are those of a reader of single bytes written for the test. The storage has exactly the size
of the text, the bytes after it are found as they were, and storage of six other sizes is
refused with nothing written after it.

52 mutations of the scan, the copy, the escapes, the digits and the comparison were each run
against the tests of JSON. One was missed which matters, a key compared without the bytes
between its escapes: each text is now also compared with a name which has one other byte.
Five more are not found and change no result: a low surrogate taken for a high one is
refused by the range of the pair, a key as long as its name is walked and never ends equal,
and three do the same work another way (a run of sixteen bytes copied to its length, a tail
read from its beginning, and a closing quote found by a block).

The three tests and the four which were there also ran on x86-64, with this file compiled
apart from the crate, which is not built for that target on this machine, and with both
masks taken away, which is the path of the other targets.

## Decision

Keep. Apple M1, release runtime, best of six runs, the versions alternating. Nanoseconds for
a string of `json.decode` of an array of them, as `array<str>` in an arena.

| A string of the array | Before | After | Change |
| --- | ---: | ---: | ---: |
| `value123`: 6 to 8 bytes, no escape | 15.8 | 15.7 | -1 % |
| 40 bytes, no escape | 18.2 | 18.0 | -1 % |
| 950 bytes, no escape | 61.9 | 61.8 | 0 % |
| `ok12\n`: 5 bytes, a newline last | 22.1 | 19.5 | -12 % |
| 15 bytes, nine of them newlines, returns and tabs | 83.2 | 62.0 | -25 % |
| 28 bytes, two quotes and a newline | 69.5 | 35.2 | -49 % |
| a path of 33 bytes, four backslashes | 84.2 | 44.7 | -47 % |
| an address with six slashes written `\/` | 99.6 | 57.8 | -42 % |
| a line of 79 bytes, a newline last | 38.9 | 36.0 | -8 % |
| twelve lines, 950 bytes, a newline in 79 | 375 | 230 | -39 % |
| 25 lines of code, 970 bytes, one to escape in eight | 2098 | 798 | -62 % |
| 22 JSON objects in a string, 970 bytes | 2907 | 1245 | -57 % |
| 4 kilobytes, a newline first | 471 | 463 | -2 % |
| 4 kilobytes, a newline last | 473 | 489 | +3 % |
| three characters written `\uXXXX` | 64.7 | 47.9 | -26 % |
| a phrase with six letters written `\u00XX` | 134 | 79.1 | -41 % |
| twenty characters, all written `\uXXXX` | 336 | 216 | -36 % |
| two surrogate pairs in ten bytes of text | 71.7 | 54.7 | -24 % |

`array<string>` allocates each string and saves the same time. `json.doc` runs the first
pass alone: 28 bytes with three escapes -38 %, twelve lines -52 %, code -60 %. An array of 200
chat messages, a role and six lines of code each, goes from 112 to 48 us (-57 %). Documents
without an escape, by keys of 1 to 33 bytes and by records, are within 2 %.

The 4 kilobytes with a newline last are two searches of a clean text. The one of the scan did
not change, and `json.doc`, which has it alone, was between -1 and +10 % over the versions
tried, by where its loop came to lie. The one of the copy is the new loop, which the text
with a newline first passes twice, at -2 %.

x86-64 was not timed: no such machine is at hand.

## Sources read

- [sonic-rs](https://github.com/cloudwego/sonic-rs/blob/cec949bef7d4d81cd785fe727f41723fdeb20e53/src/util/string.rs#L115-L203)
  `parse_string_inplace`: 32 bytes at a time up to the first backslash. After an escape it
  asks whether another follows directly, and then loads a block from the byte after it and
  moves the run up to the next one byte by byte.
- [simdjson](https://github.com/simdjson/simdjson/blob/v4.6.11/src/generic/stage2/stringparsing.h#L151-L194)
  `parse_string`: stores a block before it looks for the backslash in it, writes the byte of
  the escape over it, and begins a new block after the escape.
- [yyjson](https://github.com/ibireme/yyjson/blob/0.12.0/src/yyjson.c#L4724) `read_str_opt`:
  a byte at a time with a branch for each of sixteen, and decodes in place.

All three begin again after each escape, which is what Align did and what the second trial
below does with blocks: each block waits for the escape before it. The store of a whole run
before its length is used is taken from simdjson. All three write in the pass which finds the
end, into the input or into a buffer as long as it; Align borrows its input and allocates
the exact size, so it needs the count first. One pass into the free space of an arena is
worth a trial of its own.

## Not kept

| Trial | Result |
| --- | --- |
| Keep the place and the mask, and shift the mask from the beginning of its block at each question. | 15 bytes with nine escapes +25 %, `\u` +33 %. |
| Load the next block where the last escape ended. | Fewer blocks for dense escapes, but each waits for the escapes of the one before: code -25 % against -62 %. |
| Read the short escapes in line and leave `\u` to a call. | `\u` +9 to +27 %: it is all of a text in another script. |
| Join the four bytes of a character in memory. | `\u` +39 %: they are loaded as a word while they are still stored as bytes. |
| Pass blocks without any in the loop which also keeps the place. | A text of 4 kilobytes with one escape +9 %. |
| Every block in the loop of the clean ones, also the first. | Code +4 %, 15 bytes with nine escapes +7 % against one block apart. |
