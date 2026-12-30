# Literal runs in XML getters

**Current getters:** [plan 440](440-xml-by-the-document.md) decodes a text in one pass, with block
looks instead of `memchr` for each run.

[pugixml](https://github.com/zeux/pugixml/blob/v1.15/src/pugixml.cpp#L2712-L2759)
scans literal runs between escapes and line endings. Keep the
[Align reader](std-design/xml.md) immutable. Use the existing
[memchr searches](https://github.com/BurntSushi/memchr/blob/a61ac1a3638e8b6bdc42226ad38431e626a02c72/src/memchr.rs#L5-L98)
to find markup and delimit ordinary and CDATA runs. Search attribute
bytes once for all four delimiters. Two independent searches of an
unbounded suffix could repeatedly rescan it when only one kind occurs.

## Closure

| Boundary | Invariant and verification |
| --- | --- |
| Admission and events | Find the first literal `<` or the end of the slice. Preserve XML character checks, reference parsing, UTF-8 admission, comment and CDATA boundaries, and text coalescing. Run `ascii_scalars_preserve_xml_character_checks`, `invalid_profile_matrix_rejects_before_publication`, `document_profile_and_event_stream_are_exact` and driver `std_xml::xml_reader_emits_the_exact_normalized_event_stream`. |
| Owned getters | Size then fill the selected span. Handle CR and CRLF everywhere, references outside CDATA, and literal LF and tab in attributes. Never reinterpret decoded references. Each literal advances by at least one byte. ASCII delimiters cannot split valid UTF-8. Check every run in both passes and bound each copy by the exact output length. Exercise long multibyte runs, isolated and embedded malformed bytes, whitespace, references and short output in `literal_runs_are_checked_in_both_normalization_passes`. |
| Ownership and work | Keep one exact allocation for nonempty output, independent results, canonical empty, failure cleanup, borrowed names, cursor state and Drop. Run `xml::tests` with `alloc-count`, including `cursor_getters_do_not_rescan_historic_names_and_owned_views_take_two_passes` and `allocation_ownership_is_exact_for_parse_getters_and_drop`. No ABI, type, move, control flow, generic, interface or cache changes. |
| Cost | Compare [the same linked probe](322-xml-ascii.md#linked-comparison) against direct ASCII decoding. Check tiny and long ASCII, multibyte and densely escaped input, late illegal controls and malformed UTF-8. Separate event traversal, admission and repeated getters from full consumption. Measure linked text size. |

## Linked comparison

Use the Plan 322 caller on Apple M1 with eighteen alternating pairs per
variant. The baseline includes Plan 322. Medians below are thread CPU µs
for full consumption. The relative change is the median of paired ratios.

| Body | Bytes | Baseline | Batched | Change |
| --- | ---: | ---: | ---: | ---: |
| ASCII | 8 | 2.80 | 2.75 | −0.3% |
| ASCII | 65,536 | 620 | 194 | −69.1% |
| Multibyte | 8 | 2.78 | 2.79 | −0.2% |
| Multibyte | 65,536 | 676 | 307 | −54.7% |
| Escaped | 8 | 2.67 | 2.71 | +0.4% |
| Escaped | 65,536 | 244 | 194 | −19.6% |

Each long full case improved in all eighteen pairs. Treat tiny differences
as noise. On large ASCII the event walk alone fell from 22.7 to 1.95 µs.
Repeated text retrieval including release fell from 396 to 8.56 µs.
With dense references and CRLF the same retrieval fell from 111 to
106 µs, improving in fifteen pairs. No extra staging buffer is used.

Keep the isolated ASCII check inline and share the longer run search
between passes. Share one single-byte search between CDATA and markup.
Linked Mach-O text grew by 1,348 bytes from 220,664. The first version
with separate single-byte searches grew by 3,384 bytes. A scalar ordinary
delimiter search saved only 364 of those bytes and cost throughput.
Combining sizing and writing in one function with an optional destination
increased dense escaped retrieval time by 37%. Sharing just the single-byte
search while calling the full literal helper even for isolated ASCII
cost 6% there. These are isolated local comparisons.
