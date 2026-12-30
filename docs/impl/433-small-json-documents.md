# Read a small JSON document without storage for its nodes

`json.doc` of a log event of 63 bytes took 190 ns, where `json.decode` reads the same text
into a struct in 74. Two thirds of the samples were in the allocator: the nodes were pushed
to a vector which began empty and moved to storage for 4, 8 and 16 of them, and was freed
once they were copied into the arena. One request, one event and one line of a log are
documents of 5 to 50 nodes.

## Rule

| Boundary | Rule |
| --- | --- |
| Text, nodes and failure | Unchanged. |
| Up to 64 nodes | Written to a kilobyte of the stack, which is not cleared first, and copied into the arena. No storage is taken but that of the arena. |
| More | Moved to a vector once, for as many nodes as the rest of the text has if it is like the text before, and an eighth more. |
| A text which changes | The room at least doubles, also where the text so far had few nodes. It is never for more nodes than the rest can have, one for two bytes, nor for more than 16 MiB ahead of the text unless that is what doubling asks for. |
| 64 KiB of nodes or more | Unchanged. The vector is made tight and the arena takes it over, without a copy where that succeeds. |
| Reaching a node | One pointer to the first one, wherever they are, and a check against the count. |

## Owner

`json_doc_nodes_take_room_from_what_was_read` pushes nodes at chosen places of a text and
checks each time that storage is taken: at least twice the room or a node for two bytes of
the rest, never more than either, and the nodes as they were. A text of one kind with 10,000
nodes takes storage once, for at most 11,250. A long string before the numbers doubles the
room to the bound, one after them stops at the limit, and a text of 64 nodes stays on the
stack.

`json_doc_nodes_are_those_of_the_tree` ([plan 432](432-json-short-strings.md)) reads its trees
of up to 150 nodes through both. `json_doc_large_storage` holds the nodes which the arena
takes over.

14 mutations of the storage were each run against the tests of JSON, and 12 are found. One let
the node after the last one be reached, which nothing asks for: the owner now does. The other
moves a vector into the arena which could not be made tight, which this allocator always can.

## Decision

Keep. Apple M1, release runtime, best of six runs, the versions alternating.

| Document, in nanoseconds | Nodes | Before | After | Change |
| --- | ---: | ---: | ---: | ---: |
| `{}` | 1 | 29.9 | 15.3 | -49 % |
| `"abc"` | 1 | 34.7 | 20.0 | -42 % |
| `[1,2,3]` | 4 | 48.5 | 32.4 | -33 % |
| `{"id":7,"n":"ab"}` | 5 | 87.5 | 40.7 | -53 % |
| a log event of 63 bytes | 9 | 186 | 119 | -36 % |
| a chat completion of 388 bytes | 36 | 474 | 314 | -34 % |
| a configuration of 1.2 kilobytes | 221 | 1781 | 1610 | -10 % |
| 150 records, 10.7 kilobytes | 1951 | 13343 | 12685 | -5 % |

Documents of 1000 and more records are between 0 and -5 %, arrays of 200 to 10,000 strings
between +2 and -7 %, and 10,000 members with keys of 4 to 12 bytes +3 %. `json.decode` does not
come here: its rows are between 0 and +4 %, which is where the code came to lie.

## Not kept

| Trial | Result |
| --- | --- |
| Double the room without an estimate. | Small documents the same, those of 1000 records +1 to +7 %: the nodes are copied at each step. |
