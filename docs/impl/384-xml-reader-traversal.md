# XML reader traversal

**Current tags:** [plan 440](440-xml-by-the-document.md) keeps the tags of the entries and has one
faster tag for the fixed fields. Attributes are compared by keys.

Every call on an `xml.reader` validated and hashed the complete shell, byte by
byte: the names of all open elements and all attributes of the current element.
Reading the attributes of one element was therefore quadratic in their number,
and each event cost time proportional to the depth. The
[design](std-design/xml.md) promises constant time for `name`,
`attribute_count` and `attribute_name`, and time linear in the input for a
traversal.

The shell now has one tag for its fixed fields. Each open element and each
attribute has a tag of its own:

* `next` checks the innermost open name when it reads an end tag;
* an attribute getter checks the selected entry before it changes the output;
* the entry's tag includes its index, and for an attribute the position of the
  start event. An attribute of another element or place does not pass. An open
  name is bound to its depth only; `next` compares its bytes with the end tag.

A tag mixes whole words. Each step is a bijection, so a change of any one word
always changes the tag, as with the byte-wise hash before.

The parser compared all pairs of attributes again after each attribute. It now
compares only the new one.

| Boundary | Owner |
| --- | --- |
| Damaged fixed fields | `getter_output_phases_are_distinct`, `a_change_of_any_field_of_the_state_is_rejected` |
| Damaged attribute or open name, untouched output, other entries readable | `damaged_entries_are_rejected_by_the_call_that_reads_them` |
| Entry of an earlier element | `an_entry_of_an_earlier_element_is_not_readable` |
| Duplicate names and equal keys | `forced_attribute_key_collision_confirms_bytes`, `a_name_is_one_attribute_among_many`, `invalid_profile_matrix_rejects_before_publication` |
| Source behavior | `std_xml` driver suite |

A damaged entry which no later call reads no longer aborts `Drop`. `Drop` uses
only the input range, which the shell tag covers.

## Decision

Keep. Apple M1, release runtime, 200 child elements, each with one text. The
traversal reads every name, attribute name, attribute value and text. Smallest
of 25 runs.

| Attributes | Depth | Parse before | Parse after | Traverse before | Traverse after |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 1 | 17.2 µs | 18.7 µs | 223 µs | 46 µs |
| 2 | 3 | 29.8 µs | 33.7 µs | 703 µs | 100 µs |
| 10 | 5 | 110 µs | 90 µs | 4,409 µs | 297 µs |
| 30 | 5 | 646 µs | 284 µs | 27,607 µs | 853 µs |
| 0 | 30 | 18.7 µs | 18.5 µs | 1,616 µs | 44 µs |
| 0 | 200 | 26.1 µs | 25.4 µs | 11,271 µs | 62 µs |
