# Read XML by the document and by blocks

After plans [322](322-xml-ascii.md), [325](325-xml-literal-runs.md) and
[384](384-xml-reader-traversal.md) `xml.parse` still took 2.2 to 2.8 ns for each byte of a long text,
and 0.9 µs for the smallest document. It

- decoded each character of a text, a value, a name and a comment, and compared it with the ranges
  of XML;
- wrote 20 KiB of a new reader and 18 KiB of tables of its own before it used an entry of them;
- searched each text for its end, and then read it again for what is not allowed in it;
- hashed the name of each attribute byte by byte and compared it with all earlier ones.

A walk over the document parsed each tag once more in the same way, and hashed the fixed fields twice
for each event. A text or a value was read twice, for its length and for its bytes, and a reference
in it was decoded both times.

## Rule

| Boundary | Rule |
| --- | --- |
| Accepted documents, events, names, values, texts, statuses, ownership, one exact allocation, the eight symbols | Unchanged. |
| Characters | All bytes of a document are looked at together, before its grammar. A control byte other than a tab and the two line ends is refused everywhere. U+FFFE and U+FFFF are the only other characters which XML refuses and UTF-8 has. A second pass looks for them where a byte 0xEF is in the document. No branch is taken on a byte, so the compiler makes blocks of both loops. |
| Names | A table has the class of each byte. Only a character which is not ASCII is decoded. |
| Texts and values | `<` or the quote is searched first, then what is not allowed or is a reference before it. |
| Attributes of an element | A key of the length and of the first and the last bytes, up to eight of each. 64 bits remember which keys have been there. Only where the bit of a new name is set, its key is compared with the others, and the bytes where that is equal. |
| Tables of names and attributes | Written as far as they are used. An entry is only read below the depth or the count. A reader has 16,448 bytes instead of 20,592. |
| Fixed fields of a reader | One tag over all of them, whose words do not wait for each other. `next` reads them once and writes them once. Where it fails, they stay as they were. |
| Entries | As in plan 384: each has a tag, which the call that reads it checks. |
| A decoded text or value | One pass. It is never longer than its source, because no reference is shorter than its character. Up to 256 bytes are decoded on the stack and copied, more of them in an allocation of the length of the source, which is then cut to the length of the result. A text with nothing to decode is copied once. |
| A stored text | It is copied without a second look at its encoding, which every getter checked again before. `parse` has checked the whole document and the reader owns it. A reference is read again, and one which cannot be read any more leaves the output empty as before. |
| Behind the root | `next` goes to the end of the document. Only spaces and comments are there. |

`block_search.rs` is new. The block looks of [plan 439](439-csv-cells-in-place.md) and two helpers for
marks in words have moved there from `csv.rs` and `json_number.rs`. `find` is the search of plan 439
for a quote, now for any one byte. `find_before` is new and finds one of a few before a known end.

Two functions of an attribute are out of line, the one which searches the end of its value and the
one which takes it, and so is the look at a character of a name which is not ASCII. The rest of a
start tag is inlined into the pass. The measurements below decided this: all of it inlined and all of
it in a function were slower.

## Owner

`documents_and_damaged_ones_are_read_as_the_grammar_says` is new. It makes 30,000 documents, damages
two thirds of them at one or two places, and compares the status, all events and all values with
those of a plain reader in the test, which follows the grammar one production after another.
`a_refused_character_is_found_at_every_place`, `a_name_is_one_attribute_among_many`,
`each_getter_has_its_events`, `a_change_of_any_field_of_the_state_is_rejected`,
`a_text_which_cannot_be_decoded_any_more_is_not_published` and
`the_first_needle_is_found_from_every_place` are new too. The exact sizes of all allocations are in
`allocation_ownership_is_exact_for_parse_getters_and_drop`, one pass for each text or value in
`cursor_getters_do_not_rescan_historic_names_and_owned_views_take_one_pass`, and every size of the
room for a decoded text in `literal_runs_are_kept_in_every_kind_of_text`.

Of 101 changes of single conditions, 93 are found by these tests. Three of the others only cost time.
The other five cannot be observed: a later check refuses the same documents, or a checked document
has no place where they matter. The library tests of the runtime, these among them, also pass on
Linux, on ARM64 and in an emulated x86-64 container. Times on x86-64 were not measured.

## Sources read

| Source | What it does | Align |
| --- | --- | --- |
| pugixml v1.15, [`gap`](https://github.com/zeux/pugixml/blob/v1.15/src/pugixml.cpp#L2459-L2499) and [`strconv_escape`](https://github.com/zeux/pugixml/blob/v1.15/src/pugixml.cpp#L2501-L2639) | Decodes a text inside the document in one pass. What follows a reference is moved over the bytes it has left. | The document has borrowed views and stays as it is. One pass into other storage was worth a trial and is kept. |
| pugixml v1.15, [scan of a class](https://github.com/zeux/pugixml/blob/v1.15/src/pugixml.cpp#L2649) with a [table](https://github.com/zeux/pugixml/blob/v1.15/src/pugixml.cpp#L1893-L1912) | Four bytes for each turn of the loop. A name may have any byte above 127. | The table is kept, with the ranges of XML for the rest. Four bytes a turn were tried and are not kept. |
| quick-xml v0.38.3, [`unescape_with`](https://github.com/tafia/quick-xml/blob/v0.38.3/src/escape.rs#L253-L303) | Searches `&` and `;` together and decodes in one pass into a string with room for the source. That string keeps its room. | The same single pass. Align promises an exact allocation, so it is cut or copied. |
| roxmltree v0.21.1, [`consume_reference`](https://github.com/RazrFalcon/roxmltree/blob/v0.21.1/src/tokenizer.rs#L971-L1011) | Reads a name of any length and compares it with the five. | Align compares the bytes with the five names and has no name to search. Nothing to try. |

## Decision

Keep. Apple M1, release runtime, best of seven runs, the versions alternating. "Parse" makes a copy of
the document, parses it, reads one event and drops the reader. "Walk" reads all events, with the name
and all attributes of each start and with each text.

| Document | Size | Parse before | Parse after | Change | Walk before | Walk after | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Listing of 1,000 objects | 229 KB | 642.4 µs | 112.4 µs | -83 % | 1,858 µs | 459.0 µs | -75 % |
| Listing of one object | 436 B | 2,113 ns | 331 ns | -84 % | 4,189 ns | 883 ns | -79 % |
| SOAP envelope | 292 B | 1,804 ns | 275 ns | -85 % | 3,356 ns | 704 ns | -79 % |
| `<a>1</a>` | 8 B | 910 ns | 76 ns | -92 % | 1,019 ns | 120 ns | -88 % |
| 1,000 shapes, 7 attributes each | 91 KB | 222.5 µs | 88.9 µs | -60 % | 1,159 µs | 373.9 µs | -68 % |
| 300 news items with a comment | 95 KB | 267.3 µs | 37.2 µs | -86 % | 759.6 µs | 181.3 µs | -76 % |
| Paragraphs of 430 bytes | 88 KB | 237.4 µs | 14.1 µs | -94 % | 284.0 µs | 33.6 µs | -88 % |
| Paragraphs with 18 references | 56 KB | 112.9 µs | 38.0 µs | -66 % | 295.8 µs | 88.1 µs | -70 % |
| Escaped markup, random pieces | 44 KB | 93.6 µs | 53.0 µs | -43 % | 279.8 µs | 150.6 µs | -46 % |
| The same in one text | 43 KB | 86.0 µs | 56.6 µs | -34 % | 232.2 µs | 129.0 µs | -44 % |
| Japanese text | 74 KB | 181.6 µs | 18.5 µs | -90 % | 313.3 µs | 37.0 µs | -88 % |
| Japanese text with fullwidth signs | 65 KB | 183.8 µs | 18.1 µs | -90 % | 300.8 µs | 36.2 µs | -88 % |
| CDATA sections of 310 bytes | 64 KB | 140.3 µs | 20.7 µs | -85 % | 315.5 µs | 50.9 µs | -84 % |

The CSV reader and the JSON decoder, which now share the module, are the same: 27 cases of CSV
within 1.5 %, 57 of JSON within 2 %.

## Not kept

| Trial | Result |
| --- | --- |
| The characters in one loop over blocks of 32 bytes and the two bytes behind each. | Parsing 4 to 18 % slower. |
| Names and texts searched by a loop over sixteen bytes which the compiler makes a block of. | Shapes 43 % and listings 28 % slower, since most names are short. The search was not inlined for CSV, whose texts became 15 to 32 % slower. |
| The end of a name by the classes of a block. | Shapes 44 %, listings 17 %, news 20 % slower. |
| All of a start tag in the pass. | Shapes 18 %, the smallest document 10 % slower. |
| All of a start tag in a function. | Listings 23 %, news 16 % slower. |
| Four bytes of a name for each turn, as in pugixml. | News 5.5 and the envelope 6.6 % faster, listings 3.7 and the smallest document 10 % slower. |
| A table for the five names of references, without a branch. | Walks with references 20 to 27 % slower, in random order too: the next place in the text waits for the length of the name, which the branches guess. |
| A text left in the allocation of the length of its source. | As fast. Each such text would hold more than it has. |
| All of a reference inlined, numbers too. | Escaped markup 10 % faster, paragraphs with references 3 % slower. |
| One function for the numbers of both bases. | Escaped markup 13 % faster, paragraphs with references 7 % slower. A function for each base has no loss. |
| The mark of a word in a function of its own, shared by the looks at one and at two words. | Quoted cells of CSV with doubled quotes 13 to 14 % slower. |
