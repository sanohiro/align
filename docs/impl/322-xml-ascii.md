# ASCII decoding in the XML reader

**Current characters:** [plan 440](440-xml-by-the-document.md) looks at all characters of a document
together and decodes only the wide ones of a name.

[pugixml v1.15](https://github.com/zeux/pugixml/blob/v1.15/src/pugixml.cpp#L2712-L2759)
scans ordinary text bytes before handling markup, line endings and
references. Align keeps the [reader input](std-design/xml.md) immutable.
In `next_char`, an ASCII byte already represents its own scalar. Return it
directly after the bounds check. A successful read proves that the next
offset fits and is at most the slice length.

## Closure

| Boundary | Invariant and verification |
| --- | --- |
| Decode | Keep whole-document UTF-8 admission. Keep the checked width, bounded slice and strict UTF-8 decoder for every non-ASCII lead. Check every ASCII byte at a nonzero offset, the end of the slice and invalid multibyte transitions in `ascii_scalars_preserve_xml_character_checks`. Keep `unicode_names_and_text_are_preserved` and `malformed_utf8_cursor_boundary_is_rejected_without_unchecked_decoding`. |
| XML rules | Preserve name predicates, XML character ranges, entity parsing, comments, CDATA, line endings and attribute whitespace. Check literal controls before publication, `invalid_profile_matrix_rejects_before_publication`, `document_profile_and_event_stream_are_exact` and driver `std_xml::xml_reader_emits_the_exact_normalized_event_stream`. |
| Ownership | Keep the input and shell, borrowed names, two checked normalization passes and independent owned results. Preserve failure cleanup and Drop. Run `xml::tests` with `alloc-count`, including `allocation_ownership_is_exact_for_parse_getters_and_drop`. No ABI, type, move, compiler control flow, generic, interface or cache changes. |
| Cost | Compare linked release archives on tiny and long ASCII, multibyte and escaped text. Separate admission with Drop, event iteration and repeated owned text retrieval from full consumption with builder freeze and Drop. Include late invalid controls. |

## Linked comparison

Compile one C caller against the two release archives on Apple M1.
Prepare each mutable input copy outside timing. The document has one
element, one attribute with a CRLF and a reference, and repeated
eight-byte bodies (`abcdefgh`, `雪雪é` or x followed by an ampersand
reference and CRLF). Verify normalized bytes and independent owned
results after freeing the reader. Check rejection with the last text
byte replaced by 0x01 or 0x80.

Full consumption includes parse, events, names, attribute and text
getters, gathering the owned bytes into a string builder, freeze and
release. Use one warm batch per measured batch and 24 alternating
pairs. Times are median thread CPU µs per call. Changes use medians
of paired ratios.

| Body | Bytes | Original | Direct ASCII | Change |
| --- | ---: | ---: | ---: | ---: |
| ASCII | 8 | 2.95 | 2.88 | −4.5% |
| ASCII | 65,536 | 1,102 | 633 | −42.6% |
| Multibyte | 8 | 2.88 | 2.83 | −3.2% |
| Multibyte | 65,536 | 692 | 687 | −0.5% |
| Escaped | 8 | 2.79 | 2.72 | −3.2% |
| Escaped | 65,536 | 406 | 242 | −41.1% |

The large ASCII admission and release case alone fell from 339 to
202 µs. Getting and releasing the text from an existing reader fell
from 720 to 400 µs. Both long ASCII and escaped full runs improved in
all 24 pairs. The initial 12-pair run measured a 2.7% regression for
long multibyte text. Treat that case as inconclusive. Linked Mach-O
text went from 220,708 to 220,664 bytes.
