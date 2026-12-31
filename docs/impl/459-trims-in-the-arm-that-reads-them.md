# Trims in the arm that reads them

Candidate 2 of the [survey](456-survey-of-real-programs.md#2-trims-in-place-and-only-where-needed).

`align-llm --index` spends a quarter of its time in `trim`, `trim_start` and `trim_end`. Its loops over lines look like
this, and most lines fail the first half of the condition:

```align
line := source[cursor..line_end].trim_end()
trimmed := line.trim()
if line == line.trim_start() && trimmed.starts_with("import ") {
```

## Rules

**Eight bytes in one step.** `trim` and `trim_start` compared one byte after the other, and the depth of indentation
changes from line to line, so the end of that loop was hard to foresee. `ascii_space_before` looks at eight bytes, takes
the first which is not a space from the count of zero bits, and returns if it is not whitespace either. Tabs and line
feeds, and the last seven bytes, go through the loop as before. The end of a text is still read byte by byte: nearly no
line ends with whitespace.

**A trim waits for its reader.** LLVM moves a call into a later block with the pass
[`sink`](https://github.com/llvm/llvm-project/blob/ca7933e47d3a3451d81e72ac174dcb5aa28b59d1/llvm/lib/Transforms/Scalar/Sink.cpp#L103-L253),
which `default<O2>` does not run, and instruction combining moves only what a single block reads. `late_trims` in
`align_mir` does it for trims, after a function is lowered:

| Condition | Why | Otherwise |
| --- | --- | --- |
| The result is stored in an immutable `str` which is no parameter | Its `let` is the only write | Stays |
| Only loads name the binding, and only the store reads the trim | No address of it leaves | Stays |
| A load exists which can be reached | A trim which nobody reads would fit any arm. That of a failed bounds check must hold the failure alone, and codegen refuses anything else there | Stays |
| The block ends with a branch, and one arm leads to every load. An arm has one predecessor | Each load sees the trim of the same turn of a loop | Stays |
| `a && b` stores `false` and meets the other way in a block which only branches on it: that way goes on to the other arm | Lowering of `&&` and <code>&#124;&#124;</code> | Counted as reaching both arms |
| Between the trim and the end of the block only the listed values are made, and only whole scalars and views are stored | The bytes of the text do not change and are not released | Stays |

It repeats this from the arm on. The receiver is a value and not read again. A trim cannot fail, writes nothing and
allocates nothing, so a program cannot see where it is done.

## Measurements

`--index` of align-llm, Apple M1, `apps.py run 3`, in turn:

| | CPU ms | Against the baseline |
| --- | ---: | ---: |
| Baseline `c455` | 4,550 | |
| Eight bytes in one step | 4,414 | -3.2 % |
| And a trim waits for its reader | 3,989 | -12.3 % |
| Trial: `sink` after `default<O2>` instead | 3,899 | -14.3 % |

The first two rows were measured in different runs; the baseline of the second was 4,562. The trial of `sink` moved no
other workload of the baseline by more than 1 %, except the states of the server by 2 %, within their spread. A pass
order of our own stays a question for the owner.

The index, the selected tests and the tokens are the same bytes as before. A build of align-llm from nothing takes
337.0 instead of 336.4 thousand million instructions, and its program is as large as before.

Left: `trim_end` with the test of its last byte in the program. It has 5 % of `--index` now, of which the call is a
part, and every call would grow.

## Owners

| Rule | Owner |
| --- | --- |
| Every byte at every depth from 0 to 26, with what may follow | `trims_find_the_first_byte_behind_every_depth_of_whitespace` in the runtime |
| Where a trim goes and where it stays, also when nobody reads it | `a_trim_waits_for_the_only_arm_that_reads_it` in `align_mir` |
| Writes, releases, a second store and an address keep it | `a_trim_passes_no_write_to_memory`. It fails without the condition on writes, and without the one on addresses. It also holds the rule of one predecessor |
| Bounds checks around a trim | `str_trim_around_bounds_checks` in `m5`, with and without the pass (a `mut` binding) |
| Results | `m5`, and the output of `--index` |
