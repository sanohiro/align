# std.xml — public contract and implementation design

> 🌐 **English** · [Japanese](./ja/xml.md)

> **Status:** IMPLEMENTED 2026-09-05.

## Authoritative public-contract ledger

This table is the authority for the first `std.xml` capability. Later prose and implementation may
make a cell more explicit but must not widen it. V1 is one bounded, forward-only reader for an
in-memory UTF-8 XML 1.0 document. It is not a DOM, validating parser, namespace processor, query
language, serializer, file or network loader, or general entity processor.

| Public surface | Exact inputs, defaults, validation, and evaluation | Exact result, errors, and effects | Ownership, lifetime, allocation, and cleanup | Compiler/runtime owner, artifact, and cache identity | Prerequisite and acceptance owner |
|---|---|---|---|---|---|
| `xml.event { Start, End, Text }` | Closed source/discriminator order is exactly `Start = 0`, `End = 1`, `Text = 2`. There is no comment, declaration, processing-instruction, attribute, EOF, error, or unknown event tag. | Copy and Pure. A source-formed value has no error or abort path. `None` from `next` is the sole EOF representation. | The settled one-field enum aggregate `{ i32 tag }`; no borrow, allocation, Drop, numeric conversion, or retained state. | `align_sema` owns the unique builtin nominal definition and qualified type/variant resolution behind `import std.xml`. HIR/MIR retain the ordinary enum aggregate; interface and cache identity use the existing nominal named-type grammar. | Exact tag/order, construction/match, qualified import, malformed checked-HIR/MIR, interface round trip, and cache-mutation owners. |
| opaque Move `xml.reader` | A reader exists only after one successful `xml.parse`. It is a bound, initialized, single-owner forward cursor. It has no public constructor, fields, clone, reset, seek, raw-input accessor, conversion, or default. | Pure as an in-memory value. Its mutable cursor prevents concurrent/shared `next`; the type is not Send, Sync, printable, comparable, collection-storable, capturable by parallel work, global, or native-source-compatible. | Owns the consumed input allocation and one runtime shell. Move transfers both; Drop frees both exactly once. It may move through the ordinary admitted handle carriers and scalar tagged payloads, subject to existing region/Drop rules. | New `Ty::XmlReader` / `Scalar::XmlReader`, checked HIR/MIR ownership, canonical type-codec leaves `72` / `48`, runtime key selection, and Drop key. Whole-program and per-unit identity include the imported module, operations used, compiler/runtime implementation, target, and ordinary build inputs; no locale, environment, filesystem, network, MIME, or namespace registry participates. | Move-in/out/nulling, replacement, direct/Result/user-sum return, `if`/`match`/`else`/`?`/`map_err`/loop/early exits, malformed cleanup, whole/per-unit/generic, exact type codec, and one-shell/input-free owners. |
| `xml.parse(input: string) -> Result<xml.reader, Error>` | Evaluates and consumes `input` exactly once. Input is already valid UTF-8 by `string`; its empty representation is exactly canonical `{null, 0}` and owns no allocation, while a positive length names exactly one allocator-compatible owned allocation. Parsing applies the exact accepted grammar below. One optional leading U+FEFF is consumed. An optional XML declaration must be first, must say exact version `1.0`, may say only case-insensitive `UTF-8`, and may say `standalone='yes'|'no'` in XML declaration order. There is exactly one root. Maximum element depth and attributes on one element are each 256, inclusive; the next item is invalid. There are no options or ambient encoding/MIME defaults. | `Ok(reader)` only after complete-document validation. Empty input, malformed XML, forbidden markup, unsupported declaration/encoding, invalid XML character/name/reference, duplicate attribute, mismatched nesting, second root, or either bound returns `Error.Invalid`. OOM and an impossible compiler-produced status hard-abort. An unsafe caller gets `AL_INVALID` for the mechanically detectable pointer-shape, representation, and supplied-range alias failures below; any pointer that passes those shape checks but lacks required provenance, lifetime, accessibility, or exclusivity violates the unsafe contract and is not promised a safe abort. Pure; no I/O, lookup, logging, callback, entity fetch, or partial publication. | The source operation consumes the input once. After mechanical preflight the runtime accepts either no allocation for canonical empty or the positive-length allocation. Public XML failure releases that responsibility exactly once, a no-op for canonical empty; success retains the unchanged positive-length allocation and allocates exactly one fixed-size reader shell. A mechanically rejected unsafe call leaves output untouched and accepts no input ownership. Validation uses fixed 256-entry stack scratch and no owned allocation. No input copy, event tape, tree, namespace/entity table, or per-element allocation exists. | Checked `XmlParse` HIR/MIR; runtime `align_rt_xml_parse` on existing shape A08 `i32(ptr, i64, ptr)`. Runtime status is `0 = success`, `-1 = public Error.Invalid`, positive `AL_INVALID = mechanically detectable private ABI rejection`; no other result is accepted. Capability/runtime fingerprints select XML only when used. | Shipped owned string/Result/Move handle patterns; W3C and cloud-response corpus, declaration/grammar/character/name/reference Cartesian matrix, exact limits, first-error/no-publication, allocation/free, direct/imported/function-value, whole/per-unit, cache, ABI, and optimized/unoptimized owners. |
| `r.next() -> Option<xml.event>` | `r` is mutably borrowed and advances exactly once. It emits the event stream below. Every empty element emits `Start` and then one synthesized `End`. Repeated calls after EOF return `None`. | Total for a compiler-produced valid live reader, Pure, and allocation-free. It never returns `Error`; a detectable null, moved, or malformed fixed private state hard-aborts before input access, and a damaged open-element entry when its end tag is read. A raw caller's pointer/access/exclusivity violation is outside the unsafe ABI contract. | Borrows the reader for the call and retains no external value. It mutates only cursor/current-event fields in the shell. The returned Copy enum has Static lifetime. | Checked `XmlNext`; `align_rt_xml_next` on A03 `i32(ptr)`, returning `0 = None`, `1 = Start`, `2 = End`, `3 = Text`; every other i32 aborts. | Exact event order, empty-element pair, skipped markup, repeated EOF, mutable receiver, no allocation, malformed state, and direct/imported/generic/whole/per-unit owners. |
| `r.name() -> str` | Valid only while the current event is `Start` or `End`. Returns the exact lexical element `Name` after UTF-8 decoding, with original case and colon bytes. An `End` synthesized for an empty element returns that element's start-tag name. A call before first `next`, on `Text`, or after EOF aborts as a programmer error. | Pure, total in the admitted state, and allocation-free. It performs no namespace expansion, prefix resolution, Unicode normalization, case folding, or entity decoding. | The zero-copy view points into the reader-owned input and is region-tied to the reader's current cursor state. It cannot outlive the reader or remain live across mutable `next`; `.clone()` is the explicit escape. | Checked `XmlName`; `align_rt_xml_name` on A19 `i32(ptr, ptr)`. Complete pointer-shape, shell-field, internal-range, and output-alias preflight failure leaves output untouched. It then zeros `{ptr, i64}`; wrong-state failure leaves canonical zero, while success installs the view. Codegen aborts on nonzero status. | Start/explicit-End/synthesized-End names; Unicode/colon names; current-state negatives; region escape, clone, move/Drop, raw view, and ABI output owners. |
| `r.attribute_count() -> i64` | Valid only on `Start`. Returns the exact source-order attribute count in `0..=256`; namespace declarations count as ordinary attributes. Wrong current state aborts. | Pure, total in the admitted state, and allocation-free. | Borrows the reader only for the call; result is Copy/Static. | Checked `XmlAttributeCount`; `align_rt_xml_attribute_count` on A29 `i64(ptr)`. A negative or value above 256 aborts. | Zero/exact-limit counts; Start/self-closing; wrong-state/malformed-state; no-allocation and ABI owners. |
| `r.attribute_name(index: i64) -> str` | Valid only on `Start`; `index` is zero-based source order and must be in `0..<attribute_count`. Returns the exact lexical XML `Name`. A negative/out-of-range index or wrong state aborts. | Pure, total in the admitted state, and allocation-free. No namespace expansion, prefix resolution, Unicode normalization, or case folding. | The zero-copy view points into reader-owned input and has the same current-cursor region as `name`; it cannot cross `next` or reader Drop without `.clone()`. | Checked `XmlAttributeName`; `align_rt_xml_attribute_name` on A20 `i32(ptr, ptr, i64)`. Complete pointer-shape, shell-field, internal-range, and output-alias preflight failure leaves output untouched. It then zeros the output; wrong-state/index failure leaves canonical zero, while success installs the view. Codegen aborts on nonzero status. | Source order, Unicode/colon/`xmlns` names, bound edges, region escape/clone, wrong state, malformed ABI, and whole/per-unit owners. |
| `r.attribute_value(index: i64) -> string` | Same admitted state and index rule as `attribute_name`. Returns the complete XML 1.0 normalized value: predefined/numeric references are decoded; literal tab/LF/CR are normalized to spaces after document line-end normalization; a character reference contributes its referenced character and is not re-normalized. Quotes are delimiters, not data. | Pure. Invalid state/index aborts. A valid call returns one fresh owned string, including a canonical zero-allocation empty string; OOM aborts. No error, fallback, lazy decode, or retained cache exists. Repeated calls repeat the allocation/copy. | Borrows the reader during decoding only. A nonempty result owns exactly one right-sized allocation and freely outlives cursor/reader; empty is canonical `{null,0}`. The reader and input are unchanged. | Checked `XmlAttributeValue`; `align_rt_xml_attribute_value` on A20 `i32(ptr, ptr, i64)`. Complete pointer-shape, shell-field, internal-range, and output-alias preflight failure leaves output untouched. It then zeros the owned output; wrong-state/index failure leaves zero, and successful fill publishes only the final allocation. | All quote/entity/character/line-end combinations, empty/nonempty exact allocation, repeated calls, state/index negatives, failure no-publication, Drop, and ABI owners. |
| `r.text() -> string` | Valid only on `Text`. An ordinary text run is one maximal nonempty sequence of adjacent XML `CharData` and `Reference` productions; references, including consecutive references, do not split it and are decoded after document line-end normalization. A comment, CDATA section, child start/end tag, or enclosing end tag ends the run. Each nonempty CDATA section is a separate `Text` whose literal character content is returned after line-end normalization; entity-looking bytes remain literal. Comments are skipped. Wrong current state aborts. | Pure. Returns one fresh owned string; nonempty output is exact, empty is never emitted as `Text`. OOM aborts. Repeated calls repeat allocation/copy. | Borrows the reader only during the call. Result owns one right-sized allocation and freely outlives cursor/reader. The reader and input are unchanged. | Checked `XmlText`; `align_rt_xml_text` on A19 `i32(ptr, ptr)`. Complete pointer-shape, shell-field, internal-range, and output-alias preflight failure leaves output untouched. It then zeros the owned output; wrong-state failure leaves zero, and successful fill publishes only the final allocation. | Exact `CharData`/single/consecutive-reference coalescing and comment/CDATA/child boundaries, whitespace/line ends, non-ASCII UTF-8 acceptance/preservation, NUL rejection at parse, repeat allocation, wrong state, Drop, malformed ABI, and whole/per-unit owners. |

## Source surface and use

```text
xml.event { Start, End, Text }
xml.reader

xml.parse(input: string) -> Result<xml.reader, Error>
r.next() -> Option<xml.event>
r.name() -> str
r.attribute_count() -> i64
r.attribute_name(index: i64) -> str
r.attribute_value(index: i64) -> string
r.text() -> string
```

`event` and `reader` are available only through their qualified `xml.event` and `xml.reader`
spellings after `import std.xml`. The existing unqualified I/O `reader` is unchanged. There is no
bare XML alias, overload, default option, declaration API, or source-visible unsafe entry.

Declarations and calls remain separate:

```align
import std.xml

fn first_key(body: string) -> Result<string, Error> {
  mut doc := xml.parse(body)?
  loop {
    event := doc.next() else { break }
    match event {
      Start => {
        if doc.name() == "Key" {
          next := doc.next() else { return Err(Error.Invalid) }
          match next {
            Text => { return Ok(doc.text()) }
            Start => {}
            End => {}
          }
        }
      }
      End => {}
      Text => {}
    }
  }
  Err(Error.NotFound)
}
```

The input is an owned `string`, not `str`, because the reader must retain it. An HTTP response body
is a borrowed byte view; the consumer validates UTF-8 and writes the copy explicitly:

```align
response := http.parse(data)?
body := response.body()
text := body.as_str()?
doc := xml.parse(text.clone())?
```

Passing an owned string local transfers it without copying. This is the only parse path.

## Accepted XML 1.0 profile

The lexical authority is [XML 1.0 Fifth Edition](https://www.w3.org/TR/xml/), with the explicit
profile below. “Well formed” here means the document entity satisfies the applicable XML 1.0
productions and well-formedness constraints after removing the forbidden constructs; it does not
mean DTD validity or Namespaces-in-XML conformance.

The consumer acceptance corpus includes the published
[Amazon S3 ListObjectsV2](https://docs.aws.amazon.com/AmazonS3/latest/API/API_ListObjectsV2.html)
and [Azure List Blobs](https://learn.microsoft.com/en-us/rest/api/storageservices/list-blobs) XML
response forms. Provider status is not parser truth: S3 explicitly permits an HTTP 200 response
whose body is invalid XML, so package consumers must keep `xml.parse` failure distinct from HTTP
status success.

V1 accepts exactly these document components:

- one optional leading U+FEFF byte-order mark;
- one optional XML declaration at absolute document start after that mark;
- XML `S` whitespace and comments before and after the root;
- exactly one properly nested root element, ordinary start/end tags, empty-element tags, attributes,
  character data, CDATA sections, comments, the five predefined entity references, and decimal or
  hexadecimal numeric character references; and
- UTF-8 input only. The declaration is absent or names case-insensitive `UTF-8`; no transport or
  caller encoding label can override the actual `string` encoding.

V1 rejects before reader publication:

- every `DOCTYPE`, internal/external DTD subset, entity/notation/element/attribute declaration,
  conditional section, parameter entity, declared general entity, and external entity;
- every processing instruction other than the initial XML declaration. The XML declaration is not
  an event and is not treated as a processing instruction;
- XML 1.1, any version spelling other than exact `1.0`, every non-UTF-8 encoding declaration, a text
  declaration, and a misplaced or repeated XML declaration;
- invalid XML characters, names, references, comments containing `--` or ending with `-`, ordinary
  character data containing `]]>`, unquoted/duplicate attributes, mismatched tags, text outside the
  root other than XML `S`, a missing or second root, depth 257, and attribute 257 on one element.

The complete XML 1.0 Fifth Edition `Char`, `NameStartChar`, and `NameChar` ranges are accepted.
In particular, names are Unicode and case-sensitive; colon is an ordinary name character. The
Namespaces in XML QName and binding rules are not applied: `p:item` is returned exactly as
`"p:item"`, `xmlns` declarations are ordinary attributes, and undeclared, rebound, or multi-colon
prefix spellings are not rejected if the underlying XML `Name` is well formed. Duplicate attributes
are compared by the exact lexical XML `Name`, not by an expanded namespace pair.

Raw CRLF and raw CR in the document entity normalize to LF before token interpretation, including in
CDATA and attribute literals. A numeric reference such as `&#13;` contributes CR after that phase
and therefore remains CR. Attribute literal tab/LF becomes a space; numeric references to those
characters remain the referenced character. Only `&amp;`, `&lt;`, `&gt;`, `&apos;`, and `&quot;` are
named references. Reference expansion is one scalar at a time and never recursive, so neither XXE
nor exponential entity expansion has a representation in the accepted grammar.

Comments and the XML declaration are validated and skipped. They never produce a public event.
One ordinary `Text` is the maximal nonempty sequence of adjacent XML `CharData` and `Reference`
productions. A reference never splits that event: `<a>x&amp;y&#33;</a>` emits `Text("x&y!")`, and
`<a>&amp;&lt;</a>` emits one `Text("&<")`. A comment, CDATA section, child start/end tag, or the
enclosing end tag ends the ordinary run. Every nonempty CDATA section produces one separate
`Text`; empty ordinary runs and empty CDATA sections produce no event. Whitespace inside the root
is ordinary text and is preserved; whitespace outside the root is skipped.

## Event, cursor, and view rules

For this input:

```text
<a x="1">left<!-- gap --><![CDATA[<&]]><b/>right</a>
```

the exact event sequence is:

```text
Start(a), Text("left"), Text("<&"), Start(b), End(b), Text("right"), End(a), EOF
```

Attributes are not events. On `Start(a)`, `attribute_count()` is one,
`attribute_name(0)` is the view `"x"`, and `attribute_value(0)` is a fresh owned `"1"`. The
current event and its getter state remain unchanged until `next` is called again. An outstanding
`name` or `attribute_name` view prevents that mutable call through the ordinary region rule.

All programmer-state errors use one hard-abort path: a getter on the wrong event, an invalid
attribute index, use after move, or malformed private state does not masquerade as malformed input.
All document errors are discovered by `parse`; `next` never encounters a recoverable parse error.
This gives consumers one error boundary and prevents partially consumed invalid cloud responses.

## Parser, resource, and security contract

`parse` is an iterative complete-document validation pass. It uses fixed 256-entry stack storage for
open-element name spans and no recursive call proportional to input depth. It first checks the
encoding and the characters of the whole document, and then its grammar from left to right, so a
refused document may have been read to its end. Attribute uniqueness is checked in source order with
fixed 256-entry span/key scratch and byte confirmation after any key match. Key collisions cannot
change acceptance. The limits are inclusive and deterministic: depth 256 and 256 attributes succeed;
the next start nesting or attribute returns `Error.Invalid`.

On success the runtime allocates one fixed-size reader shell. The shell owns the original string
allocation, cursor and current-event offsets, and fixed room for the names of the open elements and
the attribute offsets of the current start. The start of an empty element is an event kind of its
own, which stands for the pending end. An unused part of the fixed room is not initialized. The shell
stores no tree, event tape, copied name, normalized value, entity table, namespace map, or source
location. `next` scans each source byte a bounded number of times across a complete traversal; it
performs no allocation. `name`, `attribute_count`, and `attribute_name` are O(1) from current
offsets. `text` and `attribute_value` decode their selected source range in one pass, because the
result is never longer than the range. A nonempty result is one allocation of its exact length.
Where a range of more than 256 bytes has something to decode, that allocation has the length of the
range until it is decoded, and is then shrunk. No buffer grows. Total parse and one full event
traversal are O(input bytes); resident memory is the input allocation plus one constant-size shell.

No XML operation reads a URL, path, environment variable, catalog, locale, timezone, MIME header,
network response, or process-global parser setting. There is no callback or user code during
validation. Rejecting all DTD, entity, element, attribute-list, and notation declarations and every
processing instruction closes XXE, DTD retrieval, XInclude-by-PI, and billion-laughs-style entity
expansion by construction rather than through a configurable switch. The separately defined one
optional initial XML declaration remains accepted and skipped.

## Validation and error precedence

Source checking first proves exact import, receiver, argument/result types, consuming input mode,
mutable receiver for `next`, and current-view region constraints. Every raw ABI entry is `unsafe`.
The runtime may inspect pointer integers and lengths to mechanically reject null where forbidden,
misalignment, negative length, noncanonical empty, address-range overflow, and supplied-range alias
without dereferencing any pointer. A caller may therefore pass those exact malformed shapes and rely
on the specified rejection. Every nonnull pointer that passes the applicable shape checks and could
then be accessed must have provenance, lifetime, dereferenceability, and read/write accessibility for
its exact range. An output range is exclusive from access not represented by the call. A positive
parse input owns its exact allocator-compatible range; zero length is valid only with null and owns
no allocation. A reader pointer that passes shape checks addresses one live allocation intended as a
shell; getters and count have shared access, while `next` and nonnull `free` have exclusive access.
When the operation will follow the shell's stored input pointer, that live allocation and exact
readable range are also caller preconditions unless the shell was published unchanged by this
runtime. Violating a post-shape-check caller precondition has no behavior guarantee; an aligned,
nonnull integer address alone is not evidence that a pointer is valid.

Within those preconditions, the runtime performs every mechanically detectable range and alias check
with raw address arithmetic and scalar loads before it creates a Rust reference or slice. The parse
boundary uses this exact order:

1. Check the output header for nonnull, alignment, and representable fixed-size range. Check input
   length first; zero requires null, while positive length requires nonnull and a representable
   address range. Check the output header is disjoint from that range. These checks inspect address
   values only. A failure returns `AL_INVALID`, leaves output untouched, and accepts no input
   ownership; in particular, `(nonnull, 0)` is rejected and never freed.
2. After the post-shape-check pointer preconditions hold, store null to the output and accept either
   no allocation for canonical `{null, 0}` or the positive-length allocator-owned input.
3. Treat empty input as public `Error.Invalid`; otherwise validate the encoding and the characters of
   the whole input, and then optional BOM/declaration and the document left-to-right. Every grammar,
   character, name, reference, uniqueness, nesting, depth, and attribute-bound failure returns the
   same public `Error.Invalid`, frees the input once, and leaves output null. Because there is no
   diagnostic or subcode, order among two XML-invalid bytes is not publicly distinguishable.
4. After complete validation only, allocate and initialize one shell, transfer input ownership into
   it, and publish its pointer. OOM aborts under the language policy.

An output-bearing getter first checks the output and reader pointer shapes and output/fixed-shell
disjointness using address values only. After the post-shape-check pointer preconditions hold, it uses
raw scalar loads to validate shell magic and fields without following the stored input, then checks
stored shell/input internal disjointness and output/input disjointness. Any failure in this complete
mechanical preflight leaves output untouched. Only then does it zero `{ptr, i64}`, validate current
state and index, and form input views. A state/index failure leaves canonical zero, for borrowed and
owned outputs alike. An owned getter decodes once and publishes only the completed allocation of the
exact length. A reference which can no longer be read leaves canonical zero as well. Other bytes of
the text are copied as `parse` accepted them, without a second look at their encoding. `next`
requires exclusive access to a genuine live shell and validates the shell before following its
input. `free` accepts null; a nonnull argument must be a genuine exclusively held shell. A detectable
malformed genuine shell aborts before following an invalid stored input range, then a valid Drop
frees input and shell exactly once. The runtime does not claim to authenticate an arbitrary dangling
address.

Here structural shell-field validation means the magic and one tag over all fixed fields, which the
call that wrote them has stored with them: the input range, the cursor, the current offsets, the
counts and the event. It takes constant time and refuses a change of any one of them. An attribute
entry or an open element name is validated only by the call which reads it: an attribute getter
treats a damaged selected entry as a preflight failure, and `next` checks the innermost open name at
an end tag. A structurally valid event that is not admitted by the selected getter is the later
current-state check after output zeroing.

## Compiler, interface, and runtime shape

The capability adds one Move type, one ordinary enum, and eight keyed runtime identities:

| Runtime key | Exact symbol | Existing ABI shape and declaration | Exact Rust ABI and status |
|---|---|---|---|
| `XmlParse` | `align_rt_xml_parse` | A08: `i32 @SYM(ptr, i64, ptr)` | `unsafe extern "C" fn(*mut u8, i64, *mut *mut XmlReader) -> i32`; `0` success, `-1` public invalid, positive `AL_INVALID` malformed ABI |
| `XmlNext` | `align_rt_xml_next` | A03: `i32 @SYM(ptr)` | `unsafe extern "C" fn(*mut XmlReader) -> i32`; `0..=3` as the EOF/event table |
| `XmlName` | `align_rt_xml_name` | A19: `i32 @SYM(ptr, ptr)` | `unsafe extern "C" fn(*const XmlReader, *mut AlignStr) -> i32`; zero only on success |
| `XmlAttributeCount` | `align_rt_xml_attribute_count` | A29: `i64 @SYM(ptr)` | `unsafe extern "C" fn(*const XmlReader) -> i64`; `0..=256` only |
| `XmlAttributeName` | `align_rt_xml_attribute_name` | A20: `i32 @SYM(ptr, ptr, i64)` | `unsafe extern "C" fn(*const XmlReader, *mut AlignStr, i64) -> i32`; zero only on success |
| `XmlAttributeValue` | `align_rt_xml_attribute_value` | A20: `i32 @SYM(ptr, ptr, i64)` | `unsafe extern "C" fn(*const XmlReader, *mut AlignStr, i64) -> i32`; zero only on success; out owns runtime allocation |
| `XmlText` | `align_rt_xml_text` | A19: `i32 @SYM(ptr, ptr)` | `unsafe extern "C" fn(*const XmlReader, *mut AlignStr) -> i32`; zero only on success; out owns runtime allocation |
| `XmlFree` | `align_rt_xml_free` | A62: `void @SYM(ptr)` | `unsafe extern "C" fn(*mut XmlReader)`; null-safe |

All Rust definitions use C calling convention and must not unwind across it. Their generated LLVM
declarations keep the existing shapes' empty curated function, return, memory, and parameter
attribute sets unchanged. A124 remains the
next unreserved shape. Implementation activation adds eight keys/symbols/exports/fingerprint rows
atomically; the design alone changes no active registry count.

`Ty::XmlReader=72` and `Scalar::XmlReader=48` are append-only canonical type-record-v3 leaves.
Their exact bytes are `[3, 0, 0, 0, 0, 72]` and, for
`Ty::Option(Scalar::XmlReader)`, `[3, 0, 0, 0, 0, 4, 48]`. Tags 73 and 49 remain unknown until a
later accepted capability. `xml.event` uses the existing nominal enum grammar and consumes no new
type-codec discriminator. The producer-certificate field below changes the function-record grammar
and therefore bumps `align_interface::FORMAT_VERSION` from 8 to exactly 9. Unknown, truncated,
missing-payload, and trailing records reject before cache publication.

## Implementation closure matrix

Implementation must close this matrix in one author-side pass before its one preflight review. One
parameterized owner may close many cells; a row does not require a new fixture when an existing
mutation-discriminating owner covers it.

| Axis | Required implementation closure | Exact regression owner |
|---|---|---|
| Type formation and import | Register `std.xml`, unique `xml.event`, `xml.reader`, exact method set, qualified-only spellings, consuming parse input, mutable `next`, borrowed getters, and their effects. Reject unimported, bare/wrong receiver, arity/type/mode, collision, comparison/print/collection/parallel/native forms before HIR. | Sema unit matrix plus driver import/interface tests and builtin nominal tripwire. |
| Parse construction and failure | Move the selected owned string path exactly once and null its source. Accept only canonical `{null,0}` with no allocation or a positive allocator-owned range. First mechanically reject output null/misalignment/overflow, negative length, noncanonical `(nonnull,0)`, positive-null/overflow, and output/input alias by address values alone; only a shape-passing pointer has provenance/access preconditions. Preflight failure leaves output untouched and accepts no ownership. Compiler-produced public invalid releases accepted input responsibility once, a no-op for empty, with null output. Allocate/publish one shell only after complete success and map exactly `-1`. | Direct local/field/tagged/function-result, block/`if`/`match`/`else`/`?`/`map_err`/loop/early-return matrix; invalid corpus; output null/misalignment/overflow × input negative/canonical-empty/noncanonical-empty/positive-null/positive-valid/overflow × alias owner; no-free for rejected `(nonnull,0)`, input/shell allocation, untouched/zeroed output, and publication counters. |
| Move-out, replacement, return, Drop | Sweep XmlReader through every canonical Move/cleanup/resource predicate, control join, storage generation, interface mode, and Drop-key map. Null-safe Drop; malformed nonnull fixed state abort before input access; input then shell free exactly once. | Handle-type/Drop-key tripwires; move/use-after-move/replacement/return/control cleanup tests; malformed state and allocation balance. |
| Grammar and profile | Implement the W3C ranges/productions and the explicit BOM/declaration/comment/CDATA/reference/DOCTYPE/PI/DTD/namespace profile without lenient library defaults. Keep depth and attribute bounds exact. Attribute uniqueness uses hash candidate selection followed by exact byte confirmation. | Independent semantic corpus: W3C-style valid/invalid vectors, S3/Azure examples, every forbidden opener in prolog/content, Unicode range edges, name/reference/comment/CDATA/tag/attribute products, 255/256/257 bounds. A white-box unit feeds two different valid name spans the same stored candidate hash and accepts them, then rejects identical bytes; the test-only injected hash reaches only the internal confirmation helper and adds no runtime feature/export. |
| Event/cursor matrix | Emit explicit/synthesized starts/ends in exact document order. Coalesce maximal adjacent `CharData` plus single/consecutive `Reference` productions into one ordinary text event; split on comment, CDATA, child, and end-tag boundaries, with each nonempty CDATA separate. Skip declaration/comments/outside-root S; retain current state until next; EOF idempotent. `XmlNext` is one semantic MIR operation returning `Option<xml.event>`: it carries the canonical enum id, while LLVM lowering owns the exact `0=None`, `1=Start`, `2=End`, `3=Text`, other=abort mapping as one checked switch. Generic compare/branch/`MakeEnum` nodes must not carry that identity separately. | Exact `<a>x&amp;y&#33;</a>` and `<a>&amp;&lt;</a>` goldens plus nested/empty/comment/CDATA/child/whitespace documents, repeated getters and EOF, and one-field cursor-state mutations. MIR owners mutate the result type and enum id. The LLVM/codegen owner distinguishes all four valid statuses, all three event ordinals, and the invalid default-abort edge, and proves two valid events cannot be swapped. |
| Views, values, and regions | Preserve the exact reader/current-state region on name views; prevent move/Drop/next while live; clone escapes. Attribute/text outputs decode and normalize exactly, allocate once, retain no reader region, and survive next/Drop. | EscapeCheck direct/imported/function-value/control/carrier matrix; raw pointer identity for views; owned result identity/allocation/Drop; entity and line-normalization Cartesian matrix. |
| HIR replay and validation | Add every new expression/type to depth, clone/replay, effects, ownership, region, traversal, finalization, cache/semantic projection, checked-HIR validation, and malformed-input fail-closed switches. No wildcard silently classifies a new form. | Variant sweep tripwire; one-field child/type/result/effect/mode/region/current-state mutation; replay identity and source-shape tests. |
| MIR and runtime selection | Preserve typed operation/result/event/region facts, add all eight keys and only select reachable rows, reject wrong operation/result/enum/provenance before LLVM, and keep whole/per-unit parity. All seven callable XML operations are semantic MIR rvalues that return their final source result; no raw runtime status or native out slot escapes into generic MIR control flow. Before resource selection or LLVM construction, one sealed producer preflight builds a `ValidatedProducerGraph` from the exact MIR tables. Its exhaustive, no-wildcard `Stmt`/`Rvalue` classification validates each intrinsic result, operand, slot and selected path, constructor, control input, callable, auxiliary result, and runtime out-slot producer; adding a MIR variant fails compilation until that classification is updated. XML preflight consumes only graph-issued inseparable `(exact selected type, presence, access class)` facts, never access combined with an independently trusted side-table type. Function arguments begin as `Owned` for `ByValue`, `Shared` for `Borrow`, `Exclusive` for `BorrowMut`, and unreadable for `Out`. A fresh allocating or authenticated runtime out-slot producer begins `Owned`; views retain their validated source access; a direct, indirect, or imported call result begins `Owned` only when its validated callable identity, return provenance, and required dynamic-cleanup companion jointly prove transferred ownership. Callable identity is producer-derived through `FnAddr`, `Closure`, `Use`, store/load, structural projection, and control joins. Every indirect call must resolve the callee's exact `Ty::Fn(id)`, match all copied parameter modes and types, return, borrow, region, and cleanup fields to `Program::fn_types[id]`, and reject raw/non-callable, mixed, missing, or forged producers before its facts can seed ownership or form an LLVM call type. Every admitted edge validates its complete type relation before propagating access: `Use` requires operand and result equality; store/load requires the operand or result to equal the resolved selected slot-path type; field, tuple, variant, option, and result construction/projection derives the selected child type from the canonical aggregate definition and validates every constructor arity and operand even though unrelated access facts are not merged; a control selection requires an authenticated `bool` condition and equal alternative/result types but excludes the condition from provenance; and a call validates its canonical parameter modes, every argument, return type, selected return path, and cleanup companion. No cast, reinterpretation, `raw`, or otherwise unrelated producer can establish a `string`, `xml.reader`, or callable fact. Producer state distinguishes `Present(access)`, `MaybeAbsent(access)`, proven `Absent`, `Invalid`, and unresolved. A constructor of another option/result/enum alternative yields `Absent`; joining `Absent` with one access yields `MaybeAbsent` carrying that access, and an all-absent selected path remains valid. Whole-value call validation therefore accepts an absent self-owned leaf and requires every possible present case to be `Owned`, while mixed access, unknown tags, missing nodes, and unresolved state reject. Provenance is structural per selected aggregate path: field/tuple/variant/option/result projections follow only their selected component, while `if`/`match`/loop joins merge only alternative producers of that selected value and never their condition or unrelated siblings. Producer validity is a total fixed point over both selected dependencies and validation-only dependencies: every condition, fresh-producer input, call argument, and unrelated constructor operand must converge to a valid typed producer, but validation-only edges never contribute access. Seeded cycles converge with their seed; missing or duplicate definitions, unseeded cycles, ill-typed nodes, and unresolved check-only nodes become `Invalid` without recursive descent or panic. `SubSlice` and every other producer capable of yielding or feeding `str`, `string`, `xml.reader`, a callable, or a structural carrier is explicitly classified by the exhaustive producer authority. `XmlParse` requires present `Owned`, `XmlNext` requires present `Owned` or `Exclusive`, immutable getters accept present `Owned`, `Shared`, or `Exclusive`, and readable integer indices additionally admit an exact typed constant; every borrowed-place descriptor remains noncanonical. This rejects a wrong-mode or foreign-pointer argument even after laundering through a forged value, slot, wrapper, projection, or call boundary. The semantic shape `XmlParse { input, error_enum, cleanup }` makes its `Result<xml.reader,error>` primary value and a distinct boolean cleanup value one atomic MIR definition, like the existing cleanup-returning calls. Preflight requires the cleanup id to be in range, `bool`, distinct from the primary id, absent from every other definition, and defined exactly once by that `XmlParse`; lowering attaches it to the Result, while codegen alone maps `0` to `(Ok(reader), true)` and `-1` to `(Error.Invalid, false)`. `XmlNext` carries the canonical event enum id and returns `Option<xml.event>`; the other operations return their exact final `str`, `string`, or bounded `i64` result. | A compile-time variant sweep owns exhaustive producer classification. Parameterized mutations cross every `Stmt`/`Rvalue` producer class that can feed a checked edge, `ByValue`/`Borrow`/`BorrowMut`/`Out`, same-layout `raw` and other wrong-typed arguments, fresh/runtime-out/direct/indirect/imported results, wrappers/projections/control paths, typed and forged `Use`/store/load/field edges, joins, constants, and every borrowed-place family in whole/per-unit preflight. Direct and indirect whole-value call owners pass `None`, `Err`, and non-owning enum variants, while present owned leaves pass and present shared/mixed leaves reject. Callable owners launder raw values through every admitted fn-value producer and mutate the `Ty::Fn(id)` plus each copied mode/type/return/borrow/region/cleanup field independently in whole/per-unit builds. Projection owners distinguish an owned reader from unrelated shared tuple/enum siblings and a shared-origin condition, including local and cleanup-returning call results, while producer-laundered or unresolved sibling/condition nodes reject without merging their access. `SubSlice`/trim/template/runtime-out-slot/call sources feed `StrClone` and `xml.parse` in both compilation modes. A long acyclic chain, seeded cycle, unseeded selected cycle, unseeded check-only cycle, missing node, and duplicate node own worklist termination and fail-closed behavior. Missing, duplicate, aliased, out-of-range, or wrong-typed parse cleanup ids, result types, cleanup attachment, and error/event enum definition/id mutations reject before LLVM. LLVM/codegen structural owners exclusively prove both status-to-result/cleanup pairings and the default abort; runtime key inventory/bijection, unused import/no-selection, and per-operation exact selection remain exact. |
| Interprocedural producer certification | Move the sealed graph builder to one reusable MIR-owned validator invoked before codegen and before interface publication. First form exact local call-graph SCCs. Each SCC is checked coinductively under provisional copies of its members' declared contracts: every internal call edge must match the exact target, argument products, return type, borrow/region roots, callable identity, and cleanup mode, and every actual `Return`/`ReturnWithCleanup` equation must satisfy that provisional contract through the ordinary producer graph. The contract is certified for the whole SCC only if every member succeeds. This admits a well-typed non-returning `fn f() -> string = f()` and mutual-recursion equivalent without manufacturing a value seed, while any raw/contradictory return branch, mismatched internal call, or invalid non-call producer rejects the whole SCC. This coinductive function-contract check is distinct from the intra-function value graph, where an unseeded SSA/slot/check cycle remains invalid. A `Ty::Fn` argument is a protected leaf: its provisional argument fact is conditional on every direct/indirect caller proving the exact callable producer, and `FnAddr`, lifted closure, wrapper, store/load, projection, join, and returned callable preserve that identity only through certified local/imported targets. A local direct-call result may seed facts only after its callee SCC is jointly certified. A bodyless imported result may do so only from a format-9 `ValidatedBody` certificate bound to that exact function record. Extern/runtime/raw calls never receive this certificate and remain intrinsic-specific or rejected. | Whole/per-unit owners mutate local return operands and cleanup pairs, direct/wrapped/returned callable producers, callable parameter products and identities, declaration/body disagreement, imported certificate tag/presence, and each call-graph edge. Positive owners cover direct/indirect wrappers, borrowed and self-owned results, returned callables, generic revalidation, self and mutual non-returning protected-result recursion, seeded recursion, and serialized producer/consumer parity. Raw/contradictory SCC return branches, signature/cleanup edge mismatches, and unseeded intra-function value cycles reject before resource selection. |
| Operand requirements and atomic seeds | Every validation dependency carries one exact product `OperandRequirement { read, write, exclusive, move_value, callable }`; `ShapeOnly` is the all-false product and is legal only for metadata that is neither evaluated nor dereferenced. Access facts provide capabilities as follows: Owned = read/write/exclusive/move, Shared = read, Exclusive = read/write/exclusive, and Out = write/exclusive but unreadable and uninitialized. A requirement succeeds only when every requested capability is present; `callable` is orthogonal and, when set, must name the one canonical certified function identity. The complete mode mapping is: ByValue Copy = read, ByValue Move = read+move, Borrow = read, BorrowMut = read+write+exclusive, and Out = write+exclusive on the exact canonical destination with no read. A callable leaf adds its identity requirement to that mode product rather than replacing it; structural carriers apply the product per selected leaf. Constants are readable. Conditions, lengths, indices, template holes, fresh-producer inputs, and other evaluated operands require read or move according to MIR semantics, never shape-only by convenience. Selected-path access still excludes validation-only dependencies, but their product result participates in total validity. A fresh, view, or runtime out-slot fact is published only by the same fully validated rvalue equation that proves exact result type, every operand and option, primary definition, output slot, and access relation. No preliminary scan of a discriminant or output-slot number may seed a fact. | Parameterized whole/per-unit mutations cross all four argument modes, Copy/Move/callable leaves, and each capability product for conditions, length/index operands, constructors, calls, fresh allocators, template pieces/arena, grouped views, and every runtime out-slot producer. Each result/operand/option/slot/type mutation rejects. Shared→BorrowMut, Out→BorrowMut, every Out read, and noncanonical destinations reject; Out is accepted only by the matching write-only destination product. A producer whose primary equation is absent, duplicate, rejected, or invalid cannot make its output slot readable. |
| Semantic producer inventory | The exhaustive `Stmt`/`Rvalue` match returns semantic equations, not a broad syntactic `Rejected` bucket. An `Irrelevant` classification is legal only when the actual result and every written slot are structurally proven unable to contain `str`, `string`, `xml.reader`, `Ty::Fn`, or a carrier of those leaves. Every current variant that can yield or feed such a leaf has an explicit result/dependency equation. In particular, `CloneIn` requires an exact same-shaped supported RegionPlain input/result—including `str` and `slice<u8>`—plus a readable `ArenaHandle`, retains the arena-rooted readable view provenance, and can feed `StrClone`; template equations validate every piece and arena; every view validates its source/index/resource relation; and each native out producer validates its complete primary/out equation. | A compile-time variant sweep plus a generated semantic inventory enumerates all current protected-leaf-capable result and out-slot variants. Positive whole/per-unit owners feed every valid `str`/`string`/callable carrier—including `CloneIn(...).clone()`—to an XML checked edge. Per-variant result, dependency, option, and out-slot mutations reject; an `Irrelevant` mutation to a protected actual type fails closed. |
| Existing container/view producer closure | The unconditional producer validator gives exact typed equations to every existing operation that can project or preserve a protected leaf. Dynamic AoS element/field loads, SoA field views, and subslices preserve only the selected source path while independently validating the complete base/index/range/nominal shape. A by-value structural carrier requires move authority only for selected leaves whose own type is Move; Copy view leaves require readable provenance even when a different sibling makes the enclosing carrier Move. | Valid non-XML owners cover dynamic AoS whole/field string projections, SoA string-column views, slice-of-string subslicing followed by indexing/forwarding, and a Move record containing both owned `string` and shared `str`. Per-operation base/result/nominal/field/index/path mutations and per-leaf Copy/Move authority mutations reject before LLVM in whole/per-unit builds. |
| LLVM/native ABI | Emit only the eight exact existing-shape declarations, private out-header handling, aggregate construction, owned-result cleanup, and reader destructor. Each semantic XML rvalue lowers its complete status contract atomically: parse maps only `0` to `Ok(reader)` with cleanup true and `-1` to `Error.Invalid` with cleanup false; next maps only `0..=3` to the fixed option/event table; name, attribute-name/value, and text accept only zero; attribute count accepts only `0..=256`; every other value aborts. No generic MIR comparison, branch, enum construction, result wrapper, or cleanup-bit producer participates in those mappings. Inspect address shapes without dereference, then apply provenance/access/exclusivity preconditions only to pointers that pass and would be accessed. For getters, complete pointer-shape/shell-field/internal-range/output-alias preflight failure is untouched; zeroing follows that preflight, and later state/index failures retain zero. No typed input access precedes all validation. No hand-written declaration bypass or shape attribute mutation. | Exact declaration/call IR goldens plus a codegen structural owner for every operation: parse distinguishes `0`, `-1`, and default abort including the exact Invalid ordinal and both cleanup polarities; next distinguishes `0..=3`, all event ordinals, and default abort; each zero-only getter distinguishes zero/default abort; count distinguishes both bounds and default abort. Native owners cover null/misalignment/noncanonical-empty/overflow/input-output-shell alias and malformed fields; rejected-pointer no-dereference/no-free; sentinel untouched versus canonical-zero output; key/symbol reverse lookup; base/export/collision parity; rt-LTO on/off. |
| Interface/cache/generics | Encode exact nominal event plus type leaves 72/48, parameter modes, mutability, effects, returned view regions, cleanup, and one `ProducerCertification` byte immediately after `return_cleanup` in each exported function record. Exact tag `0 = RevalidateGenericBody` is valid iff type parameters are nonempty and `generic_body` is present; the instantiated body becomes a local function and must pass the same MIR validator. Exact tag `1 = ValidatedBody` is valid iff type parameters are empty and `generic_body` is absent, and interface construction may emit it only after validating that exact local MIR body. Other tags and either presence mismatch reject. Imported non-generic functions carry `ValidatedBody` into MIR; it authenticates the record's exact parameter/return/borrow/region/cleanup facts and is consumed at every bodyless call boundary. The byte is part of interface surface/hash, format 9 invalidates format 8 before record parsing, and private body edits that preserve certification and surface remain interface-hash stable. A return root is admitted from a by-value parameter only when its type itself may borrow; an opaque/self-owned Move value whose only capability is dynamic cleanup or non-cleanup ownership may root a returned view only through `borrow`/`borrow mut`. Apply that rule recursively to direct, concrete-sum, and generic carriers. Cleanup capability alone is never external borrow provenance. Include used capability/runtime implementation in object/link identity. | Bidirectional semantic-to-byte and byte-to-semantic v9 goldens pin the certificate position and both tags; v8, unknown tag, generic/body-presence mismatch, truncation, and trailing bytes reject. Direct and concrete/generic carrier summaries cross every parameter mode, with forged by-value XML roots rejected and borrowed XML roots accepted; producer/consumer signatures and certificates; generic whole/per-unit view/Move parity; two-build determinism; surface/private edit-and-revert cache matrix. |
| Allocation and work bounds | Invalid positive-length parse: zero shell allocation and one input free. Canonical empty invalid: zero input allocation/free. Mechanical rejection: zero ownership/free. Valid parse: one shell, retained input, no event/tree/table allocation. `next`/view/count: zero allocation. Each nonempty owned getter: one allocation, exact when published; empty attribute value: zero. Fixed 256 scratch and bounded per-byte passes. | Allocation/finder counters including canonical-empty, rejected noncanonical-empty, positive-invalid and undecodable cases; deep/attribute boundary RSS/stack owner, long document event traversal work counters, repeated getter allocation, no timing benchmark. |
| Diagnostics and documents | Diagnose exact qualified spellings, bound/mutable receiver requirements, consuming input, wrong state/index, and unsupported XML profile. Keep specification/design/history/roadmap/runtime/HIR ledgers and Japanese mirror synchronized. | Diagnostic assertions, syntax-check public example, doc/mirror/link consistency, and source-of-truth diff owner. |

The reopened producer-closure cells are:

| Cell | Implementation closure | Owner evidence |
|---|---|---|
| Same-worklist callable dependencies | `CallIndirect` and `CallIndirectWithCleanup` add the exact callee node and callable/read requirement to the current analyzer worklist. Equation construction never starts a nested analyzer, so value/slot/capture/call cycles converge or reject under one total fixed point. | Whole/per-unit owners cover a closure capture whose slot is assigned from that closure's indirect result, with and without dynamic cleanup, and require bounded convergence. |
| Source-monotone reborrows | Canonical borrowed call operands first resolve their actual source state and then apply the destination mode product. No mode may manufacture read, write, exclusive, move, or callable authority. | Borrowed-call mutations cross actual Shared/Exclusive/Owned/Out sources against Borrow/BorrowMut/Out. Shared→BorrowMut, Out→BorrowMut, invalid→readable, and forged paths reject; Owned/Exclusive→BorrowMut and readable→Borrow pass. |
| Array-backed producer closure | `Index`, `IndexField`, `MakeSlice`, `ConstArray`, `StoreIndex`, `StoreElemField`, and `StoreConstArray` have exact array/element/path, readable-index, constant-element, and source-access equations, including static `str` sharing. | Fixed and static string arrays exercise direct element, field, and slice-view forwarding without importing XML. Malformed slot/element/result/index/count/type and constant-element mutations reject before LLVM. |
| Whole-result atomicity | `XmlParse` validates its input and unique cleanup companion for both the whole `Result` path and its `ResultOk` reader path. The whole equation proves readability without manufacturing reader ownership on the error alternative. | A `Result<xml.reader, Error>` identity wrapper accepts both parse outcomes in whole/per-unit builds; missing, aliased, or wrong-typed cleanup still rejects. |

The second producer-closure review reopens four coupled cells:

| Cell | Implementation closure | Owner evidence |
|---|---|---|
| Whole container and element paths | A fixed-array `MakeSlice` has both an exact whole-view equation and selected-element equations. A whole struct element assembled by `StoreElemField` validates every stored field equation and derives readability from its independent local inline storage. | A numeric fixed slice passed to a helper returning `str`, and a numeric struct-array element passed whole to such a helper, certify in whole/per-unit builds; path/result/field mutations reject. |
| Storage authority versus payload provenance | A canonical borrowed descriptor authenticates two facts: payload readability/callable identity from its selected producer path, and write/exclusive authority from its root storage. BorrowMut on a Copy carrier requires readable payload plus writable exclusive storage; BorrowMut on a Move carrier still requires the selected payload itself to be exclusive. Out requires only canonical writable exclusive storage. | Shared Copy payload copied into a fresh mutable local may be replaced through BorrowMut. The same carrier rooted in a shared parameter, and a shared Move payload copied into any local, reject. Owners cross local/ByValue/Borrow/BorrowMut/Out roots with Copy/Move carriers. |
| Physical inline-slot kind | `Index`, `IndexField`, `MakeSlice`, and their store equations admit only the exact inline fixed-array families that LLVM's slot GEP consumes: `Ty::Array` and `Ty::StructArray`. Slice, dynamic-array, box, builder, and task slots reject even when their semantic element type matches. | Each non-inline container is substituted into an otherwise valid indexing graph and must reject before LLVM; exact scalar and struct fixed arrays pass. |

The implementation is one capability boundary. The reader type, full-document validator, cursor,
views, Drop, HIR/MIR forms, and eight runtime rows form one strict producer-to-consumer chain; no
dormant subset leaves a useful stable consumer. It crosses more than three compiler layers and may
exceed roughly 1,000 hand-written lines. Splitting it would duplicate the Move/region/ABI proof or
publish an unusable handle, so the matrix is the lower-risk boundary.

### Design-review finding-to-fix ledger

The revised-diff reviews found that the first P1 correction still conflated pointer shape with
pointer safety and omitted canonical-empty ownership, then that the initial implementation split
three authenticated facts across permissive generic machinery. The post-redesign implementation
review then found that access and type were still authenticated separately and that aggregate
provenance was not structural. The next full implementation review found that presence, total
producer validity, callable identity, and the exhaustive producer inventory were still missing.
The following revised implementation still stopped the proof at function boundaries, separated
check-only access requirements from validity, published several output seeds before validating their
producer equations, and classified valid `CloneIn` and other semantic carriers as rejected.
The matrix is therefore reopened on the **raw ABI representation phase**, **interface
provenance**, **typed MIR producer relation**, **structural presence**, **callable identity**,
**interprocedural producer certification**, **operand requirements**, **producer/seed atomicity**,
**semantic producer inventory**, **total validity**, and **runtime-status/result identity** axes. The post-rebase review reopens the
same boundary on **same-worklist callable dependencies**, **array-backed producer closure**,
**source-monotone reborrows**, and **whole-result atomicity**: an indirect callee is a checked
dependency in its caller's existing fixed point rather than a nested analysis; every fixed/static
array value, view, element, element field, and store that can carry a protected leaf has an exact
typed equation; a borrow can only preserve or reduce its authenticated source capabilities; and an
atomic cleanup-returning result has a valid whole-value equation as well as selected payload
equations. Shape-only rejection, post-shape
caller preconditions, and ownership acceptance are distinct phases; cleanup capability is not
borrow provenance; XML MIR authenticates one typed producer fact per selected structural path;
and each semantic XML rvalue owns one final source result while LLVM lowering owns its complete
checked status map.

| Finding | Class-wide resolution | Closure evidence |
|---|---|---|
| P1: raw ABI pointer provenance, dereferenceability, exclusivity, alias ordering, and failure-output ownership were incomplete and internally inconsistent. | The public ledger, validation order, ABI ledger, and closure matrix now separate exact-compatible unsafe caller preconditions from mechanically detectable rejection. Parse and getters perform raw range/alias preflight before mutation or typed access; preflight failure leaves output untouched, while every later getter failure leaves canonical zero. Parse ownership transfers only after preflight. | Parse/LLVM matrix rows require the full alias product, malformed shell fields, untouched-versus-zero output, and allocation/publication counters; the Japanese mirror and runtime ABI ledger carry the same rule. |
| P2: ordinary `Text` segmentation across XML `Reference` productions was unspecified. | An ordinary event is the maximal adjacent `CharData`/`Reference` sequence; single and consecutive references coalesce, while comments, CDATA, child tags, and enclosing end tags split it. | Exact mixed and consecutive-reference goldens are named in the event/cursor matrix and mirrored in Japanese. |
| Revised P1: zero-length/non-null input could reach ownership acceptance, while null/alignment were both caller preconditions and promised mechanical rejections. | Empty input is exactly `{null,0}` with no allocation. Address-shape checks may reject exact malformed shapes without dereference; provenance/access preconditions begin only after those checks. `(nonnull,0)` is rejected before output mutation or ownership and is never freed. | Reopened Parse/LLVM rows enumerate the address-shape Cartesian product, rejected-pointer no-dereference/no-free evidence, and canonical-empty public-invalid release. Runtime ABI and Japanese mirror use the same phase split. |
| P2: byte confirmation after an attribute-name hash collision lacked a discriminating owner. | The collision rule remains hash candidate selection followed by byte equality. A test-only stored-hash injection reaches only the internal confirmation helper. | A white-box owner forces equal hashes for distinct valid names and requires acceptance, then uses equal bytes and requires duplicate rejection. |
| P3: the text owner incorrectly grouped non-ASCII with NUL rejection. | The owner now independently requires non-ASCII UTF-8 acceptance and preservation and NUL rejection. | Public ledger and Japanese mirror name both polarities. |
| P3: security summaries said every declaration was rejected despite the optional XML declaration. | Rejection is limited to DTD/entity/element/attribute-list/notation declarations; one conforming initial XML declaration remains accepted and skipped. | English/Japanese security prose and roadmap use the qualified set. |
| P2: getter rows and detailed order disagreed on whether malformed shell/internal-range failure left output untouched or zero. | Every complete mechanical preflight failure—pointer shape, shell field, internal range, or output alias—leaves output untouched. Only after preflight does a getter zero output; later state/index failure retains zero. This prevents an aliased output from corrupting shell/input before rejection. | Every public getter row, detailed validation order, runtime ABI ledger, Japanese mirror, and sentinel-output owner use the same two postconditions. |
| Implementation re-review P2: interface root validation treated dynamic cleanup as external borrow provenance and admitted forged roots from by-value `xml.reader` parameters. | Parameter mode and type capability are checked together. By-value roots require an intrinsically borrow-bearing type; opaque/self-owned Move leaves and their concrete/generic carriers require `borrow` or `borrow mut`, regardless of cleanup shape. | Direct and nested carrier summaries cross ByValue/Borrow/BorrowMut; malformed by-value XML roots reject while compiler-produced borrowed-root summaries round trip. |
| Implementation re-review P2: XML MIR operand checks trusted the declared type inside forged borrowed-place descriptors. | XML preflight rejects every borrowed-place family, but shape filtering is not the authority. A producer-derived lattice follows argument mode through canonical stores, loads, moves, and joins: parse requires owned consumable input, next requires owned or exclusive access, getters permit shared access, and `Out`, mixed, or unknown origins reject. | Every operation crosses all argument modes and raw/load/store/join forms in whole/per-unit validation; same-typed values derived from a forbidden origin reject as surely as a raw forged argument. |
| Implementation re-review P2: `XmlNext` status identity was split from generic comparisons, branches, and enum construction, allowing valid-typed Start/End swaps. | All seven callable XML operations become semantic MIR rvalues returning final source results. Parse, next, every getter, and count keep raw statuses and native out slots inside their LLVM lowering; generic MIR nodes cannot rewrite any status/result/abort graph. | MIR mutations own operands, result types, and error/event enum ids. Exact LLVM/codegen structural owners distinguish every documented valid status/result ordinal and every invalid default-abort edge; whole/per-unit output remains identical. |
| Redesign review P1: admitting a typed `Arg` still ignored parameter mode, and a forbidden borrowed origin could be laundered through a same-typed `Value`. | Canonical XML access is producer-derived. Initial argument modes define ownership/access, every admitted producer propagates it, and unknown or mixed joins reject. Operation-specific requirements distinguish consuming parse, mutating next, and immutable getters. | The provenance mutation matrix crosses `ByValue`/`Borrow`/`BorrowMut`/`Out` before and after stores, loads, and joins for every operation in both compilation modes. |
| Redesign review P2: atomizing only `XmlNext` left parse and getter/count status graphs editable through generic MIR. | The semantic boundary now covers every callable XML rvalue and returns only the final source-language result. LLVM lowering privately owns each exact runtime-status table and default abort. | Per-operation MIR graph assertions forbid generic status consumers; exact emitted-IR owners cover parse, next, zero-only getters, and bounded count. |
| Redesign review P2: the proposed MIR owner tried to mutate status constants and abort edges that no longer existed in MIR. | Evidence is split at the owning layer: MIR validation mutates operands, provenance, result types, and enum ids; LLVM/codegen inspection owns runtime constants, ordinals, and invalid edges. | The codegen owner independently distinguishes all valid cases and the default abort for every XML status contract. |
| Focused redesign re-review P1: the final parse Result and its dynamic cleanup bit were not one authenticated semantic result. | `XmlParse { input, error_enum, cleanup }` atomically defines the primary Result and one distinct bool cleanup id. Preflight proves range, type, uniqueness, single definition, and attachment; codegen alone maps `0` to `(Ok(reader), true)`, `-1` to `(Error.Invalid, false)`, and every other status to abort. | Whole/per-unit MIR owners mutate cleanup-id range, bool type, distinctness, single definition, and Result attachment only; exact emitted IR exclusively proves both status pairs and the default edge. |
| Focused redesign re-review P2: fresh and callable results had no provenance seeds, contradicting admitted function-result paths. | Fresh allocation is owned. Direct, indirect, and imported results derive access from validated signature, return provenance, and cleanup-transfer facts; wrapper/projection and control producers propagate that class without treating cleanup capability as borrow provenance. | Direct/imported/function-value and wrapper/control cases cross every access class, with unknown and mixed roots rejected. |
| Post-redesign implementation review P1: access propagation trusted forged value/slot type tables, so `raw` could pass through `Use` or store/load as `xml.reader`. | Access is never a standalone fact. Each admitted graph edge derives and validates the exact source/result type together with access before propagation; a mismatch terminates preflight before LLVM or a native call. | Whole/per-unit mutations launder same-layout `raw` and wrong aggregate components through every admitted value, store, load, field, wrapper, projection, and call edge and require `CodegenError`. |
| Post-redesign implementation review P2: whole-aggregate taint merged unrelated siblings and `Select` conditions, rejecting valid reader projections. | Provenance is recorded per selected structural path. Tuple/enum/option/result/field projection follows only the selected component; a control condition is type-checked but contributes no result provenance; only alternative producers of the same selected value are joined. | Positive tuple and multi-payload-sum carriers combine an owned reader with an unrelated shared sibling, and a shared-origin condition selects owned readers. The selected reader remains owned, while an owned/shared alternative join rejects as mixed. |
| Typed-provenance re-review P1: whole-value call validation treated inactive Option/Result/enum owned leaves as unresolved, rejecting valid non-owning alternatives. | Presence is distinct from validity and access. Proven inactive paths are valid `Absent`; a present/absent join retains a `MaybeAbsent(access)` obligation, and only possible present cases must satisfy the call mode. | Direct/indirect and whole/per-unit call owners pass `None`, `Err`, and non-owning enum variants while still rejecting a present shared or mixed self-owned leaf. |
| Typed-provenance re-review P1: indirect calls trusted copied signature fields and an arbitrary declared `Ty::Fn`, so forged callees or ABI facts could seed ownership and form the wrong LLVM call type. | The validated producer graph derives exact callable identity through every fn-value producer. An indirect call is admitted only when the producer resolves to one canonical `Ty::Fn(id)` and every copied field equals `Program::fn_types[id]`. | Whole/per-unit mutations cover raw/non-callable callee producers, fn-value stores/projections/joins, the type id, and each parameter mode/type, return, borrow, region, and cleanup field. |
| Typed-provenance re-review P1: validation-only dependencies propagated explicit invalidity but not unresolved nodes, allowing unseeded condition/input cycles and laundered unrelated siblings. | One total validity fixed point covers selected and validation-only edges. Unresolved is invalid after convergence; conditions, fresh inputs, call arguments, and every constructor operand require a valid typed producer, while their access remains excluded from a selected-path merge. | Unseeded check-only cycles and raw-laundered sibling/condition owners reject; corresponding valid shared siblings and conditions remain accepted. |
| Typed-provenance re-review P1: producer coverage omitted `SubSlice`, rejecting a valid substring clone passed to `xml.parse`. | One exhaustive no-wildcard producer authority classifies every MIR variant and supplies its exact result/dependency relation or an explicit irrelevant class. New variants cannot compile until classified. | A compile-time sweep plus whole/per-unit substring, trim, template, runtime-out-slot, and call-result XML inputs close both coverage and valid-source acceptance. |
| Typed-provenance re-review P2: the documented HTTP integration cloned `slice<u8>` directly even though only `str`/`string` supports that copy. | HTTP body integration first calls `as_str()?` for explicit UTF-8 validation, then clones the validated `str` into the owned parse input. | The English/Japanese example is identical and a syntax owner checks the complete `http.parse` → `body` → `as_str()?` → `clone` → `xml.parse` sequence. |
| Producer-graph implementation review P1: function parameters and results re-trusted declaration types, so a raw callable or self-owned value could be laundered across a local or imported function boundary. | One MIR-owned interprocedural validator jointly certifies each local call-graph SCC under provisional exact contracts, checks every actual return and call edge, and keeps that coinductive contract proof distinct from intra-function value provenance. A non-generic interface record carries exact `ValidatedBody=1` only after producer validation; a generic record carries `RevalidateGenericBody=0` and is validated after instantiation. Calls consume a certified local/imported target, never a declaration alone. | Whole/per-unit direct, indirect, wrapper, returned-callable, self-owned return, borrowed-root return, cleanup, self/mutual non-returning recursion, raw/contradictory SCC branch, certificate codec, and producer/consumer mutation owners close both call directions. |
| Producer-graph implementation review P1: validation-only edges checked type/presence but silently treated `Out` as readable. | Every dependency states a product of read/write/exclusive/move and certified-callable requirements. The exact mode × Copy/Move/callable map makes `Out` an unreadable write-only destination and `BorrowMut` readable+writeable+exclusive; a readable fact can be published only through a successfully validated producer equation. | Product owners mutate conditions, lengths, fresh inputs, captures, calls, and runtime operands in whole/per-unit builds; Shared→BorrowMut, Out→BorrowMut, and every Out read reject. |
| Producer-graph implementation review P1: template, grouped view, and runtime out-slot facts were seeded independently of complete producer validation. | Result and out-slot facts are outputs of one atomic semantic rvalue equation containing exact result, all inputs/options, primary definition, slot, and access relation. There is no discriminant-only producer scan. | Every affected rvalue receives independent result/operand/option/slot mutations; an invalid or absent primary equation never seeds its slot. |
| Producer-graph implementation review P1: the syntactic rejected bucket contained valid `CloneIn` and could omit other protected carriers. | Classification is by actual result/out-slot semantics. Protected-leaf-capable variants require explicit equations; `Irrelevant` is structurally guarded. `CloneIn` validates same-shaped input, arena handle, and arena-rooted readable result so a following clone yields owned parse input. | Compile-time and generated semantic inventories plus positive whole/per-unit owners cover every current protected carrier and `CloneIn(...).clone()`; guarded irrelevant and per-field mutations fail closed. |
| Interprocedural-plan review P1: disjoint readable/writable requirements could not express initialized exclusive `BorrowMut`, and callable identity replaced rather than composed with Move authority. | Requirements are a product of read/write/exclusive/move/callable capabilities. The complete mode × Copy/Move/callable mapping is normative and structural carriers apply it per selected leaf. | Shared→BorrowMut, Out→BorrowMut, Out-read, noncanonical destination, and by-value callable Move mutations reject in both compilation modes. |
| Interprocedural-plan review P1: rejecting every unseeded call/return SCC would reject legal non-returning recursion. | Local function contracts are checked coinductively per exact call-graph SCC. Provisional contracts validate internal edges and actual return equations without inventing an intra-function producer seed; only the latter graph retains least-founded unseeded-cycle rejection. | Self and mutual non-returning protected-result recursion pass; raw/contradictory return branches and exact edge-field mutations reject the whole SCC. |
| Interprocedural-plan review P3: the English and Japanese matrix grouped the three reopened axes in different positions. | Both matrices place interprocedural certification, operand/seed requirements, and semantic inventory directly after MIR/runtime selection and before LLVM/interface rows. | Author-side ordered-row comparison. |
| Post-rebase review P1: indirect callee validation started a fresh analyzer while building an equation, so a capture/slot/call cycle could recurse without bound outside the fixed point. | Callee identity and readability are validation-only dependencies in the caller's existing analyzer. No equation constructor invokes another producer analysis. | Direct and cleanup-returning indirect-call owners form a capture/slot/result cycle and require deterministic convergence or rejection without recursive descent. |
| Post-rebase review P1: fixed/static array producers were classified irrelevant even when their element or view carried `str`, rejecting ordinary non-XML programs. | Array views, constants, element loads, element-field loads, and indexed, element-field, and pooled-constant stores receive exact typed equations and propagate only their selected element path. | Positive fixed/static string-array forwarding runs without `std.xml`; per-variant type, path, index, count, and constant-element mutations reject before LLVM. |
| Post-rebase review P1: canonical borrowed call operands replaced their source access with the destination mode, allowing Shared or invalid state to become Exclusive. | Reborrow validation is source-monotone: authenticate the descriptor and actual source state first, then test the complete destination mode requirement without upgrading the state. | Shared→BorrowMut, Out→BorrowMut, invalid→any readable mode, and forged paths reject; Owned/Exclusive→BorrowMut and readable sources→Borrow pass. |
| Post-rebase review P2: `XmlParse` had only a selected `ResultOk` equation, so a valid whole `Result<xml.reader, Error>` argument failed an identity wrapper. | The atomic parse equation validates input/result/cleanup once and publishes a readable whole result; the selected Ok path additionally carries owned reader provenance. | Whole/per-unit identity wrappers accept both parse outcomes while cleanup range/type/distinctness/definition mutations still reject. |

| Producer-closure re-review P1: `MakeSlice` rejected an empty selection path, so an unprotected numeric slice argument could invalidate a helper whose result was protected. | A fixed-array view has a separately validated whole-view equation; selected element provenance remains path-specific. | A numeric fixed array passed as `slice<i64>` to a function returning `str` certifies, while a forged length or slot kind rejects. |
| Producer-closure re-review P1: one access state conflated a local Copy binding's write authority with the borrowed provenance of a view stored inside it. | Borrowed descriptors authenticate storage authority and selected payload provenance separately. Copy BorrowMut composes storage write/exclusive with payload read; Move BorrowMut requires payload exclusivity. | Fresh-local/shared-payload, shared-root, Move-root, Borrow, BorrowMut, and Out cases form one parameterized owner product. |
| Producer-closure re-review P2: a whole struct-array element had no equation when construction used only `StoreElemField` records. | The whole element validates all contributing field stores and derives readability from the exact local inline array slot; selected field paths continue to follow only their field producer. | Numeric-only whole elements passed to protected-result helpers certify; malformed field paths/types reject. |
| Producer-closure re-review P2: semantic element selection admitted slice/dynamic/box slots to `Index`, although LLVM performs an inline-array slot GEP. | One exact physical-slot predicate is shared by index/view/store equations and accepts only `Ty::Array`/`Ty::StructArray`. | Mutation owners substitute every other element-bearing slot family and require pre-LLVM rejection. |

The full post-redesign review reopens the existing-producer closure as one axis:

| Cell | Implementation closure | Owner evidence |
|---|---|---|
| Dynamic container projection | `SoaColumn`, `IndexFieldPtr`, `IndexPtr`, and every sibling dynamic container operation capable of carrying a protected leaf have exact result/base/nominal/field/index equations. A selected field or element path maps to only the corresponding base path; unrelated fields remain validation-only. | Non-XML dynamic AoS and SoA programs return and forward string-bearing fields and whole elements. Mutating the base/result/struct id/field/index or selected path rejects before LLVM in whole/per-unit builds. |
| Subslice selected-path preservation | `SubSlice` validates its whole relation once and maps an empty path to the whole base while mapping `Element` and deeper selected paths to the same base element path. Range operands remain readable validation-only dependencies. | `slice<str>` subslice followed by element indexing and slice forwarding passes; forged result/element/base/range/path records reject. |
| Leaf-local transfer authority | By-value mode derives `move_value` from the selected leaf type, not from an enclosing carrier that may be Move because of a different sibling. Container movement and cleanup remain independently validated by ordinary MIR ownership. | A Move struct containing owned `string` plus a shared `str` passes by value; a shared owned-string leaf and forged Copy/Move leaf classifications reject. |

| Post-redesign full review P1: dynamic AoS/SoA string-bearing projections remained in `Irrelevant`, so unconditional validation rejected valid non-XML producers. | The semantic inventory owns exact equations for every protected-capable dynamic projection and audits its sibling class rather than enumerating only the reported variants. | Dynamic AoS field/whole-element and SoA string-column positive owners plus per-field mutations run in whole/per-unit mode. |
| Post-redesign full review P2: `SubSlice` admitted only the whole result path and rejected a selected string-element path. | Subslice path transfer preserves the exact selected element/deeper path and excludes range operands from provenance. | Subsliced `slice<str>` indexing and forwarding pass; path/type/range mutations reject. |
| Post-redesign full review P2: by-value leaf checks inherited Move authority from the enclosing carrier. | Transfer authority is computed per selected type; only a Move leaf requires ownership, while Copy views require readability. | Mixed Move/Copy carrier owners distinguish an owned string sibling from a shared string-view sibling. |
| Existing-producer repair review P2: `MakeDynArray` assumed scalar/AoS layout and omitted column-major allocation and stores. | A SoA result binds the exact `SoaAlloc` nominal identity and length; selected fields follow matching typed `StoreColumn` writes. Allocation authority remains separate from stored string provenance. | Numeric and string-bearing `to_soa` consumers pass in whole/per-unit builds; allocation/store nominal mutations reject. |
| Existing-producer repair review P2: buffer elements produced by runtime column aggregation had no explicit pointer-store equation. | Numeric and string-key column aggregators contribute typed buffer writes alongside `PtrStore`; key views follow only the source key column, while numeric aggregate outputs carry no borrowed payload. | Numeric grouped results feeding a string-producing helper and grouped string-key cloning pass; forged runtime output identity/type rejects. |

| DB owner sweep: empty fixed-array views were treated as unseeded element graphs. | An exact zero-length `MakeSlice` has no payload producer; its readable empty-view seed is conditional on the physical slot type and exact zero length. Nonempty views still require their element producers. | Empty string-bearing arguments certify; changing the view length from zero to one rejects. Dynamic DB execution owns the source-reachable empty enum-slice case. |
| DB owner sweep: generated column-batch row/SoA views were classified irrelevant despite string-bearing results. | `ColumnBatchRow` and `ColumnBatchSoa` validate exact result, batch resource/row identity, payload, owner, and index operands, then expose shared reader-owned fields. Existing static callback validation retains the full producer-owned callback contract. | `pkg_db_q1::generated_runtime_data_is_producer_owned`, existing column-batch mutation owners, and the provisioned fourteen-suite DB gate. |

| DB owner sweep: a returned dependent Move resource inherited shared access from its retained parent region. | A certified Move return owns its shell; its region dependency still constrains lifetime but does not remove transfer/exclusive-borrow authority. Selected Copy view leaves continue to follow input roots. String/XML cleanup-bit checks remain unchanged. | `resource_ownership::returned_dependent_resource_retains_its_own_mutable_authority` covers whole/per-unit return then BorrowMut; existing parent move/mutable-borrow negatives preserve lifetime exclusion. |

| Native view callback closure | The existing checked native view bridges retain their closed `RawPointerLoad` offset/signature relation: batch row at 40 and batch SoA at 48 with the same-plan aborting guard; current row at 48 through the same rows resource; descriptor row at 88 and QueryMeta at 96 through a validated Query descriptor. Exact modes, result, resource/row identity, borrow/region roots, cleanup, and argument types are checked. These unsafe ABI bridges seed only shared Copy views, never owned strings, XML readers, or callables, and receive no body certificate. | Whole/per-unit DB batch/current-row/metadata owners plus `native_view_callbacks_preserve_only_the_closed_shared_result_contract` exercise row/SoA siblings and offset, guard, root, mode, callee, and nominal mutations. |
| Publication versus emission stage | Interface publication validates typed producer graphs, including callable producers and copied call facts, without generating final callback/parallel-kernel ABI identities. Full callable/native preflight still runs before emission. This preserves consumer-owned diagnostic precedence for imported callback bodies and avoids repeating final ABI construction while publishing dependency summaries. | Existing imported callback signature and transitive parallel-transfer owners retain their original source diagnostics; callback LLVM, per-unit linking, runtime owners, and producer-graph mutation owners remain gates. |

### Native callback identity and observation closure

The native-view repair is reopened on the callback-identity/observation axis.
Offset and slot identity alone are not proof of either an exact return ABI or
the value observed after a guard. The boundary remains the existing closed
native bridges, with shared Copy results and caller-owned unsafe preconditions;
it does not admit arbitrary raw calls or add another producer certificate.

| Bridge / axis | Required proof before shared provenance | Owner |
|---|---|---|
| Descriptor decoder (88) | The complete length-delimited Query nominal identifies the exact result Row; a suffix or an arbitrary string-bearing struct is insufficient. | Native callback mutation owner: distinct result nominal, malformed descriptor argument encoding, and whole/per-unit positive decoder. |
| QueryMeta (96) | `QueryMetaTypes::resolve` is shared by the thunk producer and MIR consumer: one unique package nominal, all 24 exact fields, enum tags, and layout own the return ABI. | `native_metadata_views_use_the_producers_exact_layout_authority` mutates nominal, duplicate identity, field type/name/count, enum order, alignment, and descriptor shape; existing metadata DB owners. |
| Batch row (40), batch SoA (48) | The guard's plan observation occurs in the predecessor before the guard; the plan reload and callback pointer load occur in the success block before the call. No intervening plan store may change either observation. The false edge aborts. | One parameterized row/SoA owner moves either load before the guard, changes the observed slot between load and guard, and changes it between guard and call. |
| Current row (48) | Callback resource extraction and the borrowed result root observe the same rows resource without an intervening slot replacement. | Native callback owner: resource nominal and replacement between observations. |
| Transfer / publication | Shared results cannot acquire Move/exclusive authority through return, field projection, or copied call facts; publication and emission retain the same producer rejection. | Existing producer graph owners, native mutation owner, and provisioned DB gate. |
| Borrowed parameter entry storage | Borrow/BorrowMut parameter slots alias initialized caller storage even without a synthetic prologue Store. The seed preserves the declared authority and still validates all subsequent stores. ByValue/Out slots receive no implicit readable seed. | `borrowed_parameter_slots_have_entry_storage_without_a_prologue_store` covers both modes and malformed replacements; generated DB text/byte binders exercise the actual no-prologue producer. |

The two P1 findings on the native-view candidate are closed against this full
bridge/observation product, not by checking only the reported offset and call.

### Reader action and discriminator closure

The full review reopens the reader-action/discriminator axis. A reader receiver
is a live owner observation until all eager getter operands have completed,
not merely a handle checked before evaluating the index. Reuse the existing
storage-generation/value-snapshot machinery: reserve owner roots, validate at
the action, then retire only consumed input observations. A borrowed result
keeps its own completion observation; an owned/scalar result does not retain
the getter's reader input. The exact receiver of `next` is exempt only from
its own successful transition and must not forward that stale observation.

Independent boundary inspection additionally found that a reader field beside
an array can inherit the array's fallback roots, leaving persistent name views
unprotected. `XmlReader` has an explicit `OwnedOpaque` leaf in the existing
projected storage-generation directory. Its content is empty; its release owner
owns the reader shell/input, not an array allocation. Existing
struct/tuple/Option/Result/enum path formation, parameter seeding, construction,
move transfer, return/break, replacement, and Drop must carry that leaf. Borrowed
parameters retain caller provenance and acquire no local release owner.

Reuse the exact-place reservation machinery for the pending receiver action.
`next` and mutable-call effects share the projected replacement transition:
rename current/prior identities through all snapshots, invalidate the old
`Observation` roots on the current control edge, and install a fresh observation
header at the same exact place. Advancement does not end the directory's release
ownership; it preserves the release owner, caller origin, and sibling headers.
Do not substitute a whole-local root or add a second cursor identity map.
Ordinary, eager-worklist, and transparent-spine completion share one
receiver-input retirement operation
after publishing result facts. The source owner must distinguish consumed input
snapshots from a new borrowed-result snapshot and from another pending getter's
snapshot of the same reader. This changes internal safety machinery only; the
public ownership/region contract and interface record shape remain unchanged.

The independent plan review requires observation identity to be separate from
release ownership: borrowed leaves carry a projection- and generation-qualified
`Observation` root in the shared directory, preserve caller origin across renames
and joins, and keep empty release sets. Advancing invalidates precisely the old
observation; it must neither mint a local release nor broadly invalidate sibling
headers. Directory reachability includes scalar observation roots and
both control-value edges' non-storage facts. Renaming covers these roots; return
(including early return) and mutable-retention summaries project caller roots
while metadata remains available. An advancing helper records mutation even when
it retains caller provenance, unlike a no-op exclusive helper.

At a control join, a generation retained only by a scalar observation supplies
caller-origin metadata, not a live owner header. Its edge-local invalidity remains
in observer facts; its directory record must not carry a sticky release-ended bit
or release set into a peer edge's live owner. This keeps old views invalid while
allowing a fresh view after an optional replacement or advancement. Collection
header/release semantics are unchanged.

Receiver syntax stays bound-local. Existing tuple/tagged transport owners extract
a bound reader before a method call. Mixed reader/array carriers are exercised by
shared `name(holder.first)` calls, whole-holder consumption, and advancement of a
separate peer reader. Projected method syntax, partial-reader-field `BorrowMut`,
and reader-field replacement remain rejected by existing sema; this closure does
not claim source coverage for field advancement or fixed-reader-array transport.
Borrowed helpers advance repeatedly and return fresh names; old observations
invalidate while the current reader and owned getter results remain usable.

| Axis | Closure / owner |
|---|---|
| Reader selection | `xml_reader_actions_reserve_exact_observations_through_eager_indices` covers local and borrowed reader observations plus a shared reader-field argument beside another reader and a collection header: whole-holder consumption invalidates its name, while advancing a separate peer does not. Existing tuple/tagged transport owners retain their admitted bound-reader extraction paths. |
| Index action | The action owner parameterizes both indexed getters over consumption, local replacement, advancement, and direct/indirect consuming calls, and covers an early-return index. Invalidating indices reject before execution; a divergent index emits no getter action. It also distinguishes no-op exclusive helpers, repeated advancing helpers, old-view rejection, fresh-view acceptance, and branch/loop joins. |
| Result and interface observation | `xml_advanced_borrowed_readers_keep_interface_roots_and_owned_getter_results` executes repeated imported advancing helpers in whole/per-unit builds, observes the exact fresh names, and uses an owned attribute value after later advances. The action owner separately checks old borrowed names and owned getter independence. |
| Producer inventory | One exhaustive rvalue equation match replaces the parallel Graph classifier and wildcard fallback. It owns implemented equations and the explicit non-protected result arm, so adding an uncovered rvalue is a compile-time failure rather than a classified Graph variant with no equation. |
| Guarded absence | Option, Result, and enum extractions distinguish an inactive discriminator edge from an unguarded absent payload. Prove the matching discriminator on every entry path using the same SSA operand, including default enum arms formed by excluded alternatives. A guarded `Absent` stays absent; a guarded `MaybeAbsent(access)` refines to `Present(access)`, without inventing access for an inactive payload. Malformed equations still reject. Source and malformed-MIR owners cover `else`, `match`, joins, and both active and absent states. |
| Existing scalar/view siblings | `XmlNext` validates its reader, exact event enum, and complete option/payload paths. Checked arithmetic accepts whole option and payload, preserving exact operand checks. Codec name and each column-kind operation have exact shared-view/result equations. Whole/per-unit source owners and result/base/index/kind mutations close these cells. |

## Deferred surface

The first capability deliberately omits streaming from `io.reader`, incremental/fallible `next`,
caller-buffer text decode, raw spans/source locations, subtree skipping, DOM/tree construction,
XPath/CSS selection, namespace expansion, namespace validation, DTD/schema validation, all custom or
external entities, XInclude, processing-instruction delivery, comment events, canonicalization,
mutation, writing, and serialization. A concrete consumer and a new ledger are required before any
of these become work. S3 and Azure Blob need only the accepted forward event stream; their HTTP
status/body bounds and service-specific field semantics remain package-owned.
