# Interfaces as far as a unit names them

Candidate 16 of the [survey](456-survey-of-real-programs.md).

After [plan 466](466-objects-by-what-they-use.md) a public function more compiled one object, but every unit above was
checked again. A public type more compiled all of them, because it moved the numbers of the types in their MIR.

Go [reads the export data of an object when it is first
named](https://github.com/golang/go/blob/6e676ab2b809d46623acb5988248d95d1eb7939c/src/cmd/compile/internal/importer/ureader.go).

## Rule

A unit is checked against the items which it reads of the interfaces below it, not against the whole interfaces:

1. An item of a module is read if its name and the last segment of the path of its module both stand in the source of
   the unit. Every identifier counts, also in a comment or a string, because a template has expressions in it.
   A C function is called without a path from every module, so there the name alone is enough. Behind a backslash the
   first letter may belong to an escape in a template, so the rest of the word counts as well.
2. What the text of an item names in the same way is read too, through any module. Inside its own module a name needs
   no path. The text is the signature or the definition, and the body if importers get it.
3. Modules below `pkg.` are read whole, because the compiler itself looks up functions there by fixed names.

A module of which the unit reads nothing is left out, unless the unit or something which it reads names it, so that an
error can still say what is wrong with the use. A part imports the modules which it names.

The rule can only read too much or miss a name. A missed name is an error of the checker, not another meaning: a name
with a path means one module, and one without a path means another module only if it is a C function.

## The key

The check is a function of the source of the unit and of these parts, as text and as facts. So the key of the front end
holds the hash of the parts where it had the hash of the interface. The MIR holds only types of the parts, so their
numbers stay as they are when another type comes.

The rendered part belongs to one unit. It gets a file, for its place in a message, only when a diagnostic points into
it. Until then the checker has a number which no file has.

| Cell | Owner |
| --- | --- |
| Items read through types, constants, payloads, generic and small bodies of modules two levels below; items not read | `a_unit_reads_what_it_names_and_nothing_else`: `main` misses exactly after a change of what it reads |
| The imports of a part | `a_closure_member_moving_within_the_loaded_set_misses_its_dependents`, `a_dependency_closure_change_misses_its_dependents` |
| Diagnostics in a part: cold, from the cache, from the memo, checked again | `rendered_interface_warnings_survive_every_cache_path`, `invalid_interface_locations_never_replay_a_prefix` |
| A C function of another module, called directly, in a generic body or two modules above; declared or defined in another way by the unit. Escapes in a template. Two modules with the same last segment | `a_unit_reads_what_it_reaches_without_a_plain_path` |
| Names which only the compiler knows | `pkg_db_q1`, `pkg_db_callbacks`, `pkg_frame`, `pkg_csv`, `pkg_template`, `pkg_unicode` |
| A unit checked again for its MIR | `a_rehydrated_unit_matches_the_cold_lowering`. The parts are selected again, and must have the hashes of the key |
| Tests and `explain-opt`, which read the text of a place | `core_test`, `explain_opt`: their parts have files from the start |
| Objects | `gate3_a_used_part_of_an_interface_invalidates`: another layout of a type compiles only its users |
| In one process | `public_surface_edit_misses_its_reverse_dependents` |

## Measurements

One item is added to a module, the median of 3 builds with the link, before and after:

| Changed module | Function: units checked | Function: wall time | Type: units checked and compiled | Type: wall time |
| --- | ---: | ---: | ---: | ---: |
| align-llm, `prompt_artifacts` | 46 to 1 | 2.57 to 2.20 s (-14 %) | 46 to 1 | 5.71 to 2.40 s (-58 %) |
| align-llm, `gguf` | 69 to 1 | 3.46 to 0.72 s (-79 %) | 69 to 1 | 6.39 to 0.74 s (-88 %) |
| align-llm, `runtime_options` | 66 to 1 | 2.97 to 0.37 s (-88 %) | 66 to 1 | 5.55 to 0.37 s (-93 %) |
| align-llm, `tokenizer_qwen2` | 37 to 1 | 2.98 to 1.28 s (-57 %) | 37 to 1 | 5.02 to 1.24 s (-75 %) |
| align-pipeline, `model` | 19 to 2 | 1.24 to 0.73 s (-41 %) | 19 to 2, 19 to 1 | 4.14 to 0.61 s (-85 %) |

The second unit of align-pipeline has static descriptors and is checked in every build.

| Build | Instructions |
| --- | ---: |
| align-llm from nothing | -1.7 % |
| align-pipeline from nothing | the same |
| align-llm, nothing changed | +5 %, about 0.1 of 2.1 billion: the names of all sources are read for the keys. The wall time stays within its spread |

The machine code and the constants of both programs are the same, and so are the errors and the warnings about their
sources. A warning about a body in an interface now comes only from units which read this body, and its line is the one
in the part: align-voice had 17 of these, and has 2.

## Not in it

Two modules which declare the same C function with different signatures were refused by a build if both bodies were for
the inliner. Now only a unit which reads both sees it. `alignc check` still refuses the program, as before.

## Review

One independent reader compared 691 programs of this repository and the consumers and 210 edits with the version before.

| Finding | Fix |
| --- | --- |
| P1. A C function which another module declares can be called without a path. The part had no declaration then, and a right program was refused. A wrong declaration of the unit itself was accepted | `Offer::foreign`, and a table of these names |
| P3. `{lib.\none(x)}` in a template was read as `none` | The rest of the word counts too |
| P3. A chain of n modules, all read, cost n³ steps, because each part was compared with the closure of its module: 400 modules, unchanged, 2.5 to 5.5 billion instructions | A part holds the modules which it names. 2.5 billion again, from nothing 11 % fewer than before the plan |
| P3. The text said that all diagnostics are the same | Above |
| P3. `10-cache-first-optimization.md` said that an interface is parsed once | Corrected |
| P3. No owner for C functions, escapes and equal last segments | `a_unit_reads_what_it_reaches_without_a_plain_path` |
