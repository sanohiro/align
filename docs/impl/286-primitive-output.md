# Footprint of generated programs using print

A release/baseline program containing just `print(42)` pulled the Rust
stdout line writer, formatting, locks and their failure paths into a
443,896-byte Mach-O file. Empty main was 16,792 bytes. Keep all seven
existing exports and the language output contract. The change is private
to the static runtime. No compiler, runtime ABI, CLI or cache format change.

## Closure matrix

| Invariant | Implementation and owner |
| --- | --- |
| Inputs | Existing extensions to i64/u64/i32/u32 and float widths, exact UTF-8 string bytes, including NUL and internal LF. Use the existing checked slice conversion for zero/null. No payload pointer retained. Existing FFI input requirements stand. Driver `primitive_output` exercises generated code, `m5` owns float and template output. |
| Decimal | Render integer absolute magnitude backwards, handling signed minimum with unsigned_abs. At most 20 decimal digits plus room for a sign. No locale, heap buffer, format machinery or panic path. Runtime `print_line_tests` compares edge cases, powers of ten and deterministic random values to Display. Keep bool literals, scalar replacement and Plan109's fixed float scratch. |
| Output | One private process-lifetime libc pthread mutex initialized statically serializes all seven print variants. No hidden thread, signal disposition change, stdio buffer or direct interaction with unrelated fd writers. Acquire once per complete record after rendering and before fd 1. Write payload and LF together via writev, or one write for already complete lines. No copying long strings. Never include a null slice. Cap individual syscall bytes within the signed transfer limit, bound iovec count, retry EINTR and consume positive short writes, including at the LF boundary. Stop on zero progress, impossible counts or other errors. Always release after successful acquisition, including failures. Ignore output errors as before, no atexit dependency. No borrow of mutex storage, Rust unwinding, user callbacks or allocation while locked. No new permission for async-signal use. Runtime `print_line_tests` injects short writes and errors and exercises concurrent complete records. |
| Control and resource boundary | No new syntax, HIR, MIR, evaluation, generic, propagation, ownership, return, branch/loop or Drop logic. Calls borrow only for their synchronous duration in whole and per-unit builds. Existing print effect rows and allocation probes remain applicable. No allocation for decimal rendering or line assembly. Measure final executable text and file sizes and compare exact output and launch costs locally, including redirected pipes and files. No absolute size or speed threshold in CI. |

Plan109's original Rust stdout sink is superseded here, with the float
representation unchanged. The signal policy is inherited, so a default
SIGPIPE may terminate the process and a returned EPIPE ends this record.
Lock acquisition failure returns without writing. Use at most i32::MAX
bytes per writev, including LF, on both platforms. Exercise an injected
small cap immediately before LF, exactly at LF and beyond it.

## Local measurements

On Apple M1 (LLVM 22, macOS, release/baseline), link identical sources
using the same alignc with the two optimized runtime archives. For each
probe compare redirected output byte for byte. File and section sizes
below are in bytes. The mixed case includes float formatting.

| Program | Original file | New file | Original __text | New __text |
| --- | ---: | ---: | ---: | ---: |
| One integer | 443896 | 50296 | 203716 | 316 |
| One boolean | 442168 | 50296 | 202736 | 212 |
| One string | 442168 | 50472 | 202768 | 372 |
| One Unicode scalar | 442168 | 50472 | 202916 | 544 |
| Mixed primitives | 483096 | 460696 | 220108 | 215936 |

Fifty alternating pairs after warmup, redirected to /dev/null, took
10.98 and 10.61 ms median through exit for one integer, 37.31 and
34.24 ms for a 10,000-integer loop. Other compiler jobs ran concurrently.
Use code size as the primary evidence. Programs that already use the
Rust standard library through other exports can retain most of that code.
