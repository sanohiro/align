# `json.encode` reads the record in place

Candidate 13 of the [survey](468-survey-of-generated-code.md#13-jsonencode-reads-the-record-in-place).

`json.encode(r)` of a record which owns text loaded the whole record as one value and stored it into a slot for the
encoder. LLVM takes such a value apart into its fields: a record of 5,184 bytes became 650 loads and 650 stores, for each
encode in the program.

The survey wanted a block copy, as [rustc](https://github.com/rust-lang/rust/blob/16c1e12ad7d2c99998ff054021b22fd862b4ec96/compiler/rustc_codegen_ssa/src/traits/builder.rs#L517-L563)
does it. No copy is needed at all. The encoder borrows the record, as serde does with `&self`.

## Rule

`TemplatePiece::OwnedJsonRecords` holds a record as a place, never as a value: a local, a field of one, a borrowed
argument, or what a `match` has bound. The generator passes its address. The check of the MIR refuses a value there. An
array of records still passes its address and length.

`align_rt_json_encode_object` is declared to only read the record and the table of its fields, and to keep neither
address. So LLVM keeps what it knows about the record over the call.

The copy was made after the limit and the options had been evaluated, directly before the encoder ran. Nothing runs in
between, so the encoder sees the same bytes.

| Cell | Owner |
| --- | --- |
| Local, field, borrowed argument, binding of a `match`; a record which changes between two encodes | `owned_json_encoders_read_the_record_where_it_is` |
| No load of the record in the IR | the same |
| A record as a value, a wrong slot, type or path | the check of the MIR, `align_mir` producer tests |
| Moved and replaced records, limits, optional fields, nested arrays | `m5_owned_json`, `json_field_encode`, `m5_json_bounded` |
| Declaration | `runtime_abi_registry_matches_checked_in_declaration_golden` |

## Measurements

| align-llm | Before plan 469 | Before | Now |
| --- | ---: | ---: | ---: |
| Build from nothing, instructions | 312.8 G | 318.2 G | 274.3 G |
| Machine code | 2,891,188 | 2,918,752 | 2,843,692 |

align-pipeline has 0.04 % less machine code.

The time of an encode does not change: a record of 6, 240 or 540 fields takes 0.3 to 1.3 % fewer instructions, cycles are
within noise. The copy was cheap beside the text which is written. Real programs: `--index` of align-llm 1.0 % fewer
instructions, others the same. What they write is the same.

Not measured: x86-64 and Linux.

## Left

A union and an optional record of `json.encode` are still stored into a slot of their own. No real program has a large one.

## Review

An independent reader compared the output of about 220 programs, 202 of them generated, with the compiler before, 71 under
a checking `malloc`. None differed. One finding:

| Finding | Fix |
| --- | --- |
| No test owned the check which refuses the copy of a record in the MIR, and none looked at a record which is a parameter | `producer_json_borrowed_root_requires_initialized_exact_place` has both. It fails without the check |
