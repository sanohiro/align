# Decimal significand trials

**Current reader:** [Plan 415](415-json-numbers-in-one-pass.md) reads the grammar and the
significand of a decoded JSON float in one pass. The reader below remains for a span whose
grammar is already checked, and for the numbers the one pass reads again.

[fast_float](https://github.com/fastfloat/fast_float/blob/v8.0.2/include/fast_float/ascii_number.h#L119-L157)
checks and accumulates eight decimal digits together. Try sharing
the [existing integer block](298-json-runtime.md) with JSON floating
input. The media tokenizer reads scores through `as_f64`. Voice speed
and LLM options use the same operation with shorter values.

## Implementation closure

| Path | Invariant and owner |
| --- | --- |
| Integer | Keep ASCII validation, sign, leading zeros and the 19-digit limit. One complete eight-byte word per group. Check `str_parse_i64_short_boundary_matches_decimal_oracle`, driver `str_parse_i64::grammar_range_and_imported_generic_parity` and `json_doc_number_form_selects_accessor`. |
| Significand | Only consume full digit groups within the validated number span. Skip leading zeroes without counting them against precision. Never include a decimal separator or exponent sign in a digit group. At most 19 significant digits fit the accumulator. Preserve point, fraction length, count discarded and access to the complete original token. Check `r63_numeric_grouped_significands_match_scalar`. |
| Rounding | Preserve saturated exponent arithmetic, exact fallback, destination-specific rounding, signed zero and overflow handling. Unscaled, undiscarded integer tokens up to and including 2^24 (f32) or 2^53 (f64) convert exactly in every rounding mode. Apply the sign afterward, including negative zero. Never use native floating multiply or divide for decimal scaling. Run `r63_numeric_` including host rounding and driver `m5` numeric routes. |
| Cost | Check both release archives against independent f32 and f64 oracles before timing. Compare parsed document access, full array parse plus access, both scalar decodes, short values, boundary lengths, exponents and tokenizer-like scores. |

Keep grammar, ABI, borrowed input, output publication and existing
allocation behavior. No change to error propagation, branches, moves,
joins, returns, drop, generic instances, interfaces or compilation modes.

## Local comparison

Keep one digit loop with a block-enabled instantiation for tokens
of at least eight bytes. A probe on every short digit made direct
small-integer decoding up to 4.5% slower. Splitting the two digit runs
slowed access to short fractions by 6.4%. Moving the block check past
the first nonzero digit missed eight-digit tokens. Forcing both
instantiations out of line reduced code growth but made short
fraction access 14.2% slower. Keep ordinary inlining.

The Apple Silicon release probe checked both archives against
independently rounded destination-width values, including 3,440
generated decimals, exponent and point boundaries, ties, signed
zero, malformed tokens and four host rounding modes. After five
warmups, median paired thread CPU changes over 31 alternating pairs
were as follows. Negative means less time. The last column includes
parsing 512-number arrays and resetting the arena.

| Tokens | Decode f32 | Decode f64 | Access f64 | Parse and access f64 |
| --- | ---: | ---: | ---: | ---: |
| Small integers | −16.5% | −17.1% | −43.7% | −22.8% |
| Short fractions | +0.4% | −0.5% | −3.3% | −2.1% |
| Mixed | −6.4% | −6.8% | −14.8% | −8.7% |
| Synthetic scores | −23.6% | −23.4% | −34.4% | −22.4% |
| Eight digits | −28.4% | −39.5% | −67.6% | −42.5% |
| Twenty digits | −38.8% | −36.9% | −46.5% | −34.0% |

The small i64 controls moved by +0.1%. The linked probe library's
`__text` grew from 234,680 to 237,048 bytes. Actual executable size
depends on which runtime functions survive dead stripping.
