# Short owned texts are copied without a call

Three quarters of the clones which plan [446](446-empty-texts.md) leaves in align-pipeline, and almost
half in align-llm, are of a literal, most of them shorter than 40 bytes. `align_rt_str_clone` copied
them with `memcpy`, whose way depends on the length. The pieces of a builder have been copied by their
two ends since `copy_text` was written.

## Rule

| Boundary | Rule |
| --- | --- |
| Up to 64 bytes | `align_rt_str_clone`, `owned_str_copy`, and a builder whose text is still in the storage of its header when it becomes a `string`, copy with `copy_text`: the first and the last bytes, which may overlap. |
| More | `memcpy` as before. `copy_whole_text` asks for this first, because a value of its own is more often long than a piece is. |
| Every source | `align_rt_str_clone` serves a clone in Align, `path.join` with an empty side and the value of an environment variable. `owned_str_copy` serves the names, values and texts of XML, the target of a symbolic link, the host of an endpoint, the facts about the machine, and the contents of files, which are long and pay one comparison. |
| Left as they are | `path.join` of two parts and `path.normalize`, whose result goes to a system call; the names of a directory and the addresses of a host, which come from one; `regex.replace` and the NFC of a text, whose search costs far more. Not measured. |
| Unchanged | The size of the allocation, the empty text without one, the refusal of a negative or too large length, and what is read and written. |

## Owner

| Cell | Owner |
| --- | --- |
| Every length from 0 to 200 at three alignments of the source, the bytes on either side of the copy, all three callers | `whole_texts_are_copied_at_every_length_and_nothing_beside_them` |
| Allocations are counted as before | The library tests with `alloc-count` |

Four changes are found: each caller one byte short, and seventeen bytes as two ends of eight. With
the limit at 65 nothing changes but the time, because `copy_text` calls `memcpy` for more than 64 too.
The library tests of the runtime pass on macOS, also with `alloc-count`, and on Linux on ARM64 (1,012).
On emulated x86-64 only the owner above was run. All 5,446 tests of the compiler and the driver pass on
macOS. The code is the same for every target, and only the M1 was timed.

## Decision

Keep. Apple M1, release build, set `clones`, best of 12 runs, the versions alternating, ns for one text
with its free.

| Case | Before | After | Change |
| --- | ---: | ---: | ---: |
| Clone of 4 bytes | 13.7 | 12.3 | -10 % |
| 14 bytes | 14.6 | 12.5 | -14 % |
| 24 bytes | 14.6 | 13.1 | -10 % |
| 40 bytes | 15.5 | 13.3 | -14 % |
| 100 bytes | 15.5 | 15.7 | +1 % |
| 1,000 bytes | 46.1 | 46.3 | 0 % |
| 1 to 32 bytes in no order | 24.00 | 16.67 | -31 % |
| Builder with one text of 14 bytes | 18.4 | 17.4 | -5 % |
| Builder with one text of 1 to 32 bytes in no order | 28.3 | 21.5 | -24 % |

Set `xml`, the walks which read every name and value: three documents rich in attributes -4 to -6 %, RSS
-4 %, HTML and text -1 to +1 %. Parsing alone does not change.

The records of the set `empty-texts`, one or two of whose texts are filled, take another 19 % less.

## Not kept

| Trial | Result |
| --- | --- |
| `copy_text` alone, which asks for more than 64 bytes last | The same, but 100 bytes +5 % |

No other project was read for this. It is the copy which Align has for pieces, in the place of a call.
