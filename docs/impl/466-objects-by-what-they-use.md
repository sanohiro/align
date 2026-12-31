# Objects by what they use

Candidate 13 of the [survey](456-survey-of-real-programs.md).

One public function more in a module compiled every module above it again: 36 to 68 of 229 units of align-llm, 18 of 28
of align-pipeline. One object of them had other bytes, the one of the changed module. There were two reasons:

- The key of an object held the hash of each interface below the unit.
- The MIR of a unit held everything which these interfaces offer: a declaration for each public function, and the body
  of each small one for the inliner. So the hash of the MIR changed too.

Go keys [by the content of the inputs](https://github.com/golang/go/blob/6e676ab2b809d46623acb5988248d95d1eb7939c/src/cmd/go/internal/work/exec.go#L1352-L1392).

## Rule

At the end of the lowering a unit keeps the declarations and the bodies of other units which its own functions reach,
through any chain of such bodies. The hash of the MIR identifies the object, together with the target, the profile and
the versions as before. The keys of an object and of the bitcode of ThinLTO have no interfaces any more.

This is sound because code generation sees nothing of an interface but the MIR, and the hash covers all of the MIR: it
is taken of the `Debug` form. That form is derived but for two types, which the interfaces in the key had covered before:

- A float constant writes its bits if it is no number, because `f64` writes every NaN alike.
- A partition of ThinLTO has a fingerprint of every table which it is built from, and for each function which it only
  declares, what the declaration states because of the body: `cold`, and `noalias` of a borrow.

The front end still checked each unit above again, until [plan 467](467-interfaces-as-far-as-named.md).

| Cell | Owner |
| --- | --- |
| Something more on offer, declared or with a body | `gate3_transitive_invalidation`: only the changed unit misses |
| Another body for the inliner, a function used as a value or in a pipeline, another layout of a type | `gate3_a_used_part_of_an_interface_invalidates`: the units which use it miss, and the program has the new result |
| The value of a public constant | `gate3b_aggregate_const_element_edit_invalidates_dependents` |
| Another NaN as a public constant | `gate3_the_sign_of_a_nan_invalidates` |
| ThinLTO, both phases | `gate2_only_a_used_change_of_an_interface_invalidates_dependents` |
| ThinLTO, a declaration whose body changed | `gate2_what_a_body_lets_its_declaration_state_invalidates_dependents` |
| Functions of tasks, resources, callbacks and static descriptors | `task_group`, `resource_ownership`, `pkg_db_callbacks`, `pkg_db_q1`. A function which the rule misses has no declaration, and code generation refuses the unit |
| Types which only a dropped declaration used | Dropped before the tables of types are made canonical. The validation of the MIR refuses it otherwise |
| Objects of an older compiler | Another build of the compiler has other keys, and both formats have a new version |

## Measurements

One public function is added, the median of 3 builds with the link, before and after:

| Changed module | Objects | Wall time | Time of all cores |
| --- | ---: | ---: | ---: |
| align-llm, `prompt_artifacts` | 46 to 1 | 4.89 to 2.45 s (-50 %) | 21.5 to 4.9 s |
| align-llm, `gguf` | 69 to 1 | 5.65 to 3.40 s (-40 %) | 23.1 to 5.8 s |
| align-llm, `runtime_options` | 66 to 1 | 4.28 to 2.86 s (-33 %) | 16.1 to 4.2 s |
| align-llm, `tokenizer_qwen2` | 37 to 1 | 3.94 to 3.02 s (-23 %) | 12.0 to 4.5 s |
| align-pipeline, `model` | 19 to 1 | 3.20 to 1.21 s (-62 %) | 12.9 to 2.0 s |

From nothing align-llm takes 10.1 and 9.7 s, align-pipeline 3.7 and 3.6 s with 1.0 % fewer instructions. The machine
code and the constants of both programs are the same bytes.

## Not in it

A public type more still compiles every unit above again, because it moves the numbers of the types, and so does a
public function which brings a new tuple type or whose body for the inliner calls a new C function.
[Plan 467](467-interfaces-as-far-as-named.md) changes this.

## Review

| Finding | Closed by |
| --- | --- |
| P1. A public constant changed from one NaN to another was served stale, and the program printed the old bits. Inside one unit it was so before this plan | `FloatValue` writes the bits |
| P2. A partition of ThinLTO declared a function with `noalias` after its new body had lost it. Between functions of one unit it was so before | `BodyFacts` in the fingerprint |
| P1, found by the tests of plan 467. A module with types only which imports a small function no longer built: nothing was left of its MIR, and the lowering took that for a loss. The same for a module with tests only | Only functions of the unit itself have to be there: `a_unit_with_types_only_builds`, `core_test` |
| P3. The script which compares two old commits lost a field which these commits still have | Back in the script and in `json.md` |
| P3. Too much was claimed for a new public function | This section, and `10-cache-first-optimization.md` |
| P3. The test did not see whether the other units hit | It compares all four units |
