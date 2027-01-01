# Checks around a JWT

`pkg.auth` checked every token byte in Align before and after the MAC.

- `strict_json_lexical` walked the header and the claims to reject unescaped
  control bytes and leading zeros, because `json.doc` once accepted both. It
  rejects them now, with the same `Error.Invalid`. Remove the walk and make the
  parser test own the two cases.
- `canonical_base64url` computed the value of every digit but used only the last.
  Test the alphabet with `any` over the bytes. The last digit of a segment with
  one or two unused digits must have zero low bits, which leaves 4 or 16 letters.
- `unique_json_names` asked the document for each pair of names. Each `key(i)`
  walks to member `i` when the values differ in size. Take `keys()` once, sort the
  views and compare neighbours. The memory belongs to an arena of the function.

The order of the checks, both error classes and the comparison in constant time
are unchanged. The checks of this plan see the token text, the authenticated
header and the claims, never the key.

| Boundary | Owner |
| --- | --- |
| Control bytes and leading zeros in every position | `json_doc_malformed_is_err`, `apps_auth::jwt_validation_order_and_error_classes_cover_strict_authenticated_products` |
| Every last digit for each segment length, other bytes | The same `apps_auth` test: 4, 16 and 64 spellings reach the MAC |
| Repeated names, also escaped | The same `apps_auth` test |

## Decision

Keep. Apple M1, release build, claims of 151 bytes with seven members, ns per
call, smallest of five runs.

| Call | Before | After |
| --- | ---: | ---: |
| `verify_hs256` | 2085 | 1680 |
| `encode_hs256` | 1550 | 1457 |

HMAC-SHA-256 in OpenSSL takes about 700 ns of each.
