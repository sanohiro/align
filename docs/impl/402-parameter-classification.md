# Classification of parameters for aggregate transport

**Current rewrite:** [plan 451](451-one-module-for-returns.md) removed the clone.

Before LLVM runs, `cpp/return_transport.cpp` asks the target which results and
parameters it would pass through memory. For parameters it lowered a call with
the first parameter, then with the first two, and so on, and compared the sizes
of the call frames. It did this for every different set of call attributes, and
again for the rewrite of the original after the rewrite of the clone.

- The clone and the original share one classifier. Function types and attributes
  belong to the LLVM context, not to the module.
- A signature without aggregates needs no question, and neither does one whose
  complete call has an empty frame: parameters never shrink the frame. Otherwise
  only the frames on both sides of an aggregate are needed.
- The key keeps the function attributes and those parameter attributes which the
  lowering reads. Facts such as `nonnull` made a new key for the same question.

The check that a caller and its callee agree and all other refusals are unchanged.
Owners are the transport tests in `return_transport.rs`, for AArch64 and x86-64,
and the identical objects below.

## Decision

Keep. Apple M1, `emit-obj` with the release profile, user seconds, two alternating
runs, identical objects and diagnostics.

| Program | Before | After |
| --- | ---: | ---: |
| align-llm main program, all units | 68.0 | 66.1 |
| align-pipeline main program | 18.9 | 18.7 |
| align-media `gpu-owner` | 4.1 | 4.0 |
