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
| More | Moved to a vector for as many nodes as the rest of the text has if it is like the text before, and an eighth more. A document of one kind and up to a million nodes moves once. |
| A text which changes, or has more | The vector grows, in place where the allocator can. The room at least doubles, also where the text so far had few nodes. It is never for more nodes than the rest of a valid text can have, one for two bytes, nor for more than 16 MiB ahead of the text unless that is what doubling asks for. |
| 64 KiB of nodes or more | Unchanged from [plan 360](360-json-node-storage.md). The vector is made tight and the arena takes it over, without a copy where that succeeds. |
| Reaching a node | One pointer to the first one, wherever they are, and a check against the count. |

## Owner

`json_doc_nodes_take_room_from_what_was_read` reads an array of 10,000 numbers and finds
storage for 10,500 to 12,000 nodes, which only the true place of each node and the true length
of the text give. A document of 405 nodes which begins with a long string takes storage three
times while two containers are open, and has the nodes it must have. The test then pushes nodes
at chosen places of a text and checks each time that storage is taken: the room at least
doubles or is a node for two bytes of the rest, it is never more than what the rest can have,
and the nodes stay as they were. A long string before the numbers doubles the room to that
bound, one after them stops at the limit, and a text of 64 nodes stays on the stack.

`json_doc_nodes_are_those_of_the_tree` ([plan 432](432-json-short-strings.md)) reads its trees
of up to 150 nodes through both. `json_doc_large_storage` holds the nodes which the arena
takes over.

19 mutations of the storage were each run against the tests of JSON, and 17 are found. The
other two change nothing with this allocator: one moves a vector into the arena which could not
be made tight, the other grows a vector whose length was not set, whose bytes are moved all the
same.

## Decision

Keep. Apple M1, release runtime, best of four to six runs, the versions alternating.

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

| Large documents, in milliseconds | Nodes | Before | After | Change |
| --- | ---: | ---: | ---: | ---: |
| 30,000 records, 2.3 megabytes | 390,001 | 2.46 | 2.50 | +1 % |
| 90,000 records, 7.1 megabytes | 1,170,001 | 8.56 | 7.52 | -12 % |
| 330,000 records, 27 megabytes | 4,290,001 | 31.7 | 32.4 | +2 % |
| 2,000,000 times `0` | 2,000,001 | 12.0 | 10.1 | -16 % |
| 3,000,000 numbers of seven digits | 3,000,001 | 25.7 | 25.3 | -1 % |

Documents of 1000 records are between 0 and -5 %, arrays of 200 to 10,000 strings
between +2 and -7 %, and 10,000 members with keys of 4 to 12 bytes +3 %. `json.decode` does not
come here: its rows are between 0 and +4 %, which is where the code came to lie.

## Not kept

| Trial | Result |
| --- | --- |
| Double the room without an estimate. | Small documents the same, those of 1000 records +1 to +7 %: the nodes are copied at each step. |
| Take new storage and copy the nodes each time, also from a vector. | 330,000 records +10 %, where growing the vector gives +2 %. |
