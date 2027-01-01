# The clock and short digests

Two small functions of the libraries which the consumers call in many places: `time.instant`, 295 times, 42 of them in loops which watch a deadline, and
`crypto.sha256`, 73 times, mostly for one small text. `sha256` of 32 bytes took 140 ns, of which the block itself is about 30.

## Rules

| Rule | Why |
| --- | --- |
| A thread keeps one OpenSSL context for `sha1` and `sha256`, and frees it when it ends | `EVP_Digest` makes a context and frees it in each call. [Plan 393](393-openssl-algorithm-lookup.md) keeps the algorithm already |
| A digest while the thread ends has a context of its own | The kept one may be gone |
| After a digest the context holds no input | OpenSSL clears the block of these two at the end of a digest. The digest itself stays in it until the next one, as its bytes do in the memory which the program frees |
| `sha512` has a context for each call | OpenSSL [does not clear](https://github.com/openssl/openssl/blob/openssl-3.5.0/crypto/sha/sha512.c) its block, so up to 111 bytes of the input would stay. To free the context clears it |
| `time.instant` on Darwin calls `clock_gettime_nsec_np` | It is the same clock as that of `Instant`, as one number. `Instant` divides it into seconds and nanoseconds, and the difference has to be put together again |

Other systems read `CLOCK_MONOTONIC` as before.

## Measurements

Apple M1, nanoseconds for each call:

| | Before | After |
| --- | ---: | ---: |
| `sha256` of 32 bytes | 137 to 152 | 79 |
| `sha256` of 1,024 bytes | 543 | 480 |
| `time.instant` | 25 | 11 |

Nothing of it can be seen in the real programs which are measured: they hash each file once.

With OpenSSL alone, 32 bytes take 113 ns by `EVP_Digest`, 53 with a kept context and 38 with `SHA256_Init` and the two functions behind it, which OpenSSL
3.0 has deprecated.

## What others do

OpenSSL [advises](https://docs.openssl.org/3.5/man7/ossl-guide-libcrypto-introduction/#performance) to fetch an algorithm once, which plan 393 does. That a
context can be used again is the contract of `EVP_DigestInit_ex`; what it saves is measured above. `Instant` of Rust reads
[`CLOCK_UPTIME_RAW` on Darwin](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/std/src/sys/time/unix.rs#L55-L65) too.

## Owners

| Rule | Owner |
| --- | --- |
| The three digests take turns in one thread, for lengths around the blocks, beside a thread for each | `digests_share_the_context_of_a_thread` in the runtime |
| Known digests | `sha256_known_vectors`, `sha1_known_and_padding_vectors` |
| The clock does not go back and counts a sleep of the thread | `time_now_positive_and_instant_monotonic` |

Nothing owns that the context of a thread is freed with it, and that a digest while the thread ends works.

## Review

One independent reading found that `sha512` also kept the context, and with it the end of its input. Nothing else of the code was wrong.
