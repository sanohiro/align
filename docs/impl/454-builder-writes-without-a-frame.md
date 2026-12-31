# The writers of a builder keep no registers

`builder.write` and `write_int` are the calls which programs make most, 5,300 and 1,700 times in the
sources of the consumers. `write` began by saving six registers, which it needed only where the text finds no
room and the builder grows, and across the copy of a text above 64 bytes. `write_int` saved two and called a
function which saves ten.

## Rule

| Boundary | Rule |
| --- | --- |
| A text which has room | `align_rt_builder_write` sets the new length first and copies last. So the function ends with the copy, and jumps to that of a long text. Since [plan 483](483-short-texts-in-the-program.md) it returns the length, so it calls that of a text above 256 bytes |
| An integer of at most sixteen digits which has 17 bytes | `align_rt_builder_write_int` and `_uint` write it with no call |
| All else: no room, a longer number, a failed builder | A function of its own with the same arguments, to which the first one jumps. It does what was done before |
| `write_pair`, `write_str_int_str` | As before. They share the writer of integers. Gone with [plan 483](483-short-texts-in-the-program.md) |
| Unchanged | Text, growth, limits, failures, a null builder, symbols, signatures (until [plan 483](483-short-texts-in-the-program.md)) and declared effects |

That a call at the end becomes a jump is left to LLVM. The result does not depend on it.

## Owner

| Cell | Owner |
| --- | --- |
| Texts of 0 to 70, 100 and 140 bytes and integers of every number of digits and both signs, by the functions which a program calls. In rooms from too small to 23 bytes too many, with a limit and with growth out of the storage, after a failure. The bytes after the storage must stay | `builder_writes_texts_and_integers_in_any_room` |

All 1,016 unit tests of the runtime pass, and 132 of ten driver tests which build texts. Nothing in the
compiler changed, so no output of it was compared.

No other source was read for this. The cost was in the machine code of the function.

## Decision

Keep. Apple M1, release runtime, set `builder-writes`, ns for 1,000 writes into a builder which has room, best
of six runs, the versions alternating.

| Write | Before | After | Change |
| --- | ---: | ---: | ---: |
| Ten bytes | 3,458 | 3,458 | 0 % |
| 1 to 32 bytes, mixed | 7,083 | 7,000 | -1 % |
| 100 bytes | 6,166 | 5,375 | -13 % |
| 1 to 200 bytes, mixed | 13,542 | 12,417 | -8 % |
| Integers of up to three digits | 5,708 | 4,625 | -19 % |
| Integers of mixed lengths and signs | 6,250 | 5,250 | -16 % |
| Two texts in one call | 9,208 | 8,500 | -8 % |
| Text, integer, text in one call | 9,875 | 9,750 | -1 % |
| A line of two texts, a name and an integer | 19,625 | 18,292 | -7 % |

The two calls for several pieces did not change but for their place in the program, so of the 8 % of the pair
nothing is claimed.

## Not kept

| Trial | Result |
| --- | --- |
| Texts above 64 bytes in the function for all else too | 100 bytes 12 % slower: a second call and a second look for room |
| The same with one form for one and for several texts | Ten bytes 6 % slower, 100 bytes 32 % |
