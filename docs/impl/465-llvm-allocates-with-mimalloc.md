# LLVM allocates with mimalloc

Candidate 11 of the [survey](456-survey-of-real-programs.md).

`alignc` takes mimalloc for Rust. LLVM is a shared library of C++ and took the allocator of the system. rustc
[replaces `malloc` itself](https://github.com/rust-lang/rust/blob/ded5c06cf21d2b93bffd5d884aa6e96934ee4234/compiler/rustc/src/main.rs#L6-L75)
for this. `operator new` is enough here, and a program may replace it by the rules of C++.

## Rule

The executable `alignc` defines `operator new(size_t)` and `operator delete(void*)` with `mi_new` and `mi_free`, and
offers both to the loader. The library `align_driver` does not, so its other users keep their allocator.

| Cell | Owner |
| --- | --- |
| Only one of the two is offered, so memory goes back to the wrong allocator | `the_executable_offers_both_operators_of_its_allocator` |
| The forms for arrays, with a size and with `nothrow` | The C++ library calls the two for them. Counted: of 29.3 million blocks which came back in a build of align-llm, none was foreign |
| The forms with an alignment | Not replaced, neither `new` nor `delete` |
| `malloc` and `free` of LLVM and of C | Not replaced |
| A second mimalloc in the process | Not supported, see below |
| Windows, and 32 bits, where the names differ | Compiled out |

## A second mimalloc

mimalloc 3 keeps the state of a thread on macOS in two fixed slots,
[108 and 109](https://github.com/microsoft/mimalloc/blob/v3.3.2/include/mimalloc/prim.h#L373-L378). Two copies in one process use
the same ones. A trial which inserted a library with its own copy into `alignc` broke memory: once a crash in the code
generator, once a file name with a zero byte. So the operators must call the copy which Rust already has.

## Measurements

A build of align-llm from nothing without the cache, before and after:

| | Before | After |
| --- | ---: | ---: |
| M1, instructions, median of 3 | 329.8 G | 322.1 G (-2.3 %) |
| M1, cycles, median of 3 | 127.1 G | 125.5 G (-1.3 %) |
| M1, wall time, median of 3 | 7.85 s | 7.78 s, within the spread |
| Linux on ARM64 in a container, time of all cores, median of 3, without the link | 57.6 s | 56.1 s (-2.6 %), spread 4 to 8 % |

The memory stays the same. Code and data of the program are the same bytes. x86-64 was not measured.
