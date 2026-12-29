# NFC of the changing parts only

`pkg.unicode.nfc` copied an input which passes the quick check. Any other input
was decomposed, sorted and composed completely, although a decomposed accent
or voiced sound mark affects only its neighbours. File names from macOS and
text from some input methods have this form.

A character whose combining class is zero and whose quick check property is
"yes" is a boundary: it never combines with earlier text, and no mark moves
across it ([UAX #15, section 9](https://www.unicode.org/reports/tr15/#Detecting_Normalization_Forms)).
The changing part of a text starts at the last such character before one that
fails the check, and ends at the next. Only these parts use scratch storage;
the text between them is copied.

Two smaller changes: blocks of 16 bytes below `0xcc` hold only scalars below
U+0300, which all pass the check, and the three sorted Unicode tables have an
index of the first entry for each 256 scalars, built at compile time.

The allocation order stays: scratch first, then one output of the exact
length. The scratch size is the exact number of decomposed scalars in the
changing parts. This replaces the layout decision of
[Plan 331](331-nfc-quick-check.md) and its test: an unchanged input needs no
scratch size at all.

| Boundary | Owner |
| --- | --- |
| Boundaries between parts | `unicode_nfc_parts_match_whole_text_normalization`: all triples of 27 critical characters and 60,000 longer texts against normalization as one part |
| Unicode 16 behavior | `unicode_nfc_conformance`, `unicode_nfc_starters_match_properties` |
| Admission and failure order | `unicode_nfc_native_admission`, `unicode_nfc_allocation_lifecycle` |
| Source behavior | `pkg_unicode` driver suite |

## Decision

Keep. Apple M1, release runtime, about 4,090 bytes, smallest of 50 batches.

| Text | Before | After |
| --- | ---: | ---: |
| Decomposed Latin accents in words | 224.6 µs | 37.0 µs |
| Decomposed voiced kana | 102.9 µs | 32.3 µs |
| Composed Latin accents | 4.4 µs | 1.5 µs |
| Composed Japanese | 4.4 µs | 4.7 µs |
| Composed Hangul | 4.8 µs | 5.4 µs |
| ASCII | 0.39 µs | 0.38 µs |
