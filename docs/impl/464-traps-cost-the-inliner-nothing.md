# Traps cost the inliner nothing

Candidate 8 of the [survey](456-survey-of-real-programs.md).

The inliner of LLVM counts the price of a call for each call in a function, also for one which ends the program. A
bounds check has such a call. So `heap_swap` and `scalar_code` of the tokenizer, a few loads and stores each, stayed out
of their callers for calls which never run. Go
[counts no panics](https://github.com/golang/go/blob/6e676ab2b809d46623acb5988248d95d1eb7939c/src/cmd/compile/internal/inline/inl.go#L55).

## Rule

In the profiles `release` and `fast`, each direct call of a function which carries `noreturn` gets `call-inline-cost` 0,
an attribute which
[the cost model of LLVM reads](https://github.com/llvm/llvm-project/blob/ca7933e47d3a3451d81e72ac174dcb5aa28b59d1/llvm/lib/Analysis/InlineCost.cpp#L703-L717).
The comparison and the branch before it keep their price. The model also no longer takes the call for a write which ends
the reuse of loads before it. `small` and `tiny` keep the price of the call too, because
there it stands for its size. The attribute has no other meaning, so a wrong number costs speed and no more.

| Cell | Owner |
| --- | --- |
| Every trap in `release` and `fast`, no other call, nothing in the other profiles | `traps_cost_the_inliner_nothing_in_fast_profiles` |
| Traps which come with the bodies of the runtime | Held by the order in `build_program_module`, which merges the runtime first. No test, only speed depends on it |

## Measurements

Instructions, best of 3, before and after, with frozen inputs:

| | Before | After |
| --- | ---: | ---: |
| Tokenizing source code | 2,213 M | 2,108 M (-4.7 %), cycles -3.0 % |
| Tokenizing Japanese | 2,270 M | 2,154 M (-5.1 %), cycles -2.8 % |
| Text of tokens | 1,035 M | 1,002 M (-3.2 %), cycles -0.3 % |
| `--index`, sampler, small commands | | within 0.2 % |
| Machine code of align-llm | 2,889,492 | 2,891,188 bytes (+0.06 %) |
| Machine code of align-pipeline | 1,835,708 | 1,835,708 bytes |

The output of all these commands is the same bytes. A build takes as long as before.
