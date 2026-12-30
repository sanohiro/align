# Empty texts without a call

A field which has nothing yet is written `"".clone()`. Of the 1,961 clones in the main program of
align-llm 360 are of an empty literal. The runtime answers each with a null pointer and the length
zero, and later the pointer goes to `align_rt_free`, which does nothing with it.

## Rule

| Boundary | Rule |
| --- | --- |
| Clone | `Rvalue::StrClone` of an operand whose length is the constant zero is the constant `{null, 0}`, in every profile. All other clones call the runtime as before, also one whose length turns out to be zero later. |
| Free | The declaration of `align_rt_free` says `allockind("free")` and marks its pointer `allocptr`. |
| What LLVM concludes from that | The free of a constant null disappears, and so do writes to a buffer which only its free follows. The free of an undefined pointer is unreachable; such a call was wrong before. |
| Allocations | None is declared to LLVM, so none is removed or paired with its free, and counts of allocations stay. The string attribute `alloc-family` serves only that pairing and is left out. |
| Erasing secrets | The compiler makes no write which erases a buffer before its free. One in the source, `raw.store` before `raw.free` or a value written over the elements of an array, was kept by chance and now disappears. The language never promised it, as C does not. A `buffer` is freed by another function, for which nothing changes. See P6 of the [design of std.crypto](std-design/crypto.md). |
| Unchanged | MIR, ownership, the value of an empty text, the symbols and their signatures. |

## Owner

| Cell | Owner |
| --- | --- |
| Empty, other and unknown literals, a view, a text replaced on one path: calls as written and after the optimization | `empty_texts_need_no_call_and_nothing_is_freed_for_them` |
| A write which only the free follows disappears, one which a call may read stays | The same |
| The two attributes, and no other declaration with them | `rt_contract_attrs_pin_encoding_and_curation`, `runtime_abi_registry_matches_checked_in_declaration_golden` |
| Ownership of texts | The tests of the driver |

Four changes are found: no literal folded, every literal folded, no attribute, no `allocptr`. All 5,446
tests of `align_sema`, `align_mir`, `align_codegen_llvm` and the driver pass in 346 programs. Only macOS
on ARM64 was run. Neither rule depends on the target.

## Sources read

| Source | What it does | Align |
| --- | --- | --- |
| LLVM 22, [`visitFree`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.0/llvm/lib/Transforms/InstCombine/InstructionCombining.cpp#L4007-L4047) and [`getFreedOperand`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.0/llvm/lib/Analysis/MemoryBuiltins.cpp#L548-L562) | Removes the free of null for each function which is declared as a free | Its own name was unknown to LLVM, so 14,000 calls of align-llm had to stay |
| rustc 1.90, [`attributes.rs`](https://github.com/rust-lang/rust/blob/1.90.0/compiler/rustc_codegen_llvm/src/attributes.rs#L471-L478) | Declares `__rust_dealloc` with the same two attributes, and the allocator as well | Only the free. The allocator would let LLVM remove allocations, which is another plan |
| rustc 1.90, [`ChunkedBitSet`](https://github.com/rust-lang/rust/blob/1.90.0/compiler/rustc_index/src/bit_set.rs#L499-L527) | Shares its chunks until written, for most stay as they are | Read for the state of the move check, of which nearly every part is written at once. Not kept |
| yyjson 0.12.0, [`write_u32_len_1_to_8`](https://github.com/ibireme/yyjson/blob/0.12.0/src/yyjson.c#L7118-L7163) | A class for every two digits of an integer | Read for integers of mixed lengths. Align has fewer classes already |
| Swift 6.2, [`swift_cvw_destroyImpl`](https://github.com/swiftlang/swift/blob/swift-6.2-RELEASE/stdlib/public/runtime/BytecodeLayouts.cpp#L902-L917) | Destroys a value by a table of its fields instead of code for each | See "Not kept" |

## Decision

Keep. Apple M1, release profile, set `empty-texts`, ns for one record of an integer and six texts,
which is made and dropped.

| Case | Before | After | Change |
| --- | ---: | ---: | ---: |
| All texts empty | 17.5 | 0.0 | -100 % |
| One or two get a text | 41.0 | 21.3 | -48 % |
| The same, 1,000 of them kept in an array | 30.5 | 18.1 | -41 % |

Folding the clone alone gave 33.0 and 20.7 ns in the last two cases. In the first LLVM now removes the
record. Machine code: align-llm -0.4 %, align-edit -0.3 %, align-pipeline +48 bytes, gpu-owner the
same. The time of builds does not change.

## Not kept

| Trial | Result |
| --- | --- |
| Fields freed by one call with a table of their places, as Swift does | Estimated from the machine code: 1.4 % less in align-llm, nothing in the others. Not built |
| Texts which stay in their function kept in its frame | Counted only: 15 % of the clones of align-llm, 1 % of align-pipeline. Many of them were empty |
