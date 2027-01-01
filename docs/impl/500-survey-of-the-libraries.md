# Survey of the libraries

Step 4 of the [order of work](optimization-loop-handoff.md): what real programs spend in `core` and `std`, and the candidates in order of that.

## Where the time goes

2027-01-01, Apple M1, the compiler after plan 499. The programs are built with `--no-rt-lto`, so that functions of the runtime keep their names, and
`sample` looks at them every millisecond. Cycles are those of the normal build, from `count.py`. A share times these cycles is an estimate, since the
normal build puts some functions into their callers.

| Workload | Cycles, millions | In `core` and `std` | In the program itself | In the system |
| --- | ---: | --- | --- | --- |
| Indexing a repository | 9,029 | `find` 26 %, trims 23 %, `==` 6 %, `starts_with` 1 %, UTF-8 1 % | 25 % | `open` 13 %, `read` 3 % |
| Finishing of a picture, 20 | 1,291 | `pow` of the C library 25 % | 71 % | |
| PNG, 100 | 1,324 | copies 1 % | its own CRC by nibbles and the rest of `chunk` 91 % | |
| Tokenizing, code and Japanese | 707, 799 | `malloc` and `free` about 11 %, comparing 3 % | 80 % | |
| Tokens to text | 319 | `==` with `memcmp` 15 %, UTF-8 3 % | 47 % | start 30 % |
| Noise, 100 | 383 | `log` of the C library 34 %, random numbers 8 % | 57 % | |
| WAV, 100 | 287 | | 20 % | `fcntl`, that is `sync`, 69 % |
| Guides, normalizing, bytes, blending, sampling | 181 to 333 | under 2 % | 97 to 99 % | |
| Server of align-pipeline | | UTF-8 5 %, JSON 2 %, copies 8 % of its settings | | files, sockets and SQLite |

`--version`, reading a model, the sampler and the selection of tests end before a sample is taken. `put_*`, half of the pictures in the
[last survey](468-survey-of-generated-code.md#real-programs), is now inside the loops and no function of its own.

### More programs

The list above has no request of an API, no grammar and no JSON, although `json` is the library with the most uses in the consumers: 407 `encode`, 269
`decode`, 225 `encode_bounded` and 187 `doc`. So the checks of align-llm which need no GPU were looked at too, after plan 502. Short ones ran 60 or
3,000 times in one process.

| Program of align-llm | Where the time goes |
| --- | --- |
| `strict_tools_tokens_smoke`, which tokens a grammar allows | All in the program: `restore` 37 %, `trial` 21 %, `step` 20 %. Its copies are vectors and its checks are in front of the loops |
| `responses_strict_tools_smoke`, making a grammar | All in the program: a comparison byte by byte of each pattern 59 %, a search for a class 25 % |
| `responses_protocol_smoke`, reading requests | `strict_lexical` of the program 71 %, test code 14 %, moves 4 %, clean runs of JSON strings 3 %, UTF-8 1 % |
| `prompt_product_wire_smoke`, documents | `json.doc` 26 %, `get` 9 %, end of the arena 8 %, `==` and `memcmp` 6 %, the program about 12 % |
| `prompt_model_smoke` | The test writes a million times one byte |

None of these has a new candidate. `json.doc` had its plans, the last ones [433](433-small-json-documents.md) and
[441](441-json-text-in-one-pass.md).

## Candidates in order

| | Candidate | Estimated, millions of cycles | What is known |
| ---: | --- | ---: | --- |
| 1 | Trims of a line | 2,050 | [Done](501-a-text-and-its-own-trim.md): `--index` takes 9 % fewer cycles |
| 2 | `find` of one byte | 2,370 | [Done](502-searches-ahead-of-a-loop.md) for loops over lines: `--index` takes 27 % fewer cycles. What is inside of a single search [had no effect](501-a-text-and-its-own-trim.md#rejected) |
| 3 | `==` of texts of unknown length | 550 | Rejected. With two loads from each end in place of `memcmp` for up to 32 bytes, in `==`, `starts_with` and `ends_with`, tokens to text took 1.3 % fewer instructions and 1.6 % fewer cycles, and the index 0.9 % more instructions and as many cycles. The texts are entries of a large table in no order, so this time is likely the wait for memory. [Plan 499](499-parts-of-texts-compared-in-place.md) did literals |
| 4 | `pow` with a constant exponent | 320 | Left. Each way around the C library gives other last bits, and the consumer compares its pictures with a reference |
| 5 | Small allocations of the tokenizer | 170 | Nine arrays for each word, as long as the word or three times that, which a helper makes and returns. They end with the function, so the frame could have them, but the helper would have to take the storage from its caller. A large change, for at most 11 % of this one workload. The language has a word for storage of this kind, `arena`, which the program could use where it makes them |
| 6 | `log` | 130 | Left, as `pow` |
| 7 | Random numbers | 30 | [Done](505-random-numbers-in-the-program.md): noise takes 18 % fewer cycles |
| 8 | `put_*` and `append` of short buffers | | [Done](503-buffer-headers-in-the-frame.md): 1.1 to 1.6 times C and Rust with 16 elements are now 1.03 to 1.1. No profile had them |
| 9 | Sorts of records by fields, 16 to 1,000 | | Left. 1.1 to 1.55 times with a comparison function. The consumers sort with `sort` and `sort_by_key`, which are faster than Rust since [plan 478](478-elements-sorted-by-keys.md), and no profile shows a sort. `sort_by_key` of 16 whole numbers takes 1.6 times as long as in Rust, seven cycles for each, but their keys are texts |
| 10 | `builder_slices`, words of a text by a call, `push` of wide records | | The first is [done](504-parts-of-a-known-length.md): 1.5 times Rust is now 0.65. The others, 1.2 to 1.3 times, are left: none seen in a profile |
| 11 | `time.instant`, short digests | | [Done](506-the-clock-and-short-digests.md): 25 to 11 ns and 140 to 79 ns. No profile had them |

Candidates 8 to 10 came from the [pass over the small measurements](468-survey-of-generated-code.md#one-pass-through-what-is-over-10--behind).

### Calls which are left

A share of samples says too little of a short function: the call also keeps its caller from holding values in registers, as [plan 505](505-random-numbers-in-the-program.md)
showed. So after that plan each function of the runtime was counted, in normal builds, by a stub in front of it. The most frequent, in thousands:

| Workload | Calls |
| --- | --- |
| Indexing, 5,700 million cycles | `find` 10,300, `trim` 9,100, blocks of `find` 8,900, `trim_end` 8,100, `free` 550 |
| Tokenizing, 700 million | `is_match` of a class of characters 1,830, `free` and `alloc` 850, `clone` 720, `as_str` 500, `append` 500, whole numbers as text 290 |
| Tokens to text, 300 million | `clone`, `as_str` and `append` 500 each |
| Pictures, guides, noise, WAV | Under 60 |

None is a new candidate. `is_match` answers from a table. What is short and frequent is in the program.

## Not for the compiler

| What | Why |
| --- | --- |
| CRC of align-media | The program computes it itself, four bits at a time. The owner decided for a function: with [`compress.crc32`](507-crc32.md) 100 PNG take 136 million cycles and not 1,325, once the program calls it |
| `strict_lexical` of align-llm | It reads each document byte by byte before `json.doc`, because the parser once took raw control bytes in strings and numbers such as `01`. [The specification](../../draft.md) refuses both, and so does the compiler: tried in values, keys, arrays and records, by `json.doc` and by `json.decode`. Without this function the reading of a request would take about 70 % less. `apps/auth` has dropped the same check in bb6946de |
| `pair_hash` of align-llm | Half of tokenizing is the search for a pair of tokens. Its machine code is as it should be, but the hash is FNV by bytes: 17 multiplications, each waiting for the one before. With two multiplications of whole numbers in a copy, tokenizing took 15 to 16 % fewer cycles, with the same tokens |
| `sync` of WAV files | The program asks for it |
| `open` and `read` of the indexer | It reads its sources again for each pass |
