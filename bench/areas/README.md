# Small programs for each area

Each case is one function in Align beside the same work in C or Rust, as somebody would write it without
a thought about vectors. The table shows how far the generated code and `core` are from both. It is the
baseline of the [optimization loop](../../docs/impl/optimization-loop-handoff.md#what-counts).

```sh
bench/areas/run.py                          # every case, about two minutes
bench/areas/run.py --only 'sort|buffer'     # a regular expression over area/case
bench/areas/run.py --only par_map --time    # time, because cycles count every thread
bench/areas/run.py --csv --alignc FILE      # another compiler, with the libalign_runtime.a beside it
bench/areas/run.py --only text --keep DIR   # keeps the sources, the objects and the program
```

It needs `clang` 22 (`CLANG`), `rustc` and the libraries of the runtime in `LIBRARY_PATH`.
[`cases.py`](cases.py) holds the cases and the data, [`harness.c`](harness.c) the measurement.

- A row shows the length of the input, cycles for one element, and Align divided by the faster control.
  macOS counts the cycles of a process, which other programs disturb much less than time. Elsewhere the
  number is nanoseconds.
- The arms take turns, and the lowest of all runs counts. All get the same arrays. A row ends with
  `DIFFERENT` if the results or the written arrays differ, and then its numbers say nothing.
- A case gets the same arrays in each call, and the branch predictor learns short ones. `k=fresh:i64` is another number in each
  timed call, to make new input of them where branches count, as for sorting.
- `clang -O2` has `-fwrapv`, because integers of Align wrap. On an Apple computer it aims at `apple-m1`
  by itself, and `alignc` at the portable floor. `--align-cpu apple-m1` gives both the same.
- The C control is entered by a jump, as an exported function of Align is. Rust is in a library of its own.
- Controls without bounds checks are in C, those with them in Rust.
