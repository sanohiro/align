# Searches ahead of a loop

Candidate 2 of the [survey of the libraries](500-survey-of-the-libraries.md). Sixteen loops of align-llm look like this:

```align
loop {
  if cursor >= source.len() { break }
  line_end := match source[cursor..source.len()].find("\n") {
    Some(offset) => cursor + offset,
    None => source.len(),
  }
  ...
  cursor = if line_end < source.len() { line_end + 1 } else { source.len() }
}
```

Each search begins where the last one ended. So it waits for the load of 64 bytes, the comparison and the count of bits before it, about 30 cycles in
which the processor has nothing else of the loop to do. That is why [fewer instructions](501-a-text-and-its-own-trim.md#rejected) did not help.

## Rule

The places of the byte are found ahead and wait in a list. The next search takes one from there: a load whose address depends on no other search.

| Part | Rule | Why |
| --- | --- | --- |
| Which searches | `find` of a literal of one byte in `s[at..s.len()]`, where the loop around it stores the binding `at` and does not store `s`, which is a `str` or a `string`. At most four lists in a function, for the innermost loops first | The form of all these loops. `searches::plan` reads it from the finished MIR, as [`cursor`](469-puts-in-the-program.md) does, and changes nothing there |
| The bytes stay | No statement of the loop has an operand or a target of a type which could be or hold a view that writes bytes: slices, buffers, handles, functions. Exceptions are statements which only read | The checker refuses a change of what a text views, but [two views of the same bytes](498-views-apart-in-nests.md) may exist, and one of them may be writable |
| Lists of a function | Loops of which none can begin while the other one runs take turns with the same lists | Each takes 824 bytes of the frame. With one for each search a function of twelve such loops overflowed the stack between 500 and 1,000 calls of itself, where it reached more than 1,000 before |
| In the program | The list is in the frame, 824 bytes, and is emptied where control enters the loop. A search takes the next place if that is not in front of `at`, and if `at` is behind the place which was taken last | So no place between is left out, wherever the program jumps to |
| `align_rt_str_find_next` | Otherwise it goes on behind what is known, or begins anew at `at`. It marks one block of 64 bytes the first time, then two, four, up to sixteen, and stops while a whole block still has room | A loop which ends with its first line has done what one search does |
| | The first four places of a block are written in any case, the others in groups of four | How many lines end in a block has no pattern |
| | After sixteen blocks without the byte, `memchr` finds the next one | It is better at long ways |

Results are those of the single searches for every `at`, so nothing of this can be seen in a program.

## Measurements

Apple M1, `count.py`, in turns, best of 8. A virtual machine ran beside it.

| | Instructions, millions | Cycles, millions | |
| --- | ---: | ---: | ---: |
| `--index` of align-llm, plan 501 | 24,030 | 8,242 | |
| This | 27,651 | 5,869 | -28.8 % |
| Again, best of 3 | | 9,188 to 6,763 | -26.4 % |

The index is the same bytes. The main program of align-llm has nine such searches, all with a list, and no other search for a text. The other programs have the same instructions within 0.3 %, except for `--select-tests` with 0.8 % fewer.

| `text_lines_by_place`, cycles for each byte | Before | After | Rust, `split` |
| --- | ---: | ---: | ---: |
| 100,000 bytes | 0.53 | 0.37 | 1.25 |
| 100 bytes | 0.62 | 0.81 | 1.25 |

A text of 100 bytes takes 19 cycles more: the empty list and the call. This is the price, once for each loop.

## What others do

- simdjson [writes the places of all structural characters](https://github.com/simdjson/simdjson/blob/6b4cc9756f20ae644367a2c61d9ecd3e9bb72743/src/generic/stage1/json_structural_indexer.h#L64-L118) of a
  text in front of the parser, with a fixed number of writes for each block. Here the list is short and made on the way.
- `memchr` has [an iterator](https://github.com/BurntSushi/memchr/blob/9a179612d1a534ccd33546b9b21b44cc4ab3dfa6/src/arch/generic/memchr.rs) which begins a new
  search behind each place, and the lines of Rust do so too.

## Owners

| Rule | Owner |
| --- | --- |
| Which loops have a list: the form of the search, at most four, and writes, lent views, buffers and function values, each alone | `a_list_needs_a_text_which_the_loop_keeps` in `search_ahead` of the driver |
| Loops in a row share a list, loops in one another do not, and the results stay | `loops_take_turns_with_lists` |
| A list is empty at each entry of its loop, and a `string` has one | `each_entry_begins_with_an_empty_list` |
| The results in programs: lines of many lengths, jumps in both directions | `places_found_ahead_are_those_of_single_searches` |
| The results of the runtime for texts of 0 to 9,999 bytes and six densities, and no read outside of a text | `places_found_ahead_are_those_of_plain_searches`, `nothing_is_read_outside_of_a_text` in `align_runtime` |
| The size of the list on both sides | `the_list_has_the_size_of_the_runtime` |

## Rejected

Trials in a program of Rust, lines of the sources of align-llm, ns for each line:

| Trial | ns | |
| --- | ---: | --- |
| One search after another | 12.8 | |
| The marks of 64 bytes, kept for the next searches | 11.8 | Whether a block has one more line is not foreseen |
| The same of 128 bytes | 10.1 | |
| A list, four blocks at most | 5.9 | |
| A list, sixteen blocks at most | 4.5 | Taken |

## Left

- `rest = rest[at + 1..]` with `rest.find("\n")`, where the text itself moves. No consumer has it.
- A needle of more than one byte, and `find_any`.

## Review

One independent reading of the whole change found no defect in the code. Two gaps of the owners were closed: a loop which is entered again with another
text, and the conditions of the analysis which had no case of their own.
