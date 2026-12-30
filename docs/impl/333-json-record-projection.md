# Indexed JSON record costs

Replaced by [plan 412](412-json-rows-in-one-pass.md), which keeps the exact spelling of learned keys.

[Mison §5](https://www.vldb.org/pvldb/vol10/p1118-li.pdf#page=7)
predicts key ordinals and verifies them against the record. Align also
rejects duplicate declared keys in projected records. Try learning the
exact source spelling of skipped keys. Compare this separately from
sizing the private AoS staging vector from the validated row count.

## Implementation closure

| Boundary | Condition and owner |
| --- | --- |
| Admission | Keep [Plan 187](187-indexed-json-array-grammar.md) and its UTF-8, complete iterative syntax and object checks before the SIMD index or decoded storage. Keep the existing index length limit. No retained syntax metadata. Use `indexed_json_record_array_grammar_matrix` and the deep-nesting and allocation owners. |
| Storage | Bound AoS reservation by checked rows times stride, the existing 1 GiB ceiling and the old hint where necessary. Reject no new inputs. Zero each row only on entry. Do not expose the private Vec, change allocation families or publish before success. Preserve empty arrays, SoA layout and arena allocation timing. Check the production hint directly in `indexed_json_staging_hint` for empty, wide, input-bound, cap and overflowing size cases. |
| Prediction | Learn only from fallback with complete declared-field and duplicate checks. A skipped key may be reused only on a byte-exact match of the full delimited raw key with an unescaped opening quote. Borrow from immutable source for this call only. Retain the full semantic lookup on any miss, including escaped spellings, whitespace and names that become declared. A changed field count still forces fallback. Keep an unlearned state distinct from zero keys, including the first empty record. Both declared and skipped byte comparisons must start after the record opener or previous direct colon. This keeps all guesses disjoint even when learned key lengths grow while actual keys shrink. Test the start bound and escaped opening-quote suffix rejection at the byte helper in `indexed_json_raw_key`. Cover both destinations, identical and changed skipped keys, an escaped declared duplicate, suffix ambiguity, empty keys and nested unknown values in the grammar matrix. |
| Writes | Keep the same order, selected-token boundary, optional fields, escaped-string fallback and partial-owner cleanup before fallback or failure. No change to error precedence, branch exits, Drop, source nulling, ownership transfer or returned views. Run runtime JSON owners with allocation counts and driver grammar, typed, numeric and SoA owners. No ABI, IR, generic, interface or compilation-mode change. |
| Cost | Compare equal native kernels against both release runtimes, complete the repository full and projected benchmarks, and report memory costs. No throughput threshold. |

## Local comparison

Keep the learned raw spelling and store each direct colon's byte
offset in the already consumed prefix of the SIMD index. The number
of direct colons collected for one row never exceeds the number of
entries read. Both decoders consume that prefix before the next row.
The prediction uses 16 bytes per ordinal on this arm64 host, up from
4. Removing the separate 8-byte position vector offsets part of this
cost. These capacities scale with the widest row, independently of
the number of rows. The 53,057,608-byte input with one million rows
and a 32-byte stride now requests 32,000,000 staging bytes instead of
70,743,456. Reservation is distinct from resident memory.

One sealed native object per benchmark, linked separately to each
release archive. Both sides returned 249,799,604. Median thread CPU
times in milliseconds for ten alternating pairs after one warmup
follow. The last column uses individual paired ratios.

| Kernel | Before | After | Change |
| --- | ---: | ---: | ---: |
| json_soa full | 206.11 | 196.79 | −4.3% |
| json_soa AoS | 211.44 | 207.51 | −1.5% |
| json_soa projected | 200.63 | 172.20 | −13.8% |
| json_decode full | 211.99 | 208.06 | −1.9% |
| json_decode projected | 202.84 | 181.27 | −10.8% |

Changing just the reservation moved AoS time by +1.0%. Learning
spellings with a separate position vector cut projected SoA time by
12.6%. Using a second vector of byte offsets instead cut it by 12.3%.
