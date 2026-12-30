# Validate unchanged MIR once before lowering

`build_module` validates a program, lets `byte_prepare` expose small byte readers,
and lowers the result, which was validated again at the start of lowering. Most units
have nothing to expose. `prepare` then returns the program it was given, and the second
run could only repeat the first: 2 % of the align-llm compile profile.

## Rule

| Boundary | Rule |
| --- | --- |
| Unchanged program | `prepare` returns `Cow::Borrowed`. The validation in `build_module` covers it. |
| Rewritten program | `Cow::Owned` is generated MIR and is validated in full before lowering, as plan 64 requires. |
| Order | The runtime registry is checked first, then the program; nothing of LLVM is touched before either. |
| Callers | `lower_prepared_module` has one caller, `build_module`. |
| Components | Validation of calls keeps one set of certified functions and adds each component to it before checking it. It cloned the set for every component. A failing component ends validation, so its names are never relied on. |

The validation at the end of MIR lowering in the driver is a separate boundary, which
also covers cached MIR, and stays.

Owners are the malformed-program tests of `align_codegen_llvm`, which enter through
`build_module`, and the component tests of `producer.rs`.

## Decision

Keep. Apple M1, `emit-obj` with the release profile, user seconds, alternating runs.
Objects and diagnostics are identical.

| Program | Before | After |
| --- | ---: | ---: |
| align-llm main program, all units | 41.3 | 40.5 |
| align-pipeline main program | 16.82 | 16.01 |
| align-media `gpu-owner` | 3.41 | 3.39 |
