# Project learnings — mistakes and hard-won facts

Mistakes and hard-won facts from the bench. **When a new major learning or
mistake lands, append it here in the same session** — same standard as the
entries below: the mistake, the mechanism, the rule. Terse; this is a guardrail
file, not a diary. Design insights that aren't obvious from the code belong in
module-level doc comments of the real firmware, not here.

## Instrumentation

- Logging inside a timing-critical ISR corrupts the measurement. defmt-rtt can
  stall (full ring) and the trace sat between level-compute and pin-write — the
  "glitches" and short bit-periods in the VCD were our own logs. Rule: in an
  ISR, drive the pin first, bookkeep/log after. Distrust anomalies that only
  appear under instrumentation.
- defmt placeholders must be typed (`{=u32}`); a bare `{}` with an integer
  compiles and silently desyncs the decoder (garbage output, no error anywhere).
  Blame your own format strings before the tool.
- Instruments can lie by omission: the Glasgow analyzer looked broken for hours
  — my 5s kill timeout was cutting off its ~30s bitstream synthesis. Verify an
  instrument against a known signal before distrusting it or theorising.

## Timers (MSPM0 TIMx, SLAU847F §28.2.2)

- Counting direction and event source are a *pair*: canonical is down-counting +
  ISR-on-zero, or up-counting + ISR-on-compare. Up+zero leans on the hardware's
  exotic corner (that's how the frame bug happened).
- Up-counting REPEAT=1 fires a phantom zero event one tick after enable (the
  enable's load-to-zero satisfies "a load event is followed by a zero at the
  next advance condition"). Down-counting pairs zero→load: no phantom, first
  event one counted period after enable. Measured on our chip: up mode shows a
  ~2-count counter-phase step between first and steady-state ISR entries; down
  mode's phases are identical.
- Keep the enable→first-event behavior in mind whenever timing leans on it;
  measuring it is cheap when the hooks exist (it decided the whole bit engine),
  but it's a thing to have in mind, not a ritual.

## Bench

- Glasgow system install stays pristine; patched applets run from a scratch copy
  via PYTHONPATH shadowing (delete `glasgow.egg-info` or entry points vanish).
- The `uart` applet forces an RX pull-up: against the tile's 52.3k series R it
  starves lows. Patch it out when tapping the tile bus.
- 52.3k source = overdamped — ringing is not a hypothesis worth having.
- Tile ROSC measured ~2.4% fast @ 4800 baud against the Glasgow crystal.

## IOMUX (pin mux)

- `pincm` in the chip metadata is the datasheet's 1-based register *number*;
  the PAC's `IOMUX.pincm(n)` indexes from 0 (the HAL's `gpio_pincm()` subtracts
  1). Hardcoding the metadata value as the index — done in the first bring-up
  and AGAIN in the echo demo — silently configures a different pad: the target
  pin still receives (the HAL muxed it) but never drives, which reads exactly
  like a dead wire or a dead pad. Rule: take the index from `pin.pin_cm()`,
  never from the metadata, and never assume a PA_n ↔ PINCM[n] correspondence
  (that same assumption produced the wrong pad guesses in bring-up).

## Comm window (half-duplex TX/RX)

- A response started while the sender is still transmitting (a valid frame
  *prefix* — the demo's length cap invented a boundary mid-transmission)
  collides on the wire. That collision is survivable: the echo is corrupted and
  the state machine recovers. What made it look like an "unrecoverable wedge"
  was `debug_assert!(!busy())` in the respond path — a debug build PANICKED the
  moment the collision left the receiver mid-byte (BUSY=1), and panic-probe
  parks the chip in a HardFault_ loop. Rule: asserts on conditions the outside
  world can produce are landmines; log-and-continue. And when the bench goes
  totally silent, attach GDB and read the PC first — a loaded ELF names the
  panic site in one backtrace, before any theory about the bus.
- `monitor reset` is a no-op on this SWD wiring (no SRST line). The flash
  ritual's `load` is what actually restarts the core, as does a power cycle.
  A panicked chip is therefore a brick until reflash — budget accordingly.

## TRM (SLAU847F)

- The reference manual has real doc bugs: the UART STAT flag table is garbled
  (RXFE/TXFE descriptions contradict themselves), and the TIMx PDBGCTL
  "Reset = 00000000h" is wrong — silicon resets to 0x03 (verified on an
  untouched timer, and the only HAL write site sets FREE on its own timer
  only). Rule: cross-check register reset values with a readback before
  relying on them; a one-line TRM claim is not ground truth.
