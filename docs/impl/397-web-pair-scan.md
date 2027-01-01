# Values in cookies and query strings

`pkg.web.cookie.get` and `pkg.web.internal.query` read a header one byte at a time,
twice for each pair: once for the end of the pair and once for its first `=`. The
values which are skipped are often whole tokens.

Read the name up to the first `=` or separator in one loop, then find the
separator behind the value with `str.find`. Names are short, so a call for them
costs more than the loop: with `find` for both, a query of 27 bytes took 48 ns
instead of 38. The `?` of a request target is found the same way.

Results, views, whitespace rules and percent decoding are unchanged. A pair
without `=`, an empty name, an empty value and a trailing separator take the same
paths as before. Owners: `apps_web_cookie`, `apps_web_query` and
`apps_web_router`.

## Decision

Keep. Apple M1, release build, ns per call, smallest of seven runs.

| Call | Before | After |
| --- | ---: | ---: |
| Cookie, 42 bytes, second of three | 29 | 28 |
| Cookie, 334 bytes with a token, last of five | 230 | 77 |
| Query, 27 bytes, last of three | 38 | 39 |
| Query, 164 bytes, last of five | 125 | 72 |
| Split and route `/v1/models` | 36 | 39 |
| Split and route `/static/css/site/main.css` | 43 | 32 |
| Split and route 53 bytes with a query | 85 | 72 |
