# Short substring searches on source lines

Extend [Plan 334](334-two-byte-search.md) for one-shot `find` and
`contains`. The patch evaluator in align-llm checks lines for ` if `,
` match ` and ` loop`. The source classifier checks paths for `/tests/`
and `/test/`. These often fall below
[memchr's rolling hash cutoff](https://github.com/BurntSushi/memchr/blob/a61ac1a3638e8b6bdc42226ad38431e626a02c72/src/memmem/mod.rs#L185-L191).

## Search and controls

On AArch64 and x86-64, check the start first for 3–8 byte needles in
17–63 bytes. For distinct first bytes use the same adjacent SIMD pair
as Plan 334. Respect the finder's minimum input length and use its
[full candidate check](https://github.com/BurntSushi/memchr/blob/a61ac1a3638e8b6bdc42226ad38431e626a02c72/src/arch/generic/packedpair.rs#L228-L256).
Keep the general search for repeated prefixes after a miss at zero.
For inputs of 64 bytes or more, call the NEON finder directly on
AArch64 for 3–32 byte needles. This preserves
[memchr's ranked selection](https://github.com/BurntSushi/memchr/blob/a61ac1a3638e8b6bdc42226ad38431e626a02c72/src/memmem/searcher.rs#L132-L147)
and [width limit](https://github.com/BurntSushi/memchr/blob/a61ac1a3638e8b6bdc42226ad38431e626a02c72/src/memmem/searcher.rs#L998-L1028).
Fall back to memmem if either finder cannot run. Keep x86-64 long
search dispatch, reverse search, prepared finders, allocation and ABI
unchanged.
`str_search_simd_matches_scalar_oracle` covers false candidates,
embedded zeros and every possible start at the size boundaries.

## Local comparison

Apple Silicon release archives agreed with a scalar oracle for both
calls on 2,931,853 views. Replay the line checks on 99,501 LF records
trimmed of ASCII whitespace and the path checks on all 428 Align files
under align-llm/src at `525be941`. Measure only search, excluding I/O
and parsing. Median paired thread CPU changes over 20 alternating pairs
after two warmups were as follows.

| Inputs | Calls per sweep | find | contains |
| --- | ---: | ---: | ---: |
| Line conditions | 285,650 | −41.5% | −41.7% |
| Paths, all misses | 856 | −60.8% | −61.6% |
| Two-byte operators | 199,002 | −12.3% | −12.1% |

The linked probe gained 3,076 bytes of text. Reject a shared outlined
fallback for longer needles. With the revised dispatch, four-byte
matches at offset one were 27% faster than baseline on 64 bytes and
23% faster on 8 KiB. For 3–8 byte needles on at least 64 bytes the
median across 342 synthetic find cases fell 18%. Of these, 24 still
slowed by both 5% and 0.5 ns, including a common-prefix miss in 8 KiB
that rose from 268 to 288 ns. On 18 bytes a three-byte miss with a
matching pair every other byte rose from 12.2 to 16.7 ns. Reject using
the fixed prefix on long inputs. With a common initial pair and a rare
final byte, an 8 KiB miss took over eleven times as long.
