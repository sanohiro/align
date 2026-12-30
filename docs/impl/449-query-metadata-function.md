# The metadata of a query is written once

A static query has a generated function which answers `pkg.db.meta_query`: from a driver, a detail and an
index to a row of 24 fields. It had a block for every row, and each block stored all 24 fields, loaded
the finished row, wrapped it in `Some` and returned it. A query of align-pipeline has 14 to 22
such rows. The functions of its thirteen queries were 6 % of the optimized IR of the program and 8 % of the
work of the compiler, while none of the five consumers calls `meta_query`.

The descriptor names the function and `meta_query` may be called from another module, so it cannot be
left out.

## Rule

| Boundary | Rule |
| --- | --- |
| Fields which all rows have in common | Stored once, before the first test. Most of the 24 are: the query, the hashes of its artifact and its source, the driver restriction, and what only a checked query knows. The driver and the hash of what is sent to it are common only if the query has one driver. |
| Equal rows | Share one block. For a declared query the rows of `Summary` and `Full` are the same, and the one row of `Names` is the first of them. |
| The result | One block loads the row, wraps it and returns it. |
| Unchanged | Which row is returned for which driver, detail and index, none for every other, the signature, the symbol, the descriptor, and `generated_query_meta_rows`, from which the rows come. |
| At run time | Not measured. The function tests its candidates in the same order as before, and now stores the common fields also when it returns none. |

## Owner

| Cell | Owner |
| --- | --- |
| Every driver, detail and index from one before the first to one behind the last, for no row, one row and seven rows with equal ones, on the written function; the number of stores | `every_row_is_the_one_which_was_asked_for` |
| The place of each of the 24 fields, by its name | `every_field_of_a_row_has_its_place` |
| Only stores of constants, and no other work | `static_query_metadata_thunk_links_from_its_producer_unit` |
| A program which reads the rows | `static_query_metadata_materializes_exact_declared_projections` |

Five changes are found: two texts which change places, a field taken for common when only two rows
agree, rows taken for equal by their first field, a field which is not stored, and equal rows written
twice.
All 5,450 tests of the compiler and the driver pass on macOS ARM64, and `scripts/db-verify-local.sh`, whose
fourteen suites run against live databases.

## Decision

Keep. Compared with plan 448, on macOS ARM64, all units of align-pipeline.

| | Before | After | Change |
| --- | ---: | ---: | ---: |
| Instructions of the compiler, thousand million | 135.9 | 126.3 | -7 % |
| Machine code, bytes | 715,420 | 705,960 | -1.3 % |

With one row for each query, the least there could be, the numbers are 125.1 and 696,040. A program
without `pkg.db` has no such function. No other project was read.
