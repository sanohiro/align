# Stable merge selection trials

Retain [Plan 294](294-sort-merge.md)'s branch on a strict right-before-left
comparison. [Rust's forward merge](https://github.com/rust-lang/rust/blob/1.91.0/library/core/src/slice/sort/stable/merge.rs#L79-L92)
suggested selecting the source and advancing cursors from a single
comparison. Two local MIR experiments tried this in both pass directions.

1. Select one index for the element and key. Add complementary zero
   or one increments to the source cursors.
2. Load both values and select the winning element, key and next cursors.

Both passed 417 full-output comparisons, including ties, run boundaries
and unordered scores. Compare baseline arm64 macOS release objects
without runtime LTO, linked with a common runtime. Each percentage is
the median paired change in thread CPU across six alternating pairs.
The ID kernel builds indices, stably orders them by decreasing f64 score
and takes 256 results. Partial input uses one swap per hundred entries.

| Input | Select index | Select values |
| --- | ---: | ---: |
| 128,256 shuffled integers | −25.6% | −28.8% |
| 128,256 integers with 16 distinct keys | +72.5% | +65.2% |
| 32,768 IDs with synthetic logits | −4.6% | +3.5% |
| 32,768 IDs with 16 score levels | +91.6% | +111.2% |
| 32,768 IDs with partial order | +253.7% | +276.0% |

ID kernel text shrank from 1,416 bytes to 1,320 and 1,352 respectively.
The size savings and gains on shuffled integers do not justify the
regressions on repeated and partially ordered inputs. Neither trial
changes the compiler.
