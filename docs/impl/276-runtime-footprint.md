# 276 — Remove unused compression dependencies from SHA and TLS binaries

Plan 31 S3, selected under plan 32 §12. The M13 GNU ld observation described
the image **when both compression libraries were passed**. The converse needs
a separate experiment. At v0.14.0 the SHA and HTTPS probes both link without
either flag against the unchanged runtime on Apple ld and GNU ld 2.40. Neither
has an imported compression symbol. Test the smallest change, the MIR
capability mapping alone.

## Closure and owners

| Boundary | Proof and owner |
|---|---|
| Reachability and runtime | `RuntimeKey::CryptoSha256` calls the EVP provider and allocates the returned bytes. `HttpClientGet` reaches HTTP, sockets, TLS and the OpenSSL helpers. Client/stream and key/digest destructors keep their current requirements. No path calls the compression codecs. Shared support, including every `UnkeyedRuntimeKey`, stays with its existing registry owner. `capability_linking` exercises direct, asymmetric-key and client Drop paths. |
| Archive and native closure | Object co-location can leave undefined compression references in an extracted member. The dead sections containing them have no live edge from these roots. Keep the existing archive, all mutually dependent members, allocator, ABI and process state together. `Crypto` requests crypto, `Tls` requests ssl followed by crypto. The independent zstd and zlib capabilities, BLAKE3 origin, explicit system libraries and libpq closure keep their order. `capability_linking` pins actual driver argv on both object formats, mixed positive controls and final image dependencies. |
| Whole, unit, generic and cached | The same lowered function and slot union feeds all builds. Unit manifests retain the exact requested libraries under the compiler fingerprint. No wire or key format change. `openssl_link_closure_survives_cache_reuse_and_native_link` checks cold and warm replay. `http_client_drop_capability_matrix` covers imports and generic pass-through. Compare ordinary, per-unit and ThinLTO links on the named probes. |
| Control and safety | No type formation, allocation, move, nulling, replacement, return or Drop change. Branch, match, else, propagation, map_err, loop, early exit and malformed-input behavior are upstream of this mapping. No new FFI, profile or linker flags. Existing `m11_crypto`, `m11_http` and `m11_compress` owners exercise the engines. |
| Distribution | Keep all build and packaging dependencies. The compiler must still build programs using compression, including the explicit libpq closure. Check the same native inputs against the published v0.14.0 archives. |

## Measurement protocol

Control 6df0d33b, candidate the two capability changes above. Use the same
v0.14.0 runtime in both arms. Measure `bench/binary_size/progs/{crypto,https}`
with release codegen on macOS 27.2.1 arm64, LLVM 22, Apple clang 21, ld 27200.
SHA covers the standalone digest calls in align-media's vace_inputs and
align-voice's speech_stream. align-llm's prompt_declared_source uses the
incremental form. HTTPS is a link-only workload. No network is needed.

Require two fewer requested libraries and two fewer direct load commands per
probe, no new unresolved references, no larger executable and no loss of
explicit or mixed requests. Inspect section sizes and imported symbols. Check
ELF separately using GNU ld with the shipped Linux arm64 runtime. Time the SHA
probe with stdout discarded, monotonic clock around spawn through exit, 20
warmup and 300 measured pairs in alternating AB/BA order. Compare medians
without trimming and reject a regression above 5%. Timing is local evidence,
never a CI gate. Keep the old closure if any guard fails.

## Result

Local release compiler SHA-256 prefixes were `f974665bd2b9e1bb` and
`0aa8a6da86c4e8a0`, both with runtime `de45bef11b806f00`. A forwarding
`--cc` wrapper captured the following tails after `-Wl,-dead_strip
-Wl,-dead_strip_dylibs` on cold, warm, `--thin-lto` and `--no-rt-lto`
builds. Both warm builds reported one frontend and one object cache hit.

| Probe | Old flags | New flags | Direct load commands | File / text bytes, both arms |
|---|---|---|---:|---:|
| crypto | `-lcrypto -lzstd -lz` | `-lcrypto` | 4 → 2 | 446,360 / 205,812 |
| https | `-lssl -lcrypto -lzstd -lz` | `-lssl -lcrypto` | 5 → 3 | 554,216 / 270,948 |

`otool -L` lost only libzstd and libz. `nm -u` retained EVP_Q_digest or
SSL_connect and no codec import. SHA printed 32. Its median launch through
exit fell from 11.957 ms to 10.918 ms (−8.7%) with concurrent compiler work.
Use the dependency reduction as the portable result. The launch measurement
includes the digest, print and scheduling noise. Executable size did not
change.

Relinking the same probes against the published macOS archive
`6ee3af67b726bd2c` without those flags removed the same two libraries at
445,272 and 553,208 bytes respectively. For ELF, C link probes retained a
function address of `align_rt_crypto_sha256` or `align_rt_http_client_get`
from the published Linux arm64 archive `418325b936277867`. Debian bookworm
GNU ld 2.40 with `--gc-sections --as-needed` dropped the same two
`DT_NEEDED` entries. The EVP_Q_digest and SSL_connect jump slots survived
in their respective images without a compression relocation. Text sizes
remained 210,900 and 275,748 bytes. A linker that already prunes unused
libraries may show only a shorter request. A provider's own dependencies
are independent of the driver's direct requests.
