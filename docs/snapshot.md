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
| 1 | Root | Snapshot registration list | |
| 2 | Host handle | Object | 64-bit handle serial |
| 3 | Snapshot registration | Object, next registration | 64-bit snapshot key |
| 4 | Object | | |
| 5 | Weak edge | Target (weak) | |

Restoration validates the header, lengths, kinds, reference targets and
snapshot registration list. The destination must have room for all slots.
Restoration rebuilds the free list and starts with an idle collector. Capture
during sweeping may omit unreachable slots identified by the collector.
Previously cleared weak edges stay cleared. Host handles expire across
restoration. The host can reacquire handles through snapshot registrations.
