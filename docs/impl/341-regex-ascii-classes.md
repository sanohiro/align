# Single-byte regular expression predicates

The Qwen tokenizer checks up to four Unicode properties per scalar.
The voice tokenizer tests a whole whitespace run. Borrow the idea of an
[ASCII membership bitmap](https://github.com/dotnet/runtime/blob/v10.0.0/src/libraries/System.Text.RegularExpressions/src/System/Text/RegularExpressions/RegexCharClass.cs#L1166-L1195)
and use [the engine's translated pattern](https://docs.rs/regex-automata/0.4.16/src/regex_automata/meta/regex.rs.html#3485-3529)
as the sole source of membership. Parse once with the same syntax config,
build from that HIR under the existing engine limits and record the first
128 bits of any eligible class in the opaque handle. The already locked
`regex-syntax` dependency supplies the HIR types.

## Eligibility and checks

- Accept a Unicode class, optionally repeated with minimum one, optionally
  enclosed in whole-input start and end assertions. In one valid byte the
  class consumes the entire input exactly once, regardless of greediness.
  These forms have no empty match. All other HIR shapes use the engine.
- Keep the pointer and length guards. Only a single ASCII byte is a valid
  one-byte UTF-8 string. Preserve full validation for every other length.
  Spans, captures, splitting, replacement, handles, destruction and
  [repeated search](301-loop-regex-validation.md) keep their contracts.
- `one_byte_classes_match_translated_unicode_sets` checks eligibility and
  every byte, Unicode, empty and multi-scalar views against the string API.
  `regex_tests` and `std_regex` cover invalid patterns, resource limits,
  cleanup and generated calls.

## Local results

Apple M1 release runtime against `c684a6ef`, 21 alternating pairs after
three warmups. The ABI probe agreed in 4,453,694 comparisons, including
all Unicode scalars for letter, mark, number and whitespace. It checked
35 accepted and five rejected patterns.

| Input | Unit | Before ns | After ns |
| --- | --- | ---: | ---: |
| ASCII source | scalar, up to four calls | 31.85 | 4.97 |
| Mixed text | scalar, up to four calls | 37.96 | 14.64 |
| Non-ASCII only | scalar, up to four calls | 33.04 | 34.25 |
| Voice-style whitespace candidates | call | 14.98 | 13.03 |

Scanning whole runs in the bitmap path slowed non-ASCII classification by
25% and multiline controls by 58%. Keep only the single-byte path. In the
selected version some fallbacks still cost up to 4% more. Creating and
freeing all four patterns takes about 310 µs either way. The timings above
reuse compiled patterns. Each handle grows from 16 to 40 bytes here, with
no separate table allocation. Dead-stripped Mach-O `__text` for compile,
match and free went from 832,808 to 832,688 bytes.
