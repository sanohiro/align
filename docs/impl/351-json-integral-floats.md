# Integer-valued JSON floats

**Current writer:** [Plan 411](411-shortest-float-digits.md) finds the digits without
Display for every value. The integer test below remains its first step. A bounded
builder now receives a complete number or nothing of it.

Use [Ryū's small-integer test](https://github.com/ulfjack/ryu/blob/v2.0/ryu/d2s.c#L544-L574)
at each original IEEE width. Keep [Plan 47](47-json-numeric-contract.md)
spelling and [Plan 217](217-builder-decimal-pairs.md) digit generation.

- Reject nonfinite values before formatting. Preserve both signs of zero.
- Below magnitude one only zero is integral. In the interval from one
  up to but excluding 2²⁴ for binary32 or 2⁵³ for binary64, test the
  fraction bits below the units place. Every integer here is exactly
  representable and no other integer rounds to it. Write that integer
  followed by `.0`.
- Above this interval every finite value is integral, but the shortest
  spelling can have different low digits. Use the original fixed-point
  Display at source width. Nonintegral values also use Display. They
  already contain a point, so neither case needs an output scan.
- Keep Display's sequence of writes if the remaining limit cannot
  accommodate the fast path's maximum (four bytes for zero, otherwise
  19 including sign, 16 digits and suffix). A failed builder stays failed.
  `r63_numeric_whole_spelling_and_bounded_prefix` compares byte prefixes
  and failure at every short limit. The fixed vectors include the last
  negative magnitude below each cutoff under all tested rounding modes.

## Local measurement

Compare separate arm64 macOS release runtimes against a source-width
Display oracle including signs, powers and neighbors, 32,768 seeded
finite bit patterns per width, exact and short caps. The oracle checks
compatibility. Plan 47's independent golden vectors still own the
spelling contract.

Median thread CPU across twelve alternating pairs includes encoding
and release. For 1,024 unbounded f32 values, integers took 44.3 → 15.7 µs
and a mix of integers, zeros and fractions took 47.9 → 32.9 µs. Mixed
f64 took 50.6 → 34.9 µs. The five-field numeric record took 523 → 462 ns.
A 15,360-element f32 weight array took 825 → 836 µs and the f32
decimal batch took 60.5 → 61.3 µs. These are synthetic cases.
Sharing the existing integer appender limited the linked probe's text
increase to 456 bytes. A combined digits-and-suffix variant added
1,436 bytes for similar mixed times.
