# A text and its own trim

Candidate 1 of the [survey of the libraries](500-survey-of-the-libraries.md), and a try at candidate 2.

`align-llm --index` spent 23 % of its time in trims. Its loops over lines have this condition, and most lines fail it at once:

```align
if line == line.trim_start() && trimmed.starts_with("import ") {
```

## Rules

| Rule | Why |
| --- | --- |
| `s == s.trim()`, also with `trim_start`, `trim_end`, `!=` and the operands exchanged, becomes `Rvalue::StrIsTrimmed` if `s` is a binding of type `str` | A trim keeps a text if it is empty or has no white space at the ends asked about. That is one byte of each end, and no call |
| It is one value in MIR, and codegen makes the branch for the empty text | With blocks in MIR a trim bound before it no longer [waits for its reader](459-trims-in-the-arm-that-reads-them.md): 3 % more instructions than before the plan instead of 22 % less |
| Its operands are not lowered ahead by the worklist of eager expressions | The trim would stay there, read by nobody |
| The trims of the runtime look at a word of eight bytes, take the byte behind the spaces out of this word by a shift, and read a text of less than eight bytes as one word | The word went to the stack and one byte of it came back. Short texts went byte by byte |
| A text with tabs or line feeds among its spaces goes to a function of its own, jumped to as the last step | The others need no frame |

An owned `string` keeps the comparison as it was. Nobody compares one with its trim.

## Measurements

Apple M1, `count.py 5`, in turns. Millions:

| `--index` of align-llm | Instructions | Cycles | |
| --- | ---: | ---: | ---: |
| Plan 499 | 30,640 | 8,852 | |
| The trims of the runtime | 29,396 | 8,577 to 8,810 | -2.2 to -3.3 % |
| And the comparison | 23,995 | 8,050 | -9.1 % |

The index is the same bytes. The other real programs have the same instructions within 0.3 %. `text_own_trim`, the words of a text which are their own
trim, 4,000 of them: 3.5 to 2.5 cycles for each (Rust 30, by `trim_matches`). `text_trim` stays at 2.0.

## What others do

- Go [trims byte by byte](https://github.com/golang/go/blob/982c49d98fa013f8f6bba035f22b095a9163ca01/src/strings/strings.go#L1093-L1120) with a table of the
  ASCII white space, and so does
  [Rust](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/core/src/slice/ascii.rs#L237-L249) without a table.
- `memchr` [looks at the first block alone](https://github.com/BurntSushi/memchr/blob/9a179612d1a534ccd33546b9b21b44cc4ab3dfa6/src/arch/generic/memchr.rs#L143-L228),
  then at four at once, then at single ones again.
  [That of Arm](https://github.com/ARM-software/optimized-routines/blob/41e5ae54ce6eac3411cd7c51eb40068fbf187601/string/aarch64/memchr.S#L49-L104)
  always looks at 32 bytes.

## Owners

| Rule | Owner |
| --- | --- |
| Which comparisons are asked by their ends, and that no trim is left | `a_binding_and_its_own_trim_are_compared_by_their_ends` in `align_mir` |
| Every ASCII byte at either end, alone and around another, all three trims, both operators | `str_equal_to_its_own_trim` in `m5` |
| A trim before the comparison still waits | `a_trim_waits_for_the_only_arm_that_reads_it` |
| The trims of the runtime: every byte at every depth from 0 to 26, with what may follow | `trims_find_the_first_byte_behind_every_depth_of_whitespace` |

## Rejected

| Trial | Why |
| --- | --- |
| `find` of one byte: 64 bytes at once up to byte 320, then `memchr` | 0.4 % fewer instructions of `--index`, cycles the same within 0.1 % |
| `find` of one byte in 17 to 64 bytes with four loads instead of eight | As above, 0.3 % and 0.2 % |

`find` stays a candidate by its share, 26 % of `--index` before this plan. What it does inside is not the matter; the program's checks around it may be.
