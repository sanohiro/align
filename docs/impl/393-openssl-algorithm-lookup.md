# One lookup per OpenSSL algorithm

OpenSSL 3 finds an algorithm by its name in the providers. The one-shot
functions which the runtime used, `EVP_Q_digest` and `EVP_Q_mac`, do this on
every call, as did the explicit fetches for HKDF, Argon2id and the two AEAD
ciphers. A lookup takes about 115 ns, hashing 40 bytes with the found SHA-256
about 50 ns. AWS request signing makes five HMACs and two digests.

`Engine` keeps the found object until the process ends. The first use makes it
without a lock; when threads race, the first published object is kept and the
others are freed. A failure is not kept, so it is reported as before and the
next call tries again. The digest, cipher and KDF objects are constant and may
be shared.

HMAC keeps a context instead, because naming the inner digest also costs a
lookup. It holds 32 zero bytes as its key and is only copied. Each copy gets its
own key, and OpenSSL wipes that copy when it is freed. It has a key so that only
an initialized context is copied, and one of this length because a strict FIPS
provider rejects short keys. Copies were also compared on OpenSSL 3.0.22.

Private and public keys use isolated providers by contract and are unchanged.

| Boundary | Owner |
| --- | --- |
| One object for racing threads, the others freed, a failure not kept | `an_engine_is_made_once_and_a_failure_is_not_kept` |
| Keys around the block size, on several threads, against RFC 2104 | `hmac_sha256_threads_share_no_key` |
| Published vectors, invalid inputs and authentication failures | existing digest, HMAC, HKDF, AEAD and Argon2 owners |

## Decision

Keep. Apple M1, release build, OpenSSL 3.5, short inputs, ns per call, smallest
of three runs.

| Operation | Before | After |
| --- | ---: | ---: |
| `crypto.sha256` | 252 | 135 |
| `crypto.sha256_stream`, one update, `finish` | 269 | 143 |
| `crypto.hmac_sha256` | 872 | 577 |
| `crypto.aes_gcm_seal` | 479 | 351 |
| `crypto.chacha20_poly1305_seal` | 676 | 554 |
| `crypto.hkdf_sha256` | 1918 | 1798 |
| `pkg.s3.presign` | 8080 | 6423 |
| `pkg.s3.request` | 8543 | 6805 |

HMAC built from two digests in the runtime would take about 200 ns. It is not
used: OpenSSL then no longer owns the MAC and the wiping of its key.
