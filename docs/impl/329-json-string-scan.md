# Scan escaped JSON strings once

**Current reader:** [Plan 432](432-json-short-strings.md) has another first look at a string.
[Plan 431](431-json-string-unescape.md) looks at a block once for all the
escapes in it and reads the four digits of `\u` as one word, which replaces the scalar
conversion kept below. The rules of the raw span, the length and the consumers stand.

The [yyjson reader](https://github.com/ibireme/yyjson/blob/0.12.0/src/yyjson.c#L4434-L4652)
switches between ordinary runs and escape decoding. Align also needs
the original spelling. Keep the existing borrowed token and count
bytes saved during validation, without copying a decoded string.
This path serves `json.doc` in the LLM protocol and both vocabulary
readers, as well as typed JSON parsing.

## Implementation closure

| Path | Invariant and owner |
| --- | --- |
| Raw span | Preserve the opening quote check and the escape-free fast path. After each escape scan for a quote, backslash or C0. Only an unescaped quote closes the token. End-of-input, raw controls, incomplete escapes, invalid hex and unpaired surrogates all fail before publication. Check `json_string::tests`, `json_escape_string_grammar_matrix`, `json_doc_malformed_is_err`. |
| Length | Use the same `json_escape_scalar` as materialization. A successful escape consumes 2, 6 or 12 available bytes and emits at most 4 UTF-8 bytes, strictly fewer than it consumes. Accumulated savings cannot exceed the scanned prefix. Preserve exact raw boundaries and the [Plan 306](306-json-access.md) checked length, tag and destination verification. Compare clean and escaped spans, escaped quotes, multi-byte text, controls, long runs and tails against decoded bytes. |
| Hex trial | Compare the existing byte table against scalar digit conversion at all four positions. Every table entry is a nibble or 0xff. Reject any invalid byte before combining the nibbles. Preserve both halves of surrogate checks, existing UTF-8 validation and error reporting. |
| Consumers | Keep borrowed input, arena and Copy handle lifetimes, allocation classes, ownership, moves, replacement, drop and all branch, loop, return and error paths. No changes to ABI, interfaces, generic lowering or compilation modes. Run `json_escape_nonmaterializing_paths`, document owners and driver `json_string_array_root`, `json_doc_keys`, `json_doc_encode` and `json_doc_error`. |
| Cost | Compare paired release archives for parse and parse plus access. Separate short and long, clean, early/late, sparse, dense short, BMP, pairs and malformed inputs. |

## Local comparison

On Apple Silicon, the same C caller verified both release archives
on 17 fixtures and a grammar matrix. After five warmups, 31 alternating
pairs measured median paired change in thread CPU time. Negative means
less time. Access includes parsing.

| String | Parse | Parse and read |
| --- | ---: | ---: |
| Clean, 256 KiB | +0.03% | +0.02% |
| 32-byte escaped body | −30.8% | −29.9% |
| Early escape | −24.9% | −15.3% |
| Late escape | −0.1% | +0.1% |
| Sparse escapes | −28.9% | −19.0% |
| Repeated BMP escapes | −28.8% | −16.9% |
| Repeated surrogate pairs | −37.3% | −22.6% |
| Mixed UTF-8 | −25.5% | −16.3% |

Clean and escaped key objects moved +0.1% and +1.1%. Late controls,
bad hex and invalid pairs failed about 25% sooner. An unterminated
256 KiB token after an escape cost 22.6% more. The old delimiter search
could stop at EOF without validating the intervening bytes. Retain the
single validation pass for complete input.

Two hex table variants lost 5–6% on escaped keys, despite a small
surrogate gain in one. Retain scalar conversion. A direct NEON control
comparison was neutral. Combining four masks failed to improve long
runs and hurt the short escape by 13%. Sharing a single loop entry
also cost 8% on short keys. Keep the existing first scan and its
clean return. The changed scan requires no additional CPU features.
