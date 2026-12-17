# Snapshot format

A snapshot contains an explicit little-endian encoding of Emplace JS state. All
offsets below are byte offsets. Reserved bytes must be zero.

## Header

| Offset | Width | Meaning |
| ---: | ---: | --- |
| 0 | 8 | Magic bytes `45 4d 50 4c 4a 53 00 00` |
| 8 | 4 | Format version, currently 293 |
| 12 | 4 | Number of slots in the image |

The header is followed by exactly the stated number of 64-byte slots. A slot
reference is an unsigned 32-bit, one-based index into the image. Index zero
means no reference. The root occupies slot 1.

## Slots

| Offset | Width | Meaning |
| ---: | ---: | --- |
| 0 | 1 | Slot kind, or 0 for an empty slot |
| 1 | 1 | Reserved |
| 2 | 1 | Root flag, 0 or 1 |
| 3 | 5 | Reserved |
| 8 | 20 | Five 32-bit slot references |
| 28 | 36 | Kind-specific payload |

Empty slots contain 64 zero bytes. The table below gives the meaning of the
used references and payload bytes for each kind. Payload offsets start at 28.
All payload integers are unsigned unless otherwise specified.

| Kind | Name | References in order | Payload |
| ---: | --- | --- | --- |
| 1 | Root | Snapshot registration list, entry evaluation, native names, module graph, pending host completions | Two 64-bit xoroshiro128++ state words at 0 and 8, 64-bit host completion counter at 16 |
| 2 | Host handle | Object | 64-bit handle serial |
| 3 | Snapshot registration | Object, next registration | 64-bit snapshot key |
| 4 | Object | First own property, optional boxed string, symbol or BigInt, explicit prototype, optional iterator cursor, generator context or async generator state, optional Date backing, DataView backing, keyed collection backing, collection iterator cursor, wrapped iterator protocol, or helper state | Null prototype flag at 0, boxed value type at 1 (4 for BigInt), arguments object flag at 2, iterator mode at 3 (5 for a generator, 6 for an async generator), iterator callback running at 4, optional scalar value at 7, pending namespace properties at 30 (Math 1, JSON 2, Reflect 3), non-extensible flag at 31 |
| 5 | Weak edge | Target (weak), explicit prototype, first own property | Null prototype flag at 0, non-extensible flag at 31 |
| 6 | Source | Next source chunk | Byte count at 0, UTF-8 bytes from 1 |
| 7 | Lexer | Input cursor, first token, last token, token start cursor, first significant decimal digit cursor or identifier text builder | Lexer state. Identifier modes retain a builder when an escaped name or a raw astral code point needs normalization. Byte 35 marks a private identifier in progress. RegExp literal modes 22 through 26 scan the body, character class, escapes, and flags. While scanning flags the last reference and byte 16 locate the flag span, with the body byte length at 12. |
| 8 | Token | Next token, source cursor, matching closing delimiter if known, enclosing unmatched delimiter for an opener, current unmatched delimiter on the latest lexer token | Token state. Byte 3 records whether the identifier contains a Unicode escape. The cursor and length point to the decoded WTF-8 name when needed. A private identifier includes its leading `#`. Byte 12 records the lexical context for slash disambiguation. A RegExp literal uses its third reference and byte 13 for the flags span and stores the pattern byte length at 24. A decoded module name has no next token and its source cursor points into the decoded WTF-8 name or at the opening quote for an empty name. |
| 9 | Compiler | Current token, first instruction, last instruction, top task, compiler context | 32-bit function, finally, loop, and switch nesting depths at 0, 4, 8, and 20, function context flags at 15, static block return restriction at 16 |
| 10 | Compiler task | Next task and task-specific references | Task state. Label handling stores a name comparison, target instruction, label token, and enclosing task cursor in the second through fifth references. Object literal tasks record seen and current non-computed `__proto__` forms in byte 3. An iteration target stores its next and handler instructions, then the target-expression head token and body-start token in the second through fifth references. |
| 11 | Instruction | Next instruction, opcode-specific target, lexical code owner or export aliases, persistent module environment, compiler block metadata or cached import.meta object | Opcode at 0, value or call metadata, generator function entry flag for `OpenScope` at 1, function context flags for `Call` at 2, private key flag for `GetIndex` at 3, dynamic function arity for `OpenScope` at 20, proxy class-element resume flag for `ClassElementResult` at 1 with the saved operand stack in the third reference |
| 12 | Evaluation | Code instance, active phase, operand stack, JavaScript activation, native frame or completion operand | Phase at 0, memory recovery phase at 1, async job flag at 2, exception or await state at 3, error offset at 4 or thrown value, dependency task slot at 16, pending dependency and completion flags at 20 and 21, dependency revision at 24 |
| 13 | Operand | Next operand, referenced value, optional method receiver | Value or callable. Built-in callable codes are 16-bit identifiers with their low byte at 1 and high byte at 4. Byte 2 marks direct eval and byte 3 holds an optional subtype. |
| 14 | Global name | Next name, name source, optional object | Global binding state |
| 15 | Native frame | Argument list, candidate name or reserved host completion, source or argument cursor, candidate cursor or script receiver operand or lexical receiver, reserved result operand | Native frame state |
| 16 | Code instance | Full source, entry instruction, last dynamic import subscriber in a circular queue, first import, last import | Identity-present flag at 0, JSON source flag at 1, 64-bit module identity at 8 |
| 17 | JavaScript activation | Previous activation, async receiver operand, lexical receiver or async generator state, saved operand stack or async method home object, saved instruction, suspended native frame or async arguments, lexical environment or promise under construction | Activation type at 0, with root (0), function call (1), promise callback (2), async function entry (3), resumed generator (4), and resumed async generator (5). The native frame of a resumed generator retains its generator receiver. |
| 18 | Module graph | Active task, first parked task, identity cache, load queues, last parked task | 64-bit request ID counter at 0, 32-bit parked and checked counts at 8 and 12, memory recovery phase at 16, 64-bit evaluation revision at 24 |
| 19 | Cached module | Next module, evaluation | 64-bit module identity at 0 |
| 20 | Parent module frame | Previous parent frame, parent evaluation | |
| 21 | Import | Next static import or dynamic thenable lookup, decoded specifier string or attribute list, resolved evaluation, referring code, import names or dynamic promise | Import state at 0, unsupported attribute rejection flag at 1, evaluation back edge at 25, star re-export at 26 |
| 22 | Load queues | First pending node, last pending node, first ready node, last ready node | |
| 23 | Load node | Next node, import | |
| 24 | Promise | Settled value reference, first pending reaction, last pending reaction, first own property, custom prototype | State at 0, rejection phase at 1, encoded value or error payload, high byte of a settled built-in function identifier at 24, custom prototype flag at 25, non-extensible flag at 31 |
| 25 | Module task | Current evaluation, static dependency stack or suspended caller, initiating dynamic import, promise reaction, async result promise or async generator state, next parked task, kept-object list | Task type at 0, with evaluation (0), cleanup (1), promise reaction (2), async function or generator (3), and detached module evaluation (4) |
| 26 | Host completion | Next completion, pending promise | 64-bit completion ID at 0 |
| 27 | Compiler context | Code instance, current lexical scope instruction, pending constructor body tokens, scope being checked for a declaration, optional private name compilation state | Compilation mode at 0 |
| 28 | Declaration | Next declaration, name source cursor, import or hoisted function entry, remote name source cursor or hoisted function name text, linked import binding or parameter declaration copied into a body variable | Declaration state, variable declaration flag at 24, rest parameter flag at 25, implicit arguments binding flag at 26, destructured parameter binding flag at 27, private name binding kind at 28 (1 for a binding and 2 for the second half of a paired accessor), accessor kind with static flag at 29 |
| 29 | Lexical environment | Parent environment, first binding | |
| 30 | Binding | Next binding, declaration, referenced value or remaining arguments, optional arguments object under construction | Value payload and initialized flag at 32. A pending arguments binding stores the number of copied arguments at 8. |
| 31 | Scope setup | Next declaration or binding, environment or initializing declaration, argument list or next enclosing environment, argument or parameter binding cursor, partial rest array | Operation at 0, with scope opening (0), binding initialization (1), and per-iteration cloning (2), followed by parameter lookup state |
| 32 | JavaScript function | Entry instruction, captured environment, optional generated code owner, first own property, captured arrow receiver, method home object, constructor or generator prototype operand, generator method record, or class heritage | Async, arrow, method, and class flags at 0 through 3, shared function prototype flag at 4, read-only prototype flag at 5, generator flag at 6, non-extensible flag at 31 |
| 33 | Import name | Next import name, declaration | |
| 34 | Explicit export lookup | Candidate binding or alias, original name source, two comparison cursors | Lookup state |
| 35 | Own property | Next property in insertion order, name source or symbol, referenced value or accessor, last property on the first entry | Value payload, 32-bit name length at 24, chunk offset at 28, disabled writable, enumerable, and configurable flags at 29, accessor flag at 30, symbol-key flag at 31, canonical array index or maximum 32-bit value at 32 |
| 36 | Property lookup | Candidate property or array item, two comparison cursors, object whose prototype is next to search, previous named property | Phase at 0, comparison offsets at 1 and 2, 32-bit remaining length at 4 |
| 37 | String | First text chunk | 32-bit UTF-16 unit count at 0 and encoded byte count at 4 |
| 38 | String builder | Input cursor, output string, last output chunk, right operand for concatenation | String builder state. Concatenation copies the remaining left operand by chunk and shares the right operand's source chain. |
| 39 | String comparison | Left and right input cursors | Chunk offsets at 0 and 1, length ordering at 2, 32-bit remaining common prefix length at 4 |
| 40 | Generated code | Active lexer, token, compiler or first parameter source chunk, code owner, captured scope or last parameter source chunk, first directive token or next chunk of converted argument text, remaining argument or first parameter token | Phase at 0, generation mode at 1, converted argument flag at 2, function context flags for direct eval at 3, dynamic function kind at 4 with ordinary (0), generator (1), async (2), and async generator (3) |
| 41 | Date time backing | | IEEE 754 binary64 milliseconds at 0 |
| 42 | Kept object | Next kept object, strong reference to kept object | |
| 43 | Finalization registry | Cleanup callback operand, first registration link, owning code instance, explicit prototype, first own property | Null prototype flag at 0, non-extensible flag at 31 |
| 44 | Finalization registration | Weak target or next queued registration, weak unregister token, registration link, owning registry, held operand | Registration state at 0 |
| 45 | Registration link | Previous link, next link, registration | |
| 46 | Cleanup queue | First queued registration, last queued registration | |
| 47 | ArrayBuffer | First buffer page, last buffer page, first own property, optional custom prototype | 32-bit byte length at 0, committed page count at 4, maximum byte length at 8, resizable flag at 12, detached flag at 13, custom-prototype flag at 14, non-extensible flag at 31 |
| 48 | Buffer page | Next and previous buffer pages | 32 bytes at 0 |
| 49 | Typed array | Backing buffer, optional own properties, optional prototype | 32-bit fixed element count and byte offset at 0 and 4, element kind at 8 (11 for BigInt64Array, 12 for BigUint64Array), length-tracking flag at 9, null prototype flag at 10, extensibility flag at 31 |
| 50 | Buffer builder | Partially allocated buffer, optional typed array instance prototype | 32-bit remaining page count at 0, optional view element kind at 8 |
| 51 | Buffer access | Current page until completion | While active, 32-bit remaining page count and in-page byte offset at 0 and 4, element kind at 8 (0 for raw 64-bit access), and big-endian flag at 9. When complete, transferred bytes at 0 through 7, element kind at 8, and completion flag at 16. |
| 52 | Array | First item, last item, first own property, optional custom prototype | 32-bit length at 0, shared array prototype flag at 4, read-only length flag at 5, active join flag at 6, prototype override flag at 7, 64-bit item-list revision at 8, lazy unscopables initialized flag at 16, non-extensible flag at 31. An active override with no prototype reference represents null. |
| 53 | Array item | Next item, previous item, referenced value or accessor pair | Value payload, 32-bit index at 24, disabled writable, enumerable, and configurable bits at 29, accessor flag at 30 |
| 54 | Array index lookup | Next candidate, previous item, optional inherited property search and its text key | 32-bit target index at 0 |
| 55 | Control-flow handler | Previous stack slot, handler instruction or guarded array or iterator, optional lexical environment, Promise operation or capability, or dynamic import result operand, pending abrupt operand or branch target, continue target, switch selector, or saved native frame, optional switch default body or label or loop entry instruction | Handler type at 0, including iterator cleanup (4), array binding (5), array iterator callback (6), active array join (7), switch (10), RegExp iterator execution (12), Promise rejection (13), dynamic import rejection (14), label (15), and reaction rejection (16), pending completion or switch match flag at 1, saved error payload at 4 |
| 56 | Error object | Own properties, optional prototype override in the third reference | Error phase at 0, explicit error class at 1, source offset at 4 when present, prototype override flag at 16 |
| 57 | Promise reaction | Next reaction, source promise or thenable receiver, destination promise, capability, or task, fulfillment callback, rejection callback or thenable resolver cell | Reaction type at 0, with callback (0), await (1), forwarding (2), adoption (3), custom capability (6), and thenable job (7) |
| 58 | Promise reaction queue | First ready reaction, last ready reaction, selected awaiting task | |
| 59 | String index access | Current text chunk | Chunk offset at 0 and remaining UTF-16 units at 4 |
| 60 | Export alias | Next alias, local or imported name token, exported name token, resolved local binding, hidden import declaration | Namespace re-export flag at 0 |
| 61 | Export alias validation | Candidate binding or alias, left and right comparison cursors | Validation stage at 0, comparison flag at 1, cursor offsets at 2 and 3, remaining name length at 4 |
| 62 | Promise combinator operation | Settlement group, optional iterable or then method, optional iterator protocol, optional constructor resolve method, optional current operand | Phase at 0 and rejection guard flag at 1 |
| 63 | Compiler block metadata | Enclosing scope instruction, first variable declaration occurrence | |
| 64 | String-to-number conversion | Input cursor, unused, unused, numeric start cursor, first significant digit | Scan mode and cursor offsets, number parsing state, optional sign at 32, conversion mode at 34, requested integer radix at 35 |
| 65 | Module attribute list | Decoded specifier, first attribute, last attribute | |
| 66 | Module attribute | Next attribute, decoded key, decoded value | |
| 67 | Dynamic import options | Specifier or attribute list, own values collection or next entry to validate, preceding sorted attribute, active text comparison | Option lookup, collection, validation, ready, or invalid phase at 0 |
| 68 | Export resolution | Current frame, first visited pair, result binding, optional pending import, optional import name being linked | Search or result phase at 0 |
| 69 | Export resolution frame | Parent frame, module evaluation, explicit export lookup, visit or star import cursor, name comparison or candidate binding | Frame phase at 0 |
| 70 | Visited export pair | Next visit, frame with module and requested name | |
| 71 | Promise resolving-function cell | Target promise | Shared claimed flag at 0 |
| 72 | Thenable lookup | Target promise, receiver object, current property or namespace export resolution, current property owner or Proxy, optional property read result operand | Search, completion, or property read result phase at 0 |
| 73 | Realm | Shared `Object.prototype`, optional global object, optional `String.prototype`, optional `Function.prototype`, optional additional intrinsic prototypes | |
| 74 | Iterable collection | Iterator protocol state, destination array | Iterator acquired flag at 0 |
| 75 | Own-key enumeration | Optional owner, result array, current array item or property, lowest remaining index property, optional key builder | Phase at 0, key mode at 1 (enumerable names, all names, symbols, or all keys), virtual name kind at 2, next index at 4, UTF-16 length of a string input or element count of a typed array at 8 |
| 76 | JSON serialization | Output text builder, top traversal frame, optional replacer operand, optional gap input or root holder, optional key collection or completed property list | Preparation phase at 0, gap length at 1, up to ten UTF-16 gap units at 4. |
| 77 | JSON traversal frame | Parent, optional value operand, property key text or ancestor or next own key, optional hook operand or array-like reader or key enumeration, string source chunk | Phase at 0, quote offset at 1, index or comma state at 4, remaining quoted UTF-16 units at 8, container depth at 12, remaining indentation repetitions at 16 |
| 78 | Property definition | Target, key text or symbol, descriptor object or existing property or next prepared definition, supplied value operand or accessor, lookup, byte access, or value comparison cursor | Phase at 0, supplied fields at 1, enabled attributes at 2, next descriptor field at 3, collect-only flag at 4. Typed-array element definition records the 32-bit index at 8 and the converted binary64 value or low 64 BigInt bits at 16. |
| 79 | Module namespace keys | Root module, active visit or name, visited modules or optional result array, sorted names, pending insertion, export resolution, or text builder | Phase at 0, binding check mode at 1 (none, enumeration, sealing, or freezing), include `Symbol.toStringTag` flag at 2 |
| 80 | Module namespace visit | Parent visit, module, cursor through previous visits, bindings, aliases, or imports, previous completed visit | Phase at 0 |
| 81 | Module namespace name | Next name, source, insertion predecessor, insertion successor, active comparison | Source offset at 0, byte length at 4 |
| 82 | Iteration | Previous stack slot, input, array-like receiver operand, current owner operand, or iterator protocol, current item or enumeration state, value lookup or visited-key object, optional key lookup | String chunk offset at 0, iteration mode at 1, key enumeration phase at 2, next value index at 4, observed array revision or 64-bit array-like index at 8 |
| 83 | Array-like argument reader | Input storage, first argument, last argument, active element or string cursor, optional property or coercion result | Phase at 0, string chunk offset at 1, stream elements without retaining the list at 2, 64-bit next index at 8, captured length at 16, observed array revision at 24 |
| 84 | Bound function | Callable target, bound receiver, first bound argument, first own property | Constructable flag at 0, non-extensible flag at 31 |
| 85 | Bound call | Bound function, next argument to copy, first copied argument, last copied argument | |
| 86 | Accessor | Optional getter operand, optional setter operand | |
| 87 | Array join | Array-like reader, output text builder, separator operand or converted text, current string chunk, pending element | Phase at 0, chunk offset at 1, separator-needed flag at 2, locale flag at 3 (0 join, 1 `toLocaleString`), remaining UTF-16 units at 4 |
| 88 | Primitive coercion | Receiver operand, method or export lookup, lookup name or returned operand, optional `Symbol.toPrimitive` key | Phase at 0, coercion hint at 1 (default, string, or number), method index at 2, ordinary-only flag at 3 |
| 89 | Own property enumeration | Receiver operand, own-key collector or next key, output array or descriptor object, own-property lookup | Mode at 0 (values, entries, or descriptors), phase at 1 (collect keys, process keys, awaiting Proxy descriptor, or Proxy get) |
| 90 | Symbol | Optional description text, next symbol in the registered or well-known list | Registered flag at 0, one-based well-known symbol index at 1, private key flag at 2 |
| 91 | Symbol registry | Registered-symbol list, optional shared `Symbol.prototype`, well-known symbol list, optional iterator prototypes, optional async generator prototype | |
| 92 | Symbol registry search | Registry key text, current symbol, optional text comparison, initial registered-symbol list head | |
| 93 | Symbol string conversion | Output builder, current description chunk | Chunk offset at 0, remaining UTF-16 units at 4 |
| 94 | Object string tag | Receiver operand, `Symbol.toStringTag` key, proxy-chain candidate or property search, cached fallback tag text or output builder, current tag chunk | Phase at 0, chunk offset at 1, remaining UTF-16 units at 4. The cached fallback tag is computed after the initial proxy array check and retained until `Symbol.toStringTag` lookup completes. |
| 95 | Iterator prototypes | Shared iterator prototype, array iterator prototype, string iterator prototype, optional generator prototype, optional generator function prototype | |
| 96 | Iterator protocol | Input operand, iteration result, or yielded value, iterator operand, cached `next` operand, optional iterator or cleanup method operand | Phase at 0, active loop body flag at 1, iterator kind at 2 (synchronous, asynchronous, or adapted synchronous), pending result done flag at 3, pending adapted cleanup flag at 4, deferred synchronous close error flag at 5, direct iterator fallback at 6 |
| 97 | Bulk property definitions | Target object, descriptor source operand, current enumeration state or key item or ordered descriptor list, collected descriptor list, active lookup or definition | Phase at 0 |
| 98 | Object property copying | Target operand, current source operand, key enumerator or current key, own-property lookup, pending write value | Phase at 0, object spread flag at 1 |
| 99 | Object binding pattern | Previous stack slot, source operand, excluded-property object | |
| 100 | Parameter access | Current argument operand, optional array under construction for a rest pattern | Remaining positional offset at 0 |
| 101 | Array length change | Array, optional original length operand | Conversion or application phase at 0, requested attribute flags at 1, converted 32-bit length at 4 |
| 102 | Array traversal | Receiver operand, optional argument list, optional pending length, constructor, or element operand, optional reduction accumulator, string comparison, or array output, optional own array item cursor or proxy-chain candidate | Built-in at 0, phase at 1, typed-array flag at 2, 64-bit offset from the start of traversal at 8, captured length at 16, observed array revision at 24. The built-in selects the direction of traversal. For `slice`, traversal starts at the converted start bound and the captured length is replaced by the clamped end after conversion. The cursor holds a proxy-chain candidate while checking whether a proxy receiver is an array. |
| 103 | Additional realm intrinsics | Optional `Array.prototype`, optional `Promise.prototype`, optional `DataView.prototype`, optional `ArrayBuffer.prototype`, optional builtin registry | |
| 104 | Class metadata | Instance prototype operand, optional superclass constructor or null operand, pending static elements, instance fields, optional instance private method table | Explicit derived constructor flag at 0 |
| 105 | Lexical receiver | Optional receiver operand, optional original construction target as a function record or constructor operand, optional class whose derived constructor owns the binding, optional home object | |
| 106 | Super property reference | Previous stack slot, method home object pending a computed key or resolved prototype, optional actual receiver operand, original key operand for a computed compound assignment | Lookup phase at 0, with base lookup (0) and own receiver lookup (1) |
| 107 | Class element | Next element, optional literal name instruction or computed key operand, optional initializer function, last entry on the list head | A block has no key and always has an initializer. |
| 108 | Class element initialization | Current field or block, optional completed initializer value, optional property definition, current private method or accessor, optional brand search | |
| 109 | String indexing | Original receiver operand or converted string, optional position operand, optional UTF-16 access cursor or output writer, optional range source chunk | 16-bit built-in identifier with low byte at 0 and high byte at 3, phase at 1, range chunk offset at 2, binary64 converted positions or 32-bit trimming scan position and end at 8 and 16, 32-bit units to skip and copy at 24 and 28 |
| 110 | Array output | Optional result operand, optional pending data property value, optional property definition or proxy define state, optional typed-array filter list head and tail | Default allocation flag at 0, 64-bit next output index for `filter` or `concat` at 8 and selected typed-array element count at 16, and the source start bound for `slice` at 24. |
| 111 | Template frame | Previous stack slot, text builder | Active fragment copy flag at 0 |
| 112 | Tagged template site | First fragment, last fragment, cooked array, raw array under construction, current fragment | Cached-object flag at 0 |
| 113 | Tagged template fragment | Next fragment, optional cooked string, raw string | |
| 114 | Raw string assembly | Template or raw operand, next substitution operand, optional pending length or segment operand, text builder | Phase at 0, 64-bit segment index at 8 and captured length at 16 |
| 115 | String assembly | Receiver operand or converted string, remaining argument cursor, optional output writer, fill string and fill source cursor | Built-in at 0, phase at 1, fill byte offset at 2, binary64 converted repetition count or 32-bit remaining repetitions at 8, 64-bit remaining padding length at 16 |
| 116 | DataView | Viewed ArrayBuffer | 32-bit fixed byte length at 0 and byte offset at 4, length-tracking flag at 8 |
| 117 | DataView operation | Buffer being constructed over or DataView backing record, next argument operand, optional byte access cursor | Operation at 0, phase at 1, length-tracking flag at 2, converted position at 8 as binary64 until validated and then as a 64-bit integer, optional binary64 length or Number value or low 64 bits of a BigInt at 16, 32-bit captured buffer length at 24 |
| 118 | Buffer resize | Target buffer, first staged page or current retained page, optional last staged page | Growth (0), shrink (1), or complete (2) phase at byte 0, 32-bit target length at 4 and remaining page steps at 8. Completion clears the references. |
| 119 | Buffer transfer | Source buffer, optional destination builder, current source and destination pages, optional result buffer | Allocation (0), copying (1), or complete (2) phase at byte 0, 32-bit remaining bytes at 4. Completion clears the source and copy cursors. |
| 120 | Buffer slice | Source buffer, optional argument cursor, constructor or species operand or result buffer, source page or allocation builder, destination page | Phase at byte 0, 32-bit captured byte length at 4, start index at 8, result length at 12, remaining bytes at 16, and source pages to skip at 20. Source and destination byte offsets are at 24 and 25. Completion clears the source and copy cursors. |
| 121 | Array concatenation | Current source operand, unprocessed arguments, pending constructor, species or length operand, array output, optional array item cursor or proxy-chain candidate | Phase at byte 0, flag for an unspread source at byte 1, 64-bit source index at 8, captured source length at 16, and array revision at 24. The cursor holds a proxy-chain candidate while checking receiver or argument array status. |
| 122 | Builtin object | Optional own properties, optional next builtin object, optional prototype, optional intrinsic instance prototype, optional collection iterator prototype, Iterator auxiliary prototypes, or native closure context | Null prototype flag at byte 0, 16-bit built-in identifier at 4, subtype at 6, lazy closure metadata flag at 7, extensibility flag at 31 as for ordinary objects. The realm registry holds constructors and lazily created method objects. |
| 123 | Typed array input | Source operand, optional instance prototype or destination page, buffer builder or result view, iterator collection or current input item or page, optional operand awaiting conversion | Phase at byte 0, destination element kind at 1, input kind at 2, source and destination page offsets at 3 and 4. The 32-bit element count, copy position, and source pages to skip are at 8, 12, and 16. The converted binary64 value or low 64 BigInt bits are at 24. Completion retains only the result view. |
| 124 | Typed array set | Target view, optional source operand, optional pending value or source clone, optional source and target pages | Phase at byte 0, source and target page offsets at 1 and 2, element kinds at 3 and 4. The 64-bit target index at 8 becomes two 32-bit page skip counts in the copy phase. Captured target length, element count, and element position are 32-bit words at 16, 20, and 24. |
| 125 | Typed array fill | Target view, optional unprocessed arguments, optional destination page | Phase at byte 0, destination page offset at 1, captured 32-bit length, start and end at 4, 8, and 12, converted binary64 value or low 64 BigInt bits at 16, 32-bit remaining elements and pages to skip at 24 and 28. |
| 126 | Typed array range | Source view, optional unprocessed arguments, constructor operand or result view, optional source and destination pages | Phase at byte 0, length-tracking flag at 1, slice flag at 2, forward overlap flag at 3. The 32-bit captured length, start index, element count and copy position are at 4, 8, 12, and 16. The 32-bit source and destination pages to skip are at 20 and 24 and their offsets at 28 and 29. Completion retains the result view. |
| 127 | Typed array copy within | View, optional unprocessed arguments, optional source and destination pages | Phase at 0, backward copy flag at 1, source and destination byte offsets at 2 and 3. The 32-bit captured element count, target, start and end indices, and remaining bytes are at 4, 8, 12, 16 and 20. The 32-bit source and destination pages to skip are at 24 and 28. Completion retains the view. |
| 128 | Generator context | Suspended instruction, suspended operand stack, suspended lexical environment, captured receiver, arguments | State at 0, with suspended-start (0), suspended-yield (1), executing (2) and completed (3). The active job holds the first three references during execution. Completion clears all references. |
| 129 | Generator method | Optional prototype operand, optional method home object | |
| 130 | Generator delegation | Enclosing operand stack, iterator protocol state, optional resume value, optional method or iterator result or completion value | Delegation phase at 0 and resume completion at 1, with next (0), return (1) and throw (2). The async delegation, synchronous iterator adaptation, and pending result done flags are at 2, 3, and 4. The state stays on the generator's operand stack across a delegated yield. |
| 131 | Async generator | Generator context, first request, last request, code owner, request dispatcher instruction | Busy flag at 0. The generator's async job processes the requests in order. The dispatcher's next reference points to the instruction that resolves a request's promise. |
| 132 | Async generator request | Next request, result promise, input operand | Request type at 0, with next (0), return (1), and throw (2). |
| 133 | String search | Receiver operand or string, search operand or string, optional position operand, optional matcher | Built-in at 0, phase at 1, binary64 coerced position at 8 and latest 32-bit match or no-match sentinel at 16. The matcher retains both strings during the search. |
| 134 | Text match | Source, needle, candidate chunk, optional comparison chunks for source and needle | Candidate and comparison chunk offsets at 0 through 2, matched flag at 3, 32-bit first and current candidate positions at 4 and 8, and inclusive candidate limit at 12. When matched, the source comparison cursor points just past the matched span. |
| 135 | String split | Receiver operand or string, optional separator operand or string or output builder, optional limit operand or matcher, optional hook operand or hook result or output array, optional source chunk | Phase at 0, source chunk offset at 1, 32-bit output limit at 4, current source position at 8, current fragment end at 12, and delimiter length at 16. |
| 136 | Keyed collection | First and last live entries for Map and Set, optional root node for WeakMap and WeakSet | Collection type at 0 (Map 0, Set 1, WeakMap 3, WeakSet 4), 32-bit size at 4, 64-bit mutation revision at 8 and next insertion position at 16. Weak collections use only the type and revision. |
| 137 | Collection entry | Next and previous live entries, key operand, optional Map value operand | 64-bit insertion position at 0. Removing an entry clears its references. |
| 138 | Collection operation | Receiver operand, backing collection, optional candidate entry or weak collection node, optional argument list, optional text or BigInt comparison or weak key | Built-in method at 0. Weak collection operations use an insertion flag at 1, distinguishing bit at 2, and 64-bit observed revision at 8. Clear removes at most one entry per step. |
| 139 | Collection input | Result operand, iterable operand or iterator protocol, optional adder or property lookup, optional iterator item or value, optional entry key | Construction phase at 0 and result type at 1 (Map 0, Set 1, ordinary object 2, WeakMap 3, WeakSet 4). The iterator close handler stays on the operand stack while a pair is read, its property key is converted, or an adder runs. |
| 140 | Collection cursor | Optional source collection operand, optional candidate entry, optional callback operand | Collection type at 0, iterator projection or callback mode at 1, 64-bit next insertion position at 8 and observed collection revision at 16. Iterator completion clears the references. |
| 141 | Date calendar | Optional next argument operand | Component index at 0. Binary64 values at 8 and 16 hold the year and month until the date has been converted, after which they hold the computed day and accumulated time in milliseconds. |
| 142 | Date setter | Date time backing, optional next argument, optional fourth converted numeric operand | Method and consumed argument count at 0 and 1, initial binary64 time at 4, and the first three converted numbers at 12, 20, and 28. |
| 143 | JSON key collection | Array-like reader, output key array, object of seen names, optional pending key operand, optional property lookup | Phase at 0. |
| 144 | JSON revival | Reviver operand, active traversal frame | |
| 145 | JSON revival frame | Optional parent frame, holder operand, key text, optional original or replacement operand, optional property enumeration or next key or pending length | Phase at 0, 64-bit next array element index at 8, captured array length at 16, and active Proxy backing at 24. |
| 146 | Iterator acquisition | Iterator protocol, optional prototype cursor | Prototype traversal flag at 0. |
| 147 | Iterator consumer | Direct iterator protocol, optional callback, optional current element, optional reduction accumulator or output array | Method at 0, phase at 1, 64-bit callback index at 8. |
| 148 | Iterator auxiliary prototypes | Wrapped iterator prototype, Iterator helper prototype | |
| 149 | Iterator helper state | Optional direct iterator protocol, optional callback, optional pending element or output, optional wide remaining count, optional inner iterator protocol | Kind at 0, phase at 1, unlimited flag at 2, 64-bit callback index at 8, and 64-bit remaining count at 16. Completion clears the references. |
| 150 | Iterator limit limbs | Optional chunk of more significant limbs | Nine little-endian 32-bit limbs beginning at 0. At most four records hold a finite binary64 integer limit. |
| 151 | Grouping state | Optional iterator protocol, callback or result object, group Map operand, optional current element, optional Map lookup or entry cursor | Phase and property-key flag at 0 and 1, 64-bit input index at 8. |
| 152 | Set operation | Source Set operand, set-like operand state, optional traversal state, optional lookup cursor, optional result Set operand | Method, phase, source-side traversal flag, and removal flag at 0 through 3. |
| 153 | Set-like operand state | Operand, optional `has` and `keys` methods, optional current key, optional entry to copy | Converted binary64 size at 8. |
| 154 | URI conversion | Optional input source cursor, output text builder | Mode at 0 and input chunk offset at 1. |
| 155 | Array construction from input | Optional constructor operand, optional call arguments, optional input operand or iterator protocol, array output state | Variadic flag, phase, iterable flag, and pending iterator-write flag at 0 through 3. A 64-bit captured input length starts at 8. |
| 156 | Array mutation | Receiver operand, optional arguments, optional pending length or element | Method, phase, and reverse traversal flag at 0 through 2. The captured length or remaining count starts at 8, the target index at 16, and the source index at 24. Each is 64-bit. |
| 157 | BigInt | First and last magnitude chunks | Negative flag at 0, construction flag at 1, and 32-bit limb count at 4. |
| 158 | BigInt magnitude chunk | Next more significant chunk and previous less significant chunk | Nine little-endian 32-bit limbs in ascending order of significance. |
| 159 | BigInt parsing | Optional source cursor, mutable magnitude, optional limb cursor | Phase, radix, input offset, and input grammar state at 0 through 3, 32-bit remaining input length and limb index at 4 and 8, and 64-bit multiplication carry at 16. |
| 160 | BigInt comparison | Optional left and right limb cursors | Negative flag at 0 and 32-bit remaining limb count at 4. |
| 161 | BigInt sum | Left and right inputs or limb cursors, mutable result magnitude, optional comparison or last nonzero chunk | Phase, arithmetic flags, carry or borrow at 0 through 2, and 32-bit limb index, left length, right length, and last nonzero length at 4, 8, 12, and 16. |
| 162 | BigInt formatting | Limb cursor, working quotient, output text | Phase, radix, negative flag, and digit remainder at 0 through 3, and 32-bit limb index and input length at 4 and 8. |
| 163 | BigInt multiplication | Left and right limb cursors, output row start and write cursor, result magnitude | Phase at 0, 32-bit left and right limb indices at 4 and 8, operand limb lengths at 12 and 16 and carry at 20. |
| 164 | BigInt exponentiation | Exponent limb cursor, current base, accumulator, optional multiplication state | Phase at 0, 32-bit bit offset at 4, and 64-bit remaining exponent bit count at 8. |
| 165 | BigInt division | Dividend and divisor magnitudes, working remainder, optional quotient, limb cursors | Phase, carry or borrow, and quotient bit flag at 0 through 2, 32-bit limb index at 4, and 64-bit remaining dividend bit count at 8. |
| 166 | BigInt division cursors | Dividend, quotient, working remainder limb cursors, and optional divisor limb cursor or comparison | Empty. |
| 167 | BigInt bitwise operation | Left and right limb cursors, result magnitude | Operation, sign and carry flags, and phase at 0 through 2, 32-bit limb index at 4 and operand limb lengths at 8 and 12. |
| 168 | BigInt shift | Input limb cursor and result magnitude | Phase, direction, and sub-limb shift at 0 through 2, and 32-bit whole limbs remaining, limb index, input limb length, and carry at 4, 8, 12, and 16. |
| 169 | BigInt width conversion | Input or result limb cursor and result magnitude | Phase, signed and negative flags, carry, and final limb width at 0 through 4, and 32-bit limb index, result width in limbs, and input limb length at 8, 12, and 16. |
| 170 | Private name compilation | Active class or inherited eval context, first pending name check, current class or eval scope, candidate declaration or binding, optional text comparison | Check started flag at 0 |
| 171 | Private name context | Enclosing class context or eval environment, class body scope instruction, class outer scope instruction | |
| 172 | Private name check | Next check, private name token, starting class context, eval environment, or preceding declaration, optional declaration being checked for duplicates | |
| 173 | RegExp program | Original pattern text, entry instruction, first and last named capture, alternative separator list during compilation | Flag bits in `dgimsuvy` order at 0, ready and duplicate-name flags at 1 and 2, 32-bit capture and distinct name counts at 4 and 8 |
| 174 | RegExp compilation | Program, current source chunk, innermost group, optional character class instruction or name compiler or saved scan start or duplicate-name check, unvalidated backreference list | Phase at 0, source chunk offset at 1, digit seen flag at 2, and 32-bit quantifier limits at 4 and 8. Decimal escapes and named-reference resolution retain a capture number at 4. Byte 3 selects named-reference parsing. A scan for named groups records its start offset at 12 and its character class flag at 13. Byte 14 records completion of duplicate-name validation. |
| 175 | RegExp compilation group | Parent group, open alternative, shared join, current instruction tail, optional latest atom | Effective `i`, `m`, and `s` flags at 0, alternation flag at 1, backward direction flag at 2, 32-bit capture count before the latest atom at 4 and before the disjunction body at 8, terminal instruction of the latest atom at 12, and the continuation saved while opening a backward atom at 16. A backward group may have no tail while a branch is empty. |
| 176 | RegExp instruction | Next instruction, optional alternate instruction or class range list or lookahead end, preceding unvalidated backreference, unresolved reference name or disjunction join, preceding alternative separator | Operation at 0, with the high bit marking backward execution, negated or lazy flag at 1, effective `i`, `m`, and `s` flags at 2, 32-bit character, capture number, or repetition minimum at 4. A repetition also records its maximum at 8 and the capture interval to clear at 12 and 16. A separator records the capture counts before the disjunction and at the separator at 4 and 8. The join records the final capture number at 20. |
| 177 | RegExp class range | Next range | Character kind at 0, negation at 1, 32-bit inclusive range endpoints at 4 and 8, or a Unicode 16.0.0 property table index at 4 |
| 178 | RegExp match | Program, input text, candidate start chunk, active match position, first saved alternative | Phase at 0, candidate chunk offset at 1, 32-bit candidate index, previous input point, and requested start index at 4, 8, and 12 |
| 179 | RegExp match position | Instruction, input chunk, capture history, containing repetition or assertion, optional class range, set match frame, backreference scan cursor, or next saved alternative | Input offset at 0, scan state at 1, assertion fallback flag at 3, 32-bit code unit index and previous input point at 4 and 8. Backreference scans retain the capture end or the remaining code unit count at 12, the text cursor offset at 2, and the 32-bit capture start index and start/end cursor chunks and offsets at 16, 20, 24, 28, and 32. |
| 180 | RegExp repetition | Containing repetition or assertion, repetition instruction | 32-bit iteration count and start index at 4 and 8 |
| 181 | RegExp capture event | Previous event, input chunk when opening or closing a capture | Event kind at 0, input offset when opening or closing at 1, 32-bit group number or first group to clear at 4, and 32-bit input position or exclusive group bound at 8 |
| 182 | RegExp result construction | Result array, optional indices array, capture event cursor or named capture or update, optional text writer or result item cursor, input chunk or indices item cursor | Phase at 0, source offset at 1, and 32-bit capture number, capture start and end, and input cursor index at 4, 8, 12, and 16 |
| 183 | RegExp native operation | Pattern or receiver operand, argument or converted input or source cursor, compiler or matcher or text writer, pattern operand or text or callable or result builder, optional construction prototype. Search retains the receiver, argument or converted text or current index, previous index or converted string receiver, method or result, and optional equality cursor. Symbol match retains its receiver, input, temporary operand or string cursor, and optional output array. | Phase and built-in at 0 and 1, flag or call variant or next flag at 2, source offset and escape state at 3 and 4, accumulated flag bits or Boolean result at 5, construction flag at 6, and 64-bit converted last index at 8. Symbol match uses byte 2 for flags found, byte 3 for its flag string offset, and byte 7 for collection of match objects for replacement. |
| 184 | RegExp instance | Ready program, own `lastIndex` property | |
| 185 | String construction from character codes | Next argument, text output writer | Code-point conversion flag at 0 |
| 186 | Array or typed array reversal, copy, splice, or shift | Receiver operand, arguments or output array or removed value, pending length or element or lower value, upper value or insertion count cursor, replacement operand or remaining inserted values | Built-in and phase at 0 and 1, splice applied and typed-array flags at 2 and 3. The 64-bit captured length, current index or insertion count, replacement or splice start index, and deletion count or final length are at 4, 12, 20, and 28. During typed replacement conversion, offset 20 holds the binary64 bits of the proposed index. |
| 187 | Array sort | Receiver operand, comparator, item list or merge cursor, pending length or left text or indexed item cursor or typed output, item list tail or right text or pending comparison or comparison cursor or array output | Phase, copy flag and typed-array flag at 0 through 2, 64-bit captured length and index at 8 and 16, 32-bit collected item count at 24, 64-bit source array revision at 28 |
| 188 | Array merge | Unprocessed items, left run, right run or split cursor, merged list head and tail | Phase at 0. The 32-bit total count, run width, unprocessed count, left count, right count, and remaining split count are at 4 through 24. |
| 189 | Array flattening | Current source cursor, arguments, array output cursor, pending operand, optional proxy-chain candidate | Phase and mapper flag at 0 and 1. The candidate edge holds the proxy target while checking whether a value is an array. |
| 190 | Array flattening source | Parent source cursor, source operand (an array or proxy) | 64-bit captured source length and index at 0 and 8, remaining depth as binary64 at 16 |
| 191 | String well-formedness or case conversion | Receiver operand or converted string, source chunk cursor, optional output writer, optional final sigma lookahead | Phase, operation mode, source byte offset, preceding cased flag, and lookahead byte offset at 0 through 4 |
| 192 | String replacement | Receiver operand or input text, search operand or search text, replacement operand or text, pending flags or method operand or flag cursor or literal replacement state | Phase, replace-all flag, flag string byte offset at 0 through 2 |
| 193 | Literal replacement state | Match cursor, output writer, input chunk, template chunk, pending result or substitution chunk | Phase, input, template and substitution byte offsets, match and stop flags at 0 through 5. The 32-bit source position, match position, next empty match position and substitution units remaining are at 8, 12, 16 and 20. |
| 194 | RegExp replacement | Receiver operand, input operand or text, replacement operand or text, collected match array, optional renderer | Phase at 0 |
| 195 | RegExp replacement renderer | Next match item, output writer, input chunk, current capture state, pending callback arguments or result or template state | Phase and input offset at 0 and 1, 32-bit input index at 4, 64-bit next replacement position at 8 |
| 196 | RegExp replacement captures | Matched text, capture or callback argument list head and tail, optional groups operand, pending conversion operand | Phase at 0, 64-bit capture count and next capture index at 8 and 16, 32-bit clamped match position at 24 |
| 197 | RegExp substitution template | Output writer, template chunk, substitution chunk, groups operand, pending group name writer or value | Phase, template offset and substitution offset at 0 through 2, 32-bit units to skip and copy at 4 and 8 |
| 198 | RegExp named capture | Next named capture, decoded name text, first capture with this name if different, latest or earlier duplicate | 32-bit capture number at 4 and name property ordinal at 8 |
| 199 | RegExp name compilation | Name text builder, candidate capture, optional comparison cursor | Digit seen and braced escape flags at 0 and 1, 32-bit escaped code point at 4 |
| 200 | RegExp duplicate-name validation | Named capture, earlier capture with the same name, optional separator cursor | |
| 201 | RegExp duplicate-name result update | Named capture, result group property cursor, optional indices group property cursor | 32-bit property count remaining at 4 |
| 202 | RegExp species construction | Receiver operand, source operand or text, optional constructor operand, converted flag text, pending operand or flag scan cursor or text writer or constructed matcher operand | Phase at 0, sticky flag required at 1, observed flags at 2 and flag string offset at 3 |
| 203 | RegExp split | Species construction, limit operand or split cursor, output array, pending match result, pending property operand | Phase and final piece flag at 0 and 1, 32-bit output limit at 4, 64-bit capture count and next index at 8 and 16, 32-bit match end at 24 |
| 204 | RegExp split cursor | Source piece cursor, search cursor, optional output piece writer | Piece and search offsets at 0 and 1, 32-bit piece and search indices at 4 and 8 |
| 205 | RegExp match-all setup | Species construction, optional pending last-index operand | Phase at 0 and 64-bit converted index at 4 |
| 206 | RegExp string iterator | Matcher operand, source text, optional current match operand, optional pending value or code point cursor | Phase and flags at 0 and 1 and 64-bit converted index at 8 |
| 207 | String match-all dispatch | Receiver operand or source text, pattern operand, optional flag text or scan cursor or hook or result operand | Phase and flag string offset at 0 and 1 |
| 208 | Error stringification | Receiver operand, name operand or converted string, optional message operand or converted string, optional output writer | Phase at 0 |
| 209 | Error initialization | Error object, optional message operand or text, optional options operand, optional aggregate input operand or iterator, optional cause operand or errors array | Phase at 0 |
| 210 | Promise capability | Constructor operand, optional constructed promise operand, optional resolve and reject operands, optional executor function | |
| 211 | Promise static operation | Constructor operand, optional input operand, optional promise capability, optional callback result or failure | Phase and method at 0 and 1, callback rejection flag at 2 |
| 212 | Promise combinator group | Promise capability and optional result array | Mode at 0 with all (0), race (1), allSettled (2), and any (3), 64-bit pending element count at 4 |
| 213 | Promise combinator element | Optional settlement group and result array item | Already called flag at 0 |
| 214 | Weak collection branch | Two children, optional parent, unused edge, collection | Distinguishing key bit at 0. A detached node has no references. |
| 215 | Weak collection entry | Weak object or symbol identity, optional conditional WeakMap value operand, optional parent, unused edge, collection | A detached entry has no references. |
| 216 | Builtin registry | Optional builtin function list, optional Math, JSON, and Reflect objects, optional source for the shared function name property key | |
| 217 | Promise species preparation | Receiver operand, optional constructor operand, optional result capability | Phase at 0 and finally flag at 1 |
| 218 | Promise finally callback context | Optional species constructor operand, callable operand | |
| 219 | RegExp Unicode set compiler | Optional containing set frame, partial set expression, root class instruction if this is the outermost frame, optional string literal under construction, optional preceding string alternatives | Expression mode at 0, pending operator operand at 1, nested complement flag at 2 |
| 220 | RegExp Unicode set expression | Left and right operands, each a set expression, character range list, string literal, or empty | Operation at 0 with union (2), intersection (3), subtraction (4), or complement (5), string membership flag at 1, 32-bit maximum code point count at 4 |
| 221 | RegExp Unicode set match frame | Optional parent frame, current set expression, optional character range or string unit cursor, optional matching input chunk | Operand selection or application phase at 0, Boolean result at 1, input chunk offset at 2, optional 32-bit Unicode property trie node and remaining code points at 4 and 8 |
| 222 | RegExp Unicode set string | Optional first and last code point for a literal string | Unicode string property identifier at 0 (zero for a literal), 32-bit maximum code point count at 4 |
| 223 | RegExp Unicode set string unit | Optional next code point | 32-bit code point at 4 |
| 224 | RegExp Unicode set candidate | Candidate endpoint, optional set match frame, optional control frame saved while backtracking | Input scan, membership test, or match phase at 0 and backward direction flag at 1 |
| 225 | RegExp Unicode set endpoint | Previous endpoint, input chunk | Input chunk offset at 0, 32-bit code point count at 4, consumed UTF-16 code unit count at 8, last code point at 12, and optional Unicode property trie node at 16 |
| 226 | Proxy | Target and handler operands, both absent after revocation, optional private property store | Callable and constructable flags at 0 |
| 227 | Proxy revoker | Optional proxy retained until revocation | |
| 228 | Proxy property read | Target, property key, receiver, optional trap result | Attach receiver flag at 0 |
| 229 | Proxy invocation | Target operand, optional call receiver or construction target, next argument, optional trap argument array | Construction flag at 0 |
| 230 | Proxy prototype operation | Target operand, original Proxy operand, optional requested or reported prototype | Operation at 0 (get, Object set, or Reflect set) |
| 231 | Proxy own-property descriptor | Target, key, optional trap result, optional target descriptor, optional descriptor fields | Query at 0 (descriptor, own-property test, or enumeration test), target extensibility at 1 |
| 232 | Proxy descriptor fields | Trap result, optional value, optional getter, optional setter | Field position, attributes, and presence flags at 0 through 2 |
| 233 | Proxy property write | Target, key, value, receiver | Assignment flag at 0 |
| 234 | Proxy property definition | Original object, key, descriptor fields, optional Proxy target, optional target descriptor | Reflect flag at 0 |
| 235 | Proxy own keys | Original Proxy, target, optional trap result array, optional target keys or filtered result, cursor | Enumeration mode at 0, target extensibility at 1 |
| 236 | Proxy own-key cursor | Optional current item, comparison item, and required key list | |
| 237 | Array push | Receiver operand, current argument cursor, pending length slot, count cursor | Phase at 0, 64-bit length at 8, 64-bit argument count at 16 |
| 238 | TypedArray.of | Constructor, arguments, target, input, cursor | Phase at 0, length at 8, position at 16, number at 24 |
| 239 | TypedArray.from | Constructor before construction then target view, arguments, source, input, cursor | Phase at 0, source mode at 1, mapping flag at 2, length at 8, position at 16, converted element bits at 24. Element reads happen in order after construction, and iterable inputs are collected before construction. |
| 240 | HasInstance | Constructor operand, value operand, optional handler or prototype, optional current prototype, saved operand-stack continuation | Phase at 0 and mode at 1 |
| 241 | String normalization | Input cursor or receiver operand or converted text, output writer or form argument or form text, mark head or kept mark head, insertion previous or flush scan or emission cursor, insertion current or kept mark tail | Phase at 0, form at 1, input byte offset at 2, decomposition index at 3, last combining class at 4, flags at 5, feed class at 6, and 32-bit pending point, starter, deferred point, mark tail, and feed point at 8, 12, 16, 20, and 24 |
| 242 | String normalization mark | Next mark in canonical order | 32-bit code point at 0 and combining class at byte 4 |
| 243 | String locale comparison | Receiver operand or left text, first argument or right text, optional left normalizer or left cursor, optional right normalizer or right cursor | Phase at 0, left and right cursor offsets at 1 and 2, and 32-bit remaining UTF-16 unit counts at 8 and 12 |
| 244 | Eval completion value | Previous stack slot, value target, optional method receiver | Inline operand payload, or byte 0 is 255 and the value references are empty |
| 245 | Branch completion | Branch target instruction (or zero), value target, optional method receiver | Inline operand payload, or byte 0 is 255 and the value references are empty |
| 246 | Proxy integrity | Proxy operand, current own-key item, optional current descriptor operand | Operation at 0 (seal, freeze, isSealed, or isFrozen), phase at 1 |

## Evaluation state

The realm retains one ordinary object for each of Math, JSON, and
Reflect. Default property reads can use the intrinsic definitions
until reflection or a write materializes the object's own properties.
Subsequent changes use the ordinary object snapshot records.
`Reflect.get` retains the target, property key and explicit receiver in
the native argument chain. It uses the ordinary property search cursor
and passes the original receiver when invoking an accessor.
`Reflect.set` uses the native frame's lookup flag to distinguish the
target descriptor from the receiver's own descriptor. The receiver's
write uses the property definition record. For direct typed array writes,
the index field may be `u32::MAX` to represent an invalid integer index
whose input still needs conversion before assignment completes.

Error construction retains the newly allocated object through message
conversion and cause lookup. AggregateError then consumes its iterable
into the errors array one element at a time.

The Promise constructor uses the realm's built-in function registry.
A promise constructed with a different new target records the target's
instance prototype before invoking the executor.
The static resolve, reject, withResolvers, and try methods preserve the
constructor and the resolving functions across custom constructor calls.
Each resolving function retains its own object identity and the resolver
cell shared with its counterpart. Native Promise closures materialize
their own name and length descriptors on first property access.
Promise.try retains the callback arguments and routes its return value or
exception to the corresponding resolving function.
Promise combinators retain iterator and property lookup progress. Their
element callbacks share a pending count and write to reserved result
positions. Both callbacks for an allSettled element share the same
already-called flag.

Weak collections use a compressed binary trie over heap identities. An
operation can retain one node between steps and restart its lookup if
collection removes a key. The collector marks a WeakMap value only when
the entry and key are both marked. It repeats this phase to a fixed
point before weak references are cleared and dead entries are detached.
From that point, reads and snapshots treat unmarked WeakRef targets as
cleared while the collector updates their slots.

A Date parser or single-value constructor retains its converted operand in
the native frame. Calendar construction uses the Date calendar record for
its numeric conversions. Date serialization uses the primitive coercion
record while converting the receiver and ordinary property and call
instructions to invoke its `toISOString` method.

JSON serialization reads properties and calls `toJSON` through the
evaluation stack. The JSON value continuation keeps the serialization
state in its third reference. Array elements use an array-like reader that
captures the length and refreshes its cursor after writes. Each value
applies its hook and optional replacer before the serializer writes its
property name. The replacer receives the containing object or array. A
wrapper object serves as the holder for the top-level value. An array
replacer collects distinct property names before traversing the value.
Pretty printing writes one indentation repetition per step.

Iterator consumers retain their current callback and element across
reentrant calls. A stack handler closes the iterator if a callback throws.
An Iterator helper keeps its source between calls. Its execution handler
marks it done when an underlying call or callback throws. `flatMap`
retains a second iterator protocol until the callback result is exhausted.
While driving the inner iterator, a binding handler closes the outer
iterator on abrupt completion.

Grouping retains the iterator and current element while the callback and
property-key conversion run. Groups accumulate in insertion order. For
`Object.groupBy`, the cursor publishes one own property per step on the
null-prototype result.

Set operations retain the other operand's converted size and cached
methods. The traversal uses either a live cursor over the source Set or
an iterator protocol for the other operand's keys. The latter can retain
a pending membership lookup or a short-circuit close. Set-producing
operations can copy one source entry at a time and retain a partially
built result while examining either operand.

JSON parsing converts its input before lexing. With a reviver, a
post-order traversal reads each property, calls the reviver, and applies
the result before visiting the next sibling. Array detection unwraps one
Proxy link per step, throwing on a revoked link. Proxy own-key collection,
array length conversion, property definition, and deletion retain their
pending operation across host ticks and abrupt completions.

`StartIteration` stores the key enumeration flag at payload byte 1 and
the asynchronous iteration flag at byte 2. The asynchronous protocol
retains each result operand while awaiting `next` or `return`. A
synchronous fallback retains the value and done flag while it waits for
the value. It then awaits a fresh iterator result object and reads the
resolved result through the asynchronous protocol.
Payload byte 2 of `IteratorProtocolResult` records whether the operation
installed a handler that turns a synchronous exception into an awaited
rejection. The iterator-close handler stores its delayed-rejection flag
at byte 2 so a pending throw can resume with the original reason after
cleanup and the asynchronous continuation.

A thenable property read that calls JavaScript keeps a handler with the
original instruction, its optional native frame or lookup, and the thenable
lookup being resolved. The handler routes an exception to the target promise.

`PromiseCatchMethod` takes the retrieved `then` callable and the saved
rejection argument from the operand stack, then calls the method with
the original receiver.

For a derived class, the function's prototype slot refers to the class
heritage record. A script construction frame keeps its original
constructor while it follows inherited default constructors. The
original constructor supplies the new instance's prototype.
A Proxy call retains its target and receiver while it reads the trap. A
construction retains the original `newTarget` through each forwarded call.
When a trap is present, the interpreter builds its argument array one
element at a time. Script and Object construction with a Proxy `newTarget`
save the constructor frame while reading that Proxy's `prototype`.
If the result is a primitive, the continuation follows the constructor
target chain and checks for revocation before using the default prototype.
The `instanceof` and `Object.prototype.isPrototypeOf` walks retain the
requested prototype while a Proxy trap returns the next object in the
chain.
Proxy membership and deletion continuations retain the target and property
key until the trap and any descriptor and extensibility checks finish.
`for...in` retains the current object and visited names across Proxy
own-key, descriptor, and prototype calls.
Payload byte 1 marks a `Construct` instruction that passes its caller's
construction target to `super()`. `BindSuperReceiver` initializes the
derived constructor's receiver after the superclass returns. The constructor,
its arrows, and strict direct eval calls share that receiver binding. Function
context flags allow `new.target` (bit 0), `super()` (bit 1), and super property
references (bit 2). A computed reference checks the receiver before evaluating
the key and resolves the home object's prototype afterward. A compound
assignment stores the coerced key in the original operand before reading the
base property.
Bit 3 marks class initializer code. Static fields keep their resolved keys
and initializer closures until the class name binding is initialized. Static
blocks run in the same sequence and discard their results. The initialization
record retains a completed field result while defining its own property.
Instance field queues remain with the constructor and run before the base
constructor body or after a derived receiver is bound. A default derived
constructor that runs its own initializers forwards the saved argument list
through `Construct`, using its payload byte 2 flag. Its instance initializer
retains the receiver as the result of the superclass call. The base constructor
prelude clears its temporary receiver operand before entering the body.

Template expressions use one builder through all literal and converted
substitution fragments. Lexing records the interpolation opener alongside
ordinary delimiters. Lexer payload byte 34 identifies a template fragment
that follows an interpolation. Text builder byte 13 enables template line
ending normalization.
A tagged template site builds the raw and cooked arrays one pair of entries
at a time. An invalid escape has a raw string and an undefined cooked entry.
The site retains the frozen cooked array after construction. Its `raw`
property retains the frozen raw array.
`String.raw` retains the result of reading `raw` and captures its length before
reading segments. Its builder resumes copying each converted segment and
substitution before proceeding to the next indexed property.

String indexing converts the receiver and position in separate steps.
The access cursor advances by one UTF-16 code unit per step. `codePointAt`
checks the following unit when the selected unit begins a surrogate pair.
`slice` and `substring` convert both positions before copying. `substr`
is the narrow Annex B compatibility exception: it converts start and
length in order and derives the selected end from the clamped start and
nonnegative length. Their range cursor advances through the original
UTF-16 units as the writer builds the selected substring.
`concat` uses the same output writer for the converted receiver and each
argument. `repeat` retains the converted string and the remaining number
of copies while the writer appends the current copy.
`Array.prototype.at` retains the captured length through index conversion
(array traversal phase 8) and stores the indexed value until return (phase 9).
The `map` and `filter` traversal retains the captured length through species
selection and construction (phases 10–14). The result record retains each
selected value while defining its own property (phase 15).

`ArrayPopContinue` keeps the native call frame and the source span for
`length`. Payload byte 1 selects the next phase and the retained index
occupies eight bytes starting at byte 8.

Destructuring assignment target receivers and computed keys are ordinary
operand slots. `RotateBindingInputs` records the target width at payload
byte 1 and the source width at byte 2. `NextBindingValue`, `TakeBindingRest`,
and `BindingRestValue` store the number of target slots above their input
at byte 1.

The lexer stores its mode at payload byte 0, current and starting chunk
offsets at 1 and 2, the preceding line break flag at 3, a 32-bit current
source position at 4, and a 32-bit token starting position at 8. Bytes
12 through 23 hold the current identifier prefix or punctuator. Bytes
24 through 31 hold scanner-specific numeric data. Byte 32 enables the
initial hashbang lexical goal for modules and eval source. The lexer mode
discriminants are defined in `src/syntax.rs`.

During nondecimal integer scanning, bytes 12 through 15 store the radix,
digit and separator state, and the sticky bit. An unsigned count of
significant bits occupies bytes 16 through 19. Bytes 24 through 31
retain the leading 54 bits until the lexer rounds the integer to binary64.

During decimal scanning, bytes 12 through 14 store the decimal phase,
flags, and first significant digit offset. The counts of significant
and fractional digits occupy bytes 16 through 23. Bytes 24 through 31
store the explicit exponent magnitude. The first significant decimal
digit stays referenced until conversion to binary64.

String conversion mode 0 reads the whole numeric string. Modes 1 and 2
read a decimal or integer prefix, respectively. For an integer prefix,
the requested radix is stored at byte 35. A nondecimal radix that is
not a power of two stores the rounded binary64 accumulator at byte 24.

Tokens store their discriminant at byte 0, preceding line break flag at 1,
chunk offset at 2, source position at 4 (32 bits), source length at 8
(32 bits), and binary64 numeric value at 16. The discriminants are listed
in the `Token` enumeration in `src/syntax.rs`.

A compiler task has its discriminant at byte 0 and arguments starting at
byte 1. The task's kind determines which references it uses, including
pending instructions, source cursors, and declaration slots. Task discriminants and instruction opcodes are listed in the
`Task` and `Op` enumerations in `src/compiler.rs`.
A named function expression compiles its identifier into a text value
and a constant binding declaration. Its `PushFunction` instruction
stores the declaration and text in references three and four. The
closure captures an environment containing the binding to itself.
With an inferred name its third reference is empty and its fourth
reference supplies the name text. A class creation instruction accepts
the same name reference. An anonymous class's closing scope instruction
points back to its creation instruction in the third reference, so
the compiler can name the class before static initializers run.

An open-scope instruction points to its declarations. A module's initial
open-scope instruction also retains the instantiated environment in its
fourth reference. A close-scope
instruction points to the matching open-scope instruction. An
initialization instruction points to the declaration it initializes.
A logical branch uses its second reference as the short-circuit target
and byte 1 to select AND (0), OR (1), or nullish coalescing (2).
Byte 2 counts the saved assignment operands discarded when the branch
short-circuits.
An optional-chain gate uses its second reference as the nullish branch
target and byte 1 to mark an optional call. The end marker's second
reference identifies the terminal instruction for compiling `delete`.
Environment slots carry mutable binding cells. A closure retains its
environment after the declaring block has exited.

Evaluation phases 0 through 9 represent lexing, compilation, execution,
normal completion, a syntax error, an uncaught throw, an unresolved global
reference, an incompatible native continuation, a native work limit
violation, and a type error, respectively. Phases 10 through 13 represent
linking, linked, evaluating dependencies, and a module load error.
The active reference holds the import cursor while linking or
evaluating dependencies. Payload byte 16 contains the 32-bit task
index used to distinguish dependencies in the same traversal from
dependencies in other tasks. Phase 14 is an await continuation. Its active
reference points to the await instruction and the operand stack holds
the awaited value. Byte 3 is 0 while waiting for the reaction and 1
once the reaction releases the task. Phase 15 instantiates the module's lexical cells before
linking, and phase 16 is a module link error with the usual source offset at
byte 4. A reference error records the 32-bit source
position at byte 4. Native errors store the 64-bit binding ID at byte 8.
Phase 19 unwinds stack entries for an abrupt completion. Byte 3 holds
the exception phase or the return (20), break (21), or continue (22)
completion tag. A handler's type is catch (0), installed finally (1),
running finally (2), or loop (3). A running
finally can retain the pending return or exception while its body runs,
including during a suspension. It also retains pending loop completions.
A pending tag of zero resumes normal execution.
A switch handler (10) stores the selector operand, an optional deferred
default body, and whether a clause has started executing. The saved
lexical environment and exit instruction handle breaks after suspension.
Phase 23 validates local export aliases before module loading. The
active reference holds the current alias and the scratch reference
holds its validation frame.
Phase 24 checks the remaining asynchronous dependencies. Phase 25
waits for the module graph's evaluation revision to change. Phase 26
discovers and loads static dependencies. Phase 27 completes discovery
before the separate linking traversal begins.
Recovery phases 0 through 3 represent normal allocation, finishing a
previous collection cycle, starting and finishing a new collection
cycle, and retrying the pending operation.

A value has a one-byte tag at payload byte 7 and an eight-byte numeric
payload at byte 8. Tags 0 through 4 mean undefined, null, false, true
and Number, respectively. Numbers use IEEE 754 binary64 bits. In an evaluation record, the phase determines whether the payload
stores a syntax error offset or a thrown value.

## Native calls

An ArrayBuffer constructor retains its size conversion or buffer builder in
the native frame's third reference. For a derived constructor the second
reference holds its original construction target.
The constructor keeps the validated length at payload byte 16 while
reading and converting `maxByteLength`. The fourth reference holds the
option value when conversion is pending. Growth stages zeroed pages on
a separate list until it can link them into the buffer. Shrinking locates
the final retained page and clears any truncated bytes in it before
committing the new length. Views read bounds from the backing buffer.
Transfer moves the existing pages when the length is unchanged. With
a different length it allocates the destination and copies one page at
a time. Completion clears the source's page references and marks it
detached after the result contains all retained bytes.

Array concatenation retains the source, its captured length and index,
and the result's next index. Only present properties are copied. The
final length assignment uses the ordinary property setter, so a custom
species result can observe the assignment.

Array.prototype.toLocaleString reuses the array join record with the locale
flag set. Separator arguments are ignored and the default comma is used. Each
non-nullish element looks up `toLocaleString`, calls it with the element as
the receiver and no arguments, and converts the result to a string before
copying it to the output. The join phases 6 and 7 retain the element across
the method lookup and call. Object.prototype.toLocaleString looks up and calls
`toString` on the original receiver without boxing.

A typed-array constructor retains the original construction target
and its current numeric conversion cursor in the native frame.
When constructing a view, it saves the validated byte offset at
payload byte 16 before converting the optional element count.
For iterable input, construction collects the yielded values before
converting them. Array-like input captures its length and converts each
element when read. Typed-array input tracks the source and destination
pages. Equal element types copy the bytes directly. Different types
read and convert one element per step.
An indexed assignment keeps its original right-hand value on the
operand stack during numeric conversion. The resume instruction
references the view and records the 32-bit index at payload byte 16.
The all-ones index denotes an invalid integer index. The buffer bounds
are checked after the conversion.
An indexed property definition checks the initial bounds and
descriptor attributes before starting conversion. Its byte access
cursor uses the view bounds after conversion.
Typed-array mapping constructs and checks the species result before
the first callback. Each mapped value is passed through an indexed
assignment, which preserves conversion progress even if the result
buffer changes during the callback.
Typed-array filtering keeps each selected element before looking up
the species constructor. The saved list supplies the selected count to
the constructor and retains the remaining elements while storing them.
Typed-array `set` uses saved page cursors for typed-array sources.
When both views share a buffer, it clones the source range before
writing. Array-like sources use the captured length and read and
convert each element in order.
Typed-array filling captures its initial range before conversion and
checks the view again before writing. Each step fills at most one page
with the converted element value.
Typed-array subarrays pass the original backing buffer and computed
byte offset to the species constructor. A length-tracking source
with an undefined end omits the element count.
Typed-array slicing constructs the species result before copying,
then checks the current source bounds. Equal element types preserve
the source encoding. Overlapping views retain forward read and write
order.

A DataView constructor or numeric method retains pending arguments and
the converted position during coercion. A derived DataView construction
retains its original constructor in the native frame's second reference.
Numeric reads and writes walk
the shared buffer pages under the evaluation budget. The final transfer
copies at most eight bytes across at most two adjacent pages and applies
the saved byte order.

An object integrity operation stores its target in the argument list
and its current array item or named property in the third reference.
Byte 34 records whether it has started scanning indices (1) or named
properties (2). Namespace operations use that reference for the
namespace key and binding traversal.

A global name stores its entry type at byte 0, with native binding (0)
or embedded value (1). Its name length is a 32-bit word at byte 4. A
native global stores its 64-bit binding ID at byte 8. An embedded
primitive stores its numeric payload at byte 16 and its value tag at
byte 24. An embedded object points to the interpreter-owned object
rather than to a host handle.

The name resolution, assignment, and property lookup opcodes store a chunk offset at
byte 1, a 32-bit name length at byte 16 and a 32-bit source position at
byte 24. Name resolution uses byte 2 to distinguish a bare identifier
inside `typeof`, where an unresolvable reference yields undefined.
A numeric update stores the reference slot count at byte 1 and the
postfix flag at byte 2. It converts the original value, then updates a
Number directly or pushes a unit for the next BigInt arithmetic
instruction. A postfix update keeps the converted original underneath
the reference until the write completes.
Parameter bindings hold their argument values during scope setup. The
bind-parameter instruction initializes a binding identified by its
declaration in the second reference. The third reference, when present,
skips the default expression if the argument was supplied and defined.
Accessor callbacks use normal call instructions. A getter result instruction
uses the receiver operand in the second reference when the result is used
as a method. A setter callback's return value is discarded, leaving the
assigned value on the operand stack.
The descriptor-field instruction stores the suspended native frame in its
second reference and the property definition state in its third reference.
The coercion-result instruction stores the suspended native frame or
operator continuation in its second reference and primitive coercion
state in the third. Byte 1 distinguishes a
conversion method's result (0) from a method getter's result (1).
The computed property-name instruction can suspend with a string-first
coercion state before the property's initializer runs.
The own-value result instruction stores a suspended native frame and
enumeration state in its second and third references.
The bind-result instruction stores the suspended native frame in its
second reference and resumes bound-function metadata lookup after an
own-length check, length read, or name read.
Object and class property definition instructions use byte 3 for the
definition type (0 for a data property, 1 for a getter, and 2 for a setter).
The start-iteration instruction uses byte 1 for key enumeration. A key
iterator collects an owner's own names, skips previously visited names,
and checks the current descriptor before yielding an enumerable name.
Operand byte 0 identifies a scalar, native function, built-in
namespace, built-in function, JavaScript function, promise, or module
namespace, ordinary object, string, weak reference, or finalization registry, ArrayBuffer, typed array, ordinary array, error object, or symbol with tags 0 through 16, excluding reserved tag 9. A native function stores its 64-bit binding ID at byte 16. A built-in
namespace or function uses byte 1 for its discriminant, defined in
`src/intrinsic.rs`. Fixed-arity Math functions use operand byte 3 for
the index in the method table in `src/math.rs`. The call opcode stores a 32-bit argument count at
byte 20. An array operand with byte 6 set holds a completed spread
argument ready for the native frame to gather.

Native frame phases 0 through 17 represent gathering arguments, finding a
candidate name, comparing the names, running the bound implementation,
finding the JavaScript function selected for a callback, stepping a
built-in, entering a JavaScript function, returning from that function,
reserving a host completion and promise before invoking the host binding,
processing generated code, following an imported binding, creating the
receiver for a JavaScript constructor, gathering a spread argument,
looking up a name on the global object, binding an explicit receiver,
preparing array-like arguments for an apply call, creating a bound function,
and preparing its arguments for invocation.
Phase 18 prepares the receiver when constructing through `Object` with
an explicit target. Phase 19 reads the array-like argument list for
`Reflect.construct`. The second reference can hold the original constructor
target as a function record or constructor operand.
The phase occupies
byte 0. Bytes 1 and 2 hold source chunk offsets during name lookup. Byte 1
holds the subtype or direct eval flag during built-in calls. For pending
bound-function metadata, byte 34 holds the bind stage, bytes 8 through 15
hold the bound-argument count or final length bits, and bytes 16 through
23 hold the bound-argument cursor. Byte 3 records callback
completion, where tags 0 through 3 represent no result, return, throw and
an invalid callback argument. Byte 4 holds a 32-bit argument index or
remaining count, and byte 8 holds the 64-bit binding ID. Bytes 16 through 31 hold portable continuation
bytes supplied by the native implementation. Built-in calls store the
16-bit operation identifier at byte 32. A variadic Math operation stores
its current argument in the third reference and its numeric string or
primitive coercion state, when active, in the fourth. The accumulator occupies byte 16
as binary64. `hypot` stores the scale at byte 16 and its normalized sum
of squares at byte 24. A fixed-arity Math operation stores the method
index at byte 1, the argument index (0 or 1) at byte 34, and a pending
numeric string or primitive coercion state in the third reference. While converting its
second argument, byte 16 holds its first argument as binary64. All active arguments are
represented as operand slots. The result slot is reserved before invoking
the native implementation, so committing a returned value requires no
additional allocation.

## Module loads

An import holds a state label at payload byte 0. Tags 0 through 3
represent unrequested, waiting for the host, loaded, and failed. Tag 4
is a named import under construction in the compiler. Byte 24 distinguishes
a static import (0) from a dynamic import (1).
Byte 2 records normal loading (0) or a load reissued after restoring a snapshot (1).
Byte 3 records whether a request has been dispatched to an adapter.
The 32-bit source position is at byte 8.
The 64-bit request ID starts at byte 16. Restoration makes outstanding
requests eligible for dispatch in restore mode. Requests in the ready
queue already have a host result and keep that result across restoration.

A promise has state 0 (pending), 1 (fulfilled), or 2 (rejected).
A fulfilled promise or a promise rejected by a guest value carries the
operand type at byte 2, subtype at 3, and method subtype at 6. The value
and binding ID use the ordinary operand payload offsets. Implicit
rejections carry the evaluation error phase at byte 1 and the error
payload at bytes 4 through 15. Pending host completions remain linked
from the root across restoration. The host controls if or when to
repeat the associated operation.
The dynamic import opcode consumes an evaluated operand from the stack
and replaces it with the import promise. The lexical code
owner supplies the referrer identity even inside a function invoked
from another module. Generated code inherits this identity at creation.

Pending promises retain their reactions in registration order. Settlement
appends the entire list to the pinned ready queue. A callback runs as a
task and forwards its return value or rejection to the destination
promise. Await reactions mark their task eligible and make it the next
task selected from the parked list.
`Promise.prototype.finally` runs its callback without arguments and
waits for its returned promise. Successful completion forwards the
original fulfillment or rejection. Failure forwards the new rejection.

An executor runs in the activation created by its constructor call.
Its resolving functions both reference the new promise. Byte 4 of a
pending promise records whether one of these functions has started
adopting another promise. Either resolving function can escape the
executor and retain this state.

A declaration stores flags at byte 0 for constant (bit 0), exported
(bit 1), imported (bit 2), parameter (bit 3), catch binding (bit 4),
hoisted function (bit 5), and a var-scoped function declaration (bit 6).
Bit 7 marks an async function declaration.
Byte 1 is the local name's chunk offset,
and bytes 4 and 8 hold its 32-bit length and position. An imported
declaration also stores the remote chunk offset at byte 2 and the remote
name's 32-bit length and position at bytes 12 and 16. Its linked binding
is the same mutable cell accessed by the exporting module. A namespace
import has zero remote-name length and obtains its namespace from the
import record's target. Byte 3 marks a hidden re-export declaration.
A parameter
stores its 32-bit argument index at byte 20. The scope setup frame stores
the operation at byte 0, a lookup-active flag at byte 1, and a 32-bit
remaining argument count at byte 4.

Opening a scope initializes its hoisted function cells with closures
capturing the new environment. Module scope setup runs before linking
dependencies, making exported function cells available in cycles.
Lexical `for` loops with mutable declarations clone the binding cells
one at a time before the first test and before each update. The loop
handler points to the current iteration's environment.

An export lookup stores its phase at byte 0, the original chunk offset
at byte 1, the comparison offsets at bytes 2 and 3, and the 32-bit total
and remaining lengths at bytes 4 and 8. The phases scan candidates (0),
compare bytes (1), follow a binding for a namespace read (2), and check
for a circular binding before linking an import (3). The cycle check
stores its remaining hop limit at byte 16 and retains the original
binding in the third reference.

## Strings

String case conversion uses the default Unicode 16.0.0 mappings,
including expansions and contextual final sigma. The locale variants use
the same default mappings in the absence of ECMA-402. The generated
tables and their inputs stay pinned across supported targets.
[Unicode 16.0.0 character database](https://www.unicode.org/Public/16.0.0/ucd/)

`String.prototype.normalize` performs the four Unicode 16.0.0 normalization
forms, including Hangul decomposition and composition, canonical ordering,
compatibility decompositions, and full composition exclusions. The generated
decomposition, combining-class, and composition tables are checked against
the pinned UCD checksums by `tools/generate-unicode-normalize.py` and carry the
Unicode license in `docs/unicode-license.txt`. Normalization advances through
one input code point, decomposition point, mark insertion comparison, or mark
emission per step. Combining marks are inserted into a stable canonically
ordered linked list, and composition removes composed marks before the
starter and remaining marks are emitted. All cursors, pending points, and
mark links live in heap records so a snapshot can resume any phase.

`String.prototype.localeCompare` converts both operands to strings in order
and compares their NFD normalizations lexicographically by code point. This
implements the ECMA-262 implementation-defined total order and recognizes
canonical equivalence without ECMA-402 or `Intl`. The reserved locale and
options arguments are neither read nor coerced. The two normalization states
and the comparison cursor are retained in the comparison record across
budget pauses and restoration.

Strings encode each UTF-16 code unit independently using its one-, two-,
or three-byte UTF-8 form. A surrogate code unit uses its three-byte form.
A supplementary character uses the independent encodings of its two
surrogates. The representation preserves lone surrogates.

URI conversion advances the input cursor after appending one code point
or preserved escape. A step handles at most four percent-encoded octets.

The string builder stores its scanner phase at byte 0, the input chunk
offset at 1, the hex digit state at 2, and a raw-copy flag at 3. The
remaining byte count and partial code point are 32-bit words at 4 and 8.
The output is a string and a chain of ordinary source chunks.

## Generated code

Generation modes 0–3 mean direct eval, indirect eval, a function
constructor, and `JSON.parse`. A generation record progresses through lexing
(0), scanning the directive prologue (1), and compilation (2).
Function constructors first gather parameter source from the argument
list (3) and lex the parameter source (4). The body is scanned for the
strict directive, then the compiler binds the parameters before
compiling the body.
`JSON.parse` uses the JSON lexer and skips the directive prologue.
The compiler context selects module (0), eval script (1), function
body (2), JSON module (3), or standalone JSON value (4) semantics.
When a live function was compiled at runtime, its
code owner retains the source and instruction graph. An eval activation
stores its current completion value in the parent frame's result operand.

## Private class elements

The compiler retains references to class body scopes while checking
private names. It visits one declaration or advances a text comparison
at a time. Class body scope setup creates a fresh internal key for
each private name every time the class evaluates. Paired accessors share
one binding. Closures capture those bindings. Direct eval checks private
names in its calling environment after checking declarations in any
nested classes. Static private methods are installed on the constructor
before static fields and blocks run.
For an instance, construction installs the saved methods and accessors
before proceeding to the fields. Private elements use internal keys
in the receiver's own property list. A Proxy receiver keeps its private
elements in the optional private property store in its third reference,
so proxy handlers do not observe them. Public fields defined on a Proxy
invoke its define trap through the property definition continuation.
Property enumeration and integrity checks skip private keys.

## Regular expressions

A literal compiles during source compilation. Its instruction references
the ready program and allocates a fresh instance on each evaluation.
RegExp compilation retains the current input position and the open
group stack. A match retains the next instruction, input position,
saved alternatives, repetition state, and capture history. Each
alternative can restore the capture history at its own position.
Scoped flag groups pass their effective case, line, and dot settings
to the instructions they compile.
The compiler checks decimal backreferences after it knows the capture
count. Matching a backreference resumes through capture events and
compares its input against the saved capture cursor one point at a time.
A lookahead saves its entry position as a fallback. Once its body matches,
it restores that input position, discards the body's alternatives, and
retains the new captures only for a successful positive assertion.
Result construction scans capture events and copies input in separate
steps. It walks the captured values again to populate the named capture
properties and their corresponding index pairs. The compiler can suspend
inside a group name, while checking that two groups with the same name
belong to separate alternatives, or while resolving a named backreference.
The native operation retains these records across calls to
guest property accessors and primitive conversions.
The constructor retains its original pattern across `Symbol.match`,
constructor, source, and flags lookups and converts the resulting values
in order.
`RegExp.escape` retains a code point cursor and output writer.
`RegExp.prototype.toString` retains the converted pattern while it
obtains and converts the flags, then copies both strings into its output.
`RegExp.prototype[Symbol.search]` retains the match result and original
`lastIndex` while it compares and restores the index. String search can
suspend while looking up a supplied symbol method, creating a fallback
expression, or invoking the method.
`RegExp.prototype[Symbol.match]` retains the global result array and can
suspend while reading and converting flags, executing a match, or
advancing the input position after an empty match.
RegExp replacement collects match objects before reading their captures,
calling the replacement function, or expanding substitution templates.
The renderer retains its input and output cursors across those calls.
RegExp splitting retains the derived matcher across species construction,
sticky matching, and guest property reads. Separate source cursors track
the next search position and the piece currently being copied.
RegExp match-all setup copies the original `lastIndex` into a derived
matcher. Each iterator retains that matcher and its input between steps.
A stack handler closes the iterator if a property read, conversion, or
guest call throws during `next()`.

## Weak references

A weak reference targets an object or unregistered symbol until the
collector clears its first reference. WeakRef and FinalizationRegistry
instances store their explicit prototype and own properties on the same
record, so ordinary property operations, sealing, and subclass
prototypes survive restoration. A JavaScript job keeps targets returned
by `WeakRef.deref()` and targets supplied to the constructor alive for
the duration of that job. A budget pause preserves this list. An await
or job completion clears it. A suspended weak operation also preserves
the target it has already obtained and its cursor through the
kept-object list. Constructor prototype lookups and kept-object scans
resume from their saved instruction state.

A finalization registration is registered (0), queued (1), or removed
(2). Targets and unregister tokens can be objects or unregistered
symbols. When collection clears a registered target, the first
reference becomes the queue link. The pinned cleanup queue owns
eligible work until a normal evaluation tick schedules the callback. An
unregister operation can remove an entry before the scheduler invokes
it. A removed entry can remain in the queue with only its next link.

## Array buffers

Typed arrays share their backing buffer's page chain. Multi-byte
elements use little-endian bytes. Element discriminants are defined by
`Element` in `src/buffer.rs`. Buffer creation and indexed access keep
their current page and offsets in resumable records. A buffer becomes
visible to JavaScript after its pages have been allocated.
Typed-array constructors and their prototypes are shared by all views
in a realm. Instance accessors read the view and its current backing
buffer. Named properties use the ordinary property list.
Typed-array joining captures the view length before separator
conversion. If the view changes during that conversion, unavailable
elements contribute empty fields to the output.
ArrayBuffer slicing captures the source length before converting the
range and calling the species constructor. After checking both buffers
it skips source pages one at a time and copies at most one page span
per step. The saved cursors track independent offsets into the two
page chains.

An ordinary array stores items in index order and records its length
separately. Holes have no item record. A native array append retains
its unprocessed argument cursor between ticks. Length reduction deletes
one occupied index per step until the new length can be committed.

## `instanceof` dispatch

Kind 240 stores `Symbol.hasInstance` dispatch state: an operand pair for the
constructor and value, optional handler or prototype and current prototype
walk operands, the saved operand-stack continuation in the fifth reference,
phase at byte 0, and mode at byte 1. Opcode 245 (`InstanceOfValue`) resumes
property reads, handler calls, and proxy prototype walks.

Opcode 246 (`SetPrototype`) implements the object literal `__proto__` property
definition. It is atomic: it reads the top expression value, updates the object
literal beneath it when the value is an object or null, and leaves that object
on the operand stack. Opcodes 247 and 248 (`StringNormalizeValue` and
`StringCompareValue`) resume string conversions for normalization and locale
comparison. Opcode 255 (`ProxyIntegrityResult`) resumes proxy integrity trap calls with
the native frame and proxy-integrity state references.

## Eval completion control flow

Kinds 244 and 245 hold inline completion values on the saved operand stack
and in pending `break` or `continue` completions. Their first reference is
the previous stack slot or branch target instruction, followed by the value
target and optional method receiver. Byte 0 is 255 for an empty value, in
which case the value references are empty. Opcodes 249 through 252 push an
empty or undefined completion frame, set the nearest completion to
`undefined`, merge a non-empty completion into its enclosing frame, and pop a
completion frame. Branch completions retain their value through `finally`,
iterator closing, and snapshots.

## Restoration

Restoration validates the header, lengths, kinds, reference targets and
snapshot registration list. The destination must have room for all slots.
Restoration rebuilds the free list and starts with an idle collector. Capture
during sweeping may omit unreachable slots identified by the collector.
Previously cleared weak edges stay cleared. Host handles expire across
restoration. The host can reacquire handles through snapshot registrations.

When the heap is full, restoring after every small step can repeatedly
restart collection before it frees any slots. To allow progress, keep
stepping the same interpreter between restores. Starting with more memory
can avoid this situation. Restoring a stalled snapshot into a larger
buffer alone may still leave collection pending.
