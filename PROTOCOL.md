# LED Light Square — Tile Bus Protocol

## Electrical

- Single wire, 3.3V logic, idle high (held by a pull-up on the controller board).
- Asynchronous serial, 8N1, 4800 baud.
- One driver at a time. Devices drive the bus only while transmitting; at all
  other times their pin is high-Z.
- Every message ends with a stop bit (driven high) before the driver
  releases. Within a message, bytes stream back-to-back: the stop bit width
  and any idle before the next start bit never exceed 1.5 bit periods.
- Between messages, the bus sits undriven for at least 10 bit periods. This
  is what makes message boundaries detectable by silence alone. A reply is a
  message like any other and follows its request after the same silence.

## Framing

```
request:   dest u8 | cmd u8 | args ...     | crc8
response:  src  u8 | cmd u8 | payload ...  | crc8
```

- `dest` / `src`: device id (u8). Boards boot with id 0.
- A response's `cmd` is its request's `cmd` with the top bit set (0x80).
- CRC-8, polynomial 0x07 (x^8 + x^2 + x + 1), init 0x00. Detects all
  odd-weight error patterns and all bursts up to 8 bits.
- A device responds only to requests addressed to it, and only when the
  request's CRC is valid.
- The response must begin within 50 ms of the command's stop bit. If none
  does, or the response fails its CRC, the controller re-sends the command.

## Domain terms

- **target** — the value the current command is heading for.
- **current** — the value the panel is delivering right now.
- **base** — the PWM count at zero LED current.
- **range** — the PWM counts to full channel current.

## Units

Every value field is u16; multi-byte values are little-endian (least
significant byte first). The commit hash is a 160-bit value, sent the same way.

| quantity    | unit |
|-------------|------|
| brightness  | perceptual level, 0–65535 = 0–100% of panel peak output at any colour |
| CCT         | centimireds (15385 = 6500K, 37037 = 2700K) |
| ticks       | 100 ms (0 = jump; maximum ≈ 1.8 h) |
| temperature | centikelvin |
| voltage     | millivolts |
| base        | PWM counts |
| range       | PWM counts |

## Commands

| op   | name            | request               | response                                     |
|------|-----------------|-----------------------|----------------------------------------------|
| 0x01 | SET_BRIGHTNESS  | target u16, ticks u16 | status u8                                    |
| 0x02 | SET_CCT         | target u16, ticks u16 | status u8                                    |
| 0x03 | SET_CAL_6500K   | base u16, range u16   | status u8                                    |
| 0x04 | SET_CAL_2700K   | base u16, range u16   | status u8                                    |
| 0x10 | GET_FW_VER      | —                     | commit hash 160-bit                          |
| 0x11 | GET_BRIGHTNESS  | —                     | current u16, target u16, remaining_ticks u16 |
| 0x12 | GET_CCT         | —                     | current u16, target u16, remaining_ticks u16 |
| 0x13 | GET_TEMP        | —                     | centikelvin u16                              |
| 0x14 | GET_VLED_V      | —                     | mV u16                                       |
| 0x15 | GET_2700K_V     | —                     | mV u16                                       |
| 0x16 | GET_6500K_V     | —                     | mV u16                                       |
| 0xF0 | SET_ID          | id u8                 | status u8                                    |

## Status codes

| code | meaning |
|------|---------|
| 0    | OK      |
| 1    | CCT out of range (SET_CCT target outside 15309–36695 centimireds) |
Further codes are defined during implementation.
