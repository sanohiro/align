# Copies of the analysis states share their tables

The move check and the escape check follow the control flow with a state of about twenty tables: borrowed
roots, headers, ended sources and others. Every branch starts with a copy of the state before it, and the
states of all branches are joined after it. Each copy copied every table, and each join went through all of
them, although a branch changes few.

Sharing was tried twice for `BorrowState`, after plans 409 and 445. The whole state gave 0.4 %, for nearly
every copy is written to. Its parts gave 1 to 2 %, and were left. Three things are new here: the join leaves
an unchanged table shared, so that the copies made after it stay cheap; other operations which change nothing
leave it shared too; and the escape check shares its tables in the same way.

## Rule

| Boundary | Rule |
| --- | --- |
| Table | `Shared<T>` in `align_sema/src/shared.rs`. A copy is a counted pointer. Reading goes through `Deref`. Taking a table to change it makes it the state's own first, if another state has it |
| Join | `join_from` for both states and both kinds of tables. An entry which is missing is taken as it is, equal facts are not joined, and one table on both sides needs nothing. This holds because every fact joined with itself is that fact |
| Kept shared | A join, a removal (`remove`), a selection (`keep`), a rename and the marking of ended roots (`change`) which change nothing. `change` asks every value first. Beside each rename of a fact stands the question `generations_change`, which names the same parts |
| Not of this form | Missing backing is unknown and not the identity, active alternatives and origins of places hold only if both paths know them. These keep their own rules |
| Unchanged | Facts, change bits of the fixed point, diagnostics, and that the state of the escape check can be sent between threads |
| Order of a table | A hash table may grow in another step than before, and so be walked in another order. One report depended on that order: which of several dependents of a resource it names. It names the first one declared now |

`EscapeState` had a guard which reserved room before a join, and one for equal facts (plan 21, items on
joins). The first is retired: `extend` reserves by its own rule, for the new and the changed entries. The
second is in `join_from`.

## Owner

| Cell | Owner |
| --- | --- |
| Joins of all tables of three keys, against a plain union, for both kinds: result, change bit, still shared if unchanged, equal facts not asked about | `a_join_takes_what_is_new_and_keeps_an_unchanged_table_shared` |
| Removal, selection, change and insertion: result, shared if nothing changed, the other copy untouched | `a_copy_shares_until_it_changes` |
| Every fact of the move check joined with itself | `a_fact_joined_with_itself_is_that_fact` |
| Every table of `BorrowState`, with keys on both paths and on one, in both orders | `a_join_of_borrow_states_joins_every_table` |
| Every table of `BorrowState` and every part of a fact which can hold a generation: a rename of it is seen, a rename of another one leaves the table shared | `a_rename_changes_every_table_which_has_the_generation_and_no_other` |
| Every table of `EscapeState` | `escape_state_join_preserves_facts_changes_and_storage`, as before |
| The dependent which is named | `borrowed_resource_record_projection_keeps_ownership_and_provenance_rules` |
| Entries which nothing reaches, and owners which are only observed | `only_an_owner_with_a_header_keeps_its_end_and_releases` |

Twenty-four of twenty-five changes are found. The last removes the shortcut for one table on both sides, which
gives the same result more slowly. All tests of `align_sema`, `align_mir`, `align_codegen_llvm` and the driver
pass, 5,459 in 346 programs. All 801 sources of the consumers give the same raw IR, exit code and diagnostics.
Nothing depends on the target.

## Decision

Keep. Thousand millions of instructions, Apple M1, release profile, on a busy machine.

| Program | Command | Before | After | Change |
| --- | --- | ---: | ---: | ---: |
| align-llm main program | `emit-llvm` | 149.7 | 139.6 | -7 % |
| align-pipeline main program | `emit-llvm` | 42.3 | 41.5 | -2 % |
| align-media `gpu-owner` | `emit-llvm` | 13.6 | 12.7 | -7 % |
| align-llm `prompt_verifier_smoke` | `emit-llvm` | 30.1 | 28.8 | -4 % |
| align-llm main program | `emit-obj` | 362.4 | 351.6 | -3 % |
| align-pipeline main program | `emit-obj` | 114.2 | 113.4 | -1 % |

The gain comes from the sharing: the early return of a rename without a generation alone gives nothing. Of the
7 % the escape check has about 1.4.

No other compiler was read for this: it is work whose result nobody used.
