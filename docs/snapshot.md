# Snapshot format

Version 1 is an implementation format for this development version of Emplace
JS. A snapshot contains an explicit little-endian encoding of state. All
offsets below are byte offsets. Reserved bytes must be zero.

## Header

| Offset | Width | Meaning |
| ---: | ---: | --- |
| 0 | 8 | Magic bytes `45 4d 50 4c 4a 53 00 00` |
| 8 | 4 | Format version, currently 1 |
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
| 1 | Root | Snapshot registration list, entry evaluation | |
| 2 | Host handle | Object | 64-bit handle serial |
| 3 | Snapshot registration | Object, next registration | 64-bit snapshot key |
| 4 | Object | | |
| 5 | Weak edge | Target (weak) | |
| 6 | Source | Next source chunk | Byte count at 0, UTF-8 bytes from 1 |
| 7 | Lexer | Input cursor, first token, last token, token start cursor | Lexer state |
| 8 | Token | Next token, source cursor | Token state |
| 9 | Compiler | Current token, first instruction, last instruction, top task | |
| 10 | Compiler task | Next task, pending branch, loop start | Task state |
| 11 | Instruction | Next instruction, branch target | Opcode at 0, value |
| 12 | Evaluation | Full source, active phase, operand stack, entry instruction | Phase at 0, memory recovery phase at 1, error offset at 4 or thrown value |
| 13 | Operand | Next operand | Value |

## Evaluation state

The lexer stores its mode at payload byte 0, current and starting chunk
offsets at 1 and 2, the preceding line break flag at 3, a 32-bit current
source position at 4, and a 32-bit token starting position at 8. Bytes
12 through 19 hold the current identifier prefix or punctuator. Bytes
24 through 31 hold the binary64 numeric accumulator. The lexer mode
discriminants are defined in `src/syntax.rs`.

Tokens store their discriminant at byte 0, preceding line break flag at 1,
chunk offset at 2, source position at 4 (32 bits), source length at 8
(32 bits), and binary64 numeric value at 16. The discriminants are listed
in the `Token` enumeration in `src/syntax.rs`.

A compiler task has its discriminant at byte 0 and arguments at bytes 1
and 2. Task discriminants and instruction opcodes are listed in the
`Task` and `Op` enumerations in `src/compiler.rs`.

Evaluation phases 0 through 5 represent lexing, compilation, execution,
normal completion, a syntax error and an uncaught throw, respectively.
Recovery phases 0 through 3 represent normal allocation, finishing a
previous collection cycle, starting and finishing a new collection
cycle, and retrying the pending operation.

A value has a one-byte tag at payload byte 7 and an eight-byte numeric
payload at byte 8. Tags 0 through 4 mean undefined, null, false, true
and Number, respectively. Numbers use IEEE 754 binary64 bits. In an evaluation record, the phase determines whether the payload
stores a syntax error offset or a thrown value.

Restoration validates the header, lengths, kinds, reference targets and
snapshot registration list. The destination must have room for all slots.
Restoration rebuilds the free list and starts with an idle collector. Capture
during sweeping may omit unreachable slots identified by the collector.
Previously cleared weak edges stay cleared. Host handles expire across
restoration. The host can reacquire handles through snapshot registrations.
