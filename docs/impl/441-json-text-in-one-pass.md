# Write the text of a JSON string while its end is looked for

[Plan 431](431-json-string-unescape.md) left two passes for a string with an escape. The first
found the end, checked every escape and counted the text. The second wrote the text into storage of
exactly that size, and read every block and every escape once more. A short string cost two to four
times one without an escape, and a page of code thirteen times. It is the content of most chat messages, of code in a string, and of
every text whose writer spells its characters as `\u`.

## Rule

| Boundary | Rule |
| --- | --- |
| Text and failure | Unchanged. The same strings are read, with the same bytes, and the same are refused. |
| Allocation | Unchanged: one range of exactly the length of the text, made after the whole string has been read. A refused string allocates nothing. A string without an escape is still a view of the input, or one copy where it is owned. |
| A string without an escape | It is looked for first, by itself. `json_short_string` reads one of at most a block, `json_clean_run` finds the first quote, backslash or control byte of any other. The function which writes is entered only where that byte is no quote. |
| Where the text is written | A `str`: into the free bytes of the active block of the arena, which the allocation then takes where they are. An arena with fewer than 512 free bytes, or fewer than the rest of the input if that is less, writes by way of the frame. An owned `string`: always by way of the frame, 4,096 bytes of it, from where it is copied into its allocation. |
| A text longer than the room | What has been written stays. The rest of the string is counted by `json_escaped_string` and written by `json_unescape_to` into the final allocation, behind a copy of the beginning. These are the two passes of plan 431 for the rest alone. |
| The room of a run | A run of at most sixteen bytes is stored as a block and a character as four bytes. Both lie within sixteen bytes more than the run, so less room than that ends the pass. The last run is then copied to its length if it fits. No byte behind the room is written. |
| Bytes of the arena behind the text | They may hold anything afterwards. `Arena::spare` therefore takes from the block its promise that unused bytes are zero, also where the string is refused. The next allocation of zeros in that block clears its range. |
| Where the pass begins | At the block which has the first escape, which `json_clean_run` returns beside the length. The load of that block does not wait for the length. |
| Without an arena | A `str` with an escape is refused, as before, among them the declared fields of `json.scan`. |
| `json.doc`, keys and skipped values | They count or compare and write no text. They use `json_string_span` as before. A string which is read later out of a document has its length already. |
| Targets | All. The blocks are those of plan 431. A target with neither NEON nor SSE2 has the same functions over single bytes. |

`json_long_string` and `JsonParser::unescaped_view` are gone.

## Owner

`json_string_with_escapes_is_the_text_it_spells` reads each of its 389,344 strings also in one pass,
into rooms of eight sizes from nothing to forty bytes more than the text. It holds the text, the end,
the refusals, and the bytes behind the room and behind the final storage.
`json_specials_follow_one_another` resumes from each run it finds.

`json_text_tests.rs` is new:

- `an_escaped_string_takes_exactly_its_text_of_the_arena` fills an arena to eleven states and reads
  60 strings into each. The text begins at the cursor and moves it by its length, or lies in a new
  block. The byte before it stays, and zeros which are allocated next are zeros.
- `a_refused_string_leaves_the_arena_as_it_was` ends 27 lengths of text in six wrong ways. The
  cursor, the blocks and the place of the parser stay, and all free bytes can be had as zeros.
- `an_owned_string_has_storage_of_its_text` counts one allocation and one release for each string,
  with `alloc-count`.

Of 38 changes of single conditions 31 are found by these tests. The other seven give the same
result by a slower way, such as a short run copied to its length. The 51 changes of plans 431 and
432 were run again: the same five are not found. Four added lines are never run. They release an
owned text whose rest is refused when it is written, which cannot happen after the same rest has
been counted.

The library tests of the runtime pass in a release and a debug build (957) and with `alloc-count`
(1,012), on ARM64 Linux (1,011), and in an emulated x86-64 container but for eight which its
emulator cannot run. The string file alone passes its tests with the masks taken away too, which is the
path of the other targets.

## Sources read

The first three write in the pass which finds the end.

| Source | What it does | Align |
| --- | --- | --- |
| simdjson, [`parse_string`](https://github.com/simdjson/simdjson/blob/347314131f600c1022e259cf00922c9ea45fc39e/src/generic/stage2/stringparsing.h#L186) and [`decode_nearby_escapes`](https://github.com/simdjson/simdjson/blob/347314131f600c1022e259cf00922c9ea45fc39e/src/generic/stage2/stringparsing.h#L152) | Stores each block before it looks for a backslash in it, into a buffer which is as long as the document. Several escapes of a block are read from one look. | The same store before the length is used. Align has no buffer of the size of the input. |
| simd-json, [`parse_str`](https://github.com/simd-lite/simd-json/blob/2a4f0d84f1c54822ddc9443203f244e938957d4d/src/impls/neon/deser.rs#L47) | Looks for the end of a clean string first and borrows it. Only at a backslash it begins to write, into a scratch buffer, and copies from there into the input. | The same order, clean strings first. The input is borrowed and never written. |
| sonic-rs v0.5.13, [`parse_string_inplace`](https://github.com/cloudwego/sonic-rs/blob/ab4291029777169139efc54a959f537eb33440dc/src/util/string.rs#L115) and [`parse_string_escaped`](https://github.com/cloudwego/sonic-rs/blob/ab4291029777169139efc54a959f537eb33440dc/src/parser.rs#L1067) | Moves the text to the front inside the input, or appends it to a vector which grows. | Neither. The free bytes of the arena take the place of the vector. |
| Glaze, [the reader of strings](https://github.com/stephenberry/glaze/blob/ee58258b2dc940ee073d4661b0991181d6340589/include/glaze/json/read.hpp#L1030) | Looks for the closing quote first, eight bytes at a time, and does not read the escapes. Then it gives the string room for the length of its source, writes, and cuts it. | Two passes as before, but the first is cheap. An allocation of Align is exact, so the count would still be missing after the first. |

The trial was worthwhile. What differs is where the bytes go while their number is not known.

## Decision

Keep. Apple M1, release runtime, best of four runs, the versions alternating. Nanoseconds for one
string of an array of them.

| A string of the array | `str`, before | After | Change | `string`, before | After | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| a newline last, 5 bytes | 19.9 | 15.3 | -23 % | 30.1 | 24.4 | -19 % |
| 15 bytes, nine of them newlines, returns and tabs | 60.5 | 38.9 | -36 % | 70.9 | 48.4 | -32 % |
| 28 bytes, two quotes and a newline | 34.5 | 26.2 | -24 % | 45.2 | 37.4 | -17 % |
| a path of 33 bytes, four backslashes | 42.2 | 28.8 | -32 % | 53.8 | 42.1 | -22 % |
| a line of 79 bytes, a newline last | 31.3 | 22.9 | -27 % | 43.4 | 38.8 | -10 % |
| three characters written `\uXXXX` | 44.3 | 30.5 | -31 % | 54.7 | 40.3 | -26 % |
| twenty characters, all written `\uXXXX` | 211 | 133 | -37 % | 226 | 151 | -33 % |
| two surrogate pairs in ten bytes of text | 50.9 | 31.8 | -38 % | 60.9 | 44.8 | -26 % |
| twelve lines, 950 bytes, a newline in 79 | 224 | 184 | -18 % | 241 | 227 | -6 % |
| 25 lines of code, 970 bytes, one to escape in eight | 785 | 479 | -39 % | 819 | 534 | -35 % |
| 22 JSON objects in a string, 970 bytes | 1,251 | 818 | -35 % | 1,290 | 867 | -33 % |
| 4 kilobytes, a newline last | 465 | 325 | -30 % | 486 | 392 | -19 % |
| 4 to 6 bytes, no escape | 7.8 | 7.8 | 0 % | 18.5 | 16.5 | -11 % |
| 40 bytes, no escape | 12.9 | 11.0 | -15 % | 28.6 | 22.6 | -21 % |
| 950 bytes, no escape | 58.3 | 56.3 | -4 % | 124 | 117 | -5 % |

One string in a new arena, which is the case of a reply of a service:

| Document | `str`, before | After | Change | `string`, before | After | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| a short text, one newline | 123 | 117 | -5 % | 98 | 88 | -10 % |
| 300 bytes with escapes | 285 | 235 | -18 % | 214 | 157 | -27 % |
| 2 KB with escapes | 1,065 | 694 | -35 % | 1,003 | 633 | -37 % |
| 20 KB with escapes | 9,339 | 8,537 | -9 % | 9,185 | 8,352 | -9 % |
| 2 KB, no escape | 201 | 200 | 0 % | 207 | 205 | -1 % |
| 105 characters written `\uXXXX` | 1,169 | 740 | -37 % | 1,105 | 676 | -39 % |

What became slower: `json.doc` of short strings with escapes, by 1 to 5 %, at most 1.2 ns. The first
look of a string with an escape is now one function and the rest of it another. Strings of at most a
block without an escape are within 1 % in `json.doc` and in an arena, and records without an escape
too. Keys and values longer than a block gain 5 to 16 %, because the end of a clean string comes back
in registers. No x86-64 machine was at hand to measure.

The frame of the function for a text by way of the frame is 4,096 bytes larger. It calls nothing
which reads another value.

## Not kept

| Trial | Result |
| --- | --- |
| Prepare the arena before the first escape is found | Clean strings of 40 bytes +12 % |
| Begin the blocks at the first escape | `json.doc` of short strings with escapes +10 to +20 %: the load waits for the place |
| Look for the clean run again where the room ends | Owned strings of 4 KB +30 % |
| Write in place into any arena, also a new one | One reply of 2 KB in a new arena -2 % instead of -35 % |
| 1,024 bytes in the frame | One reply of 2 KB -21 % instead of -35 % |
