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
- RTT capture over a piped `cat` silently runs against a cooked tty: the
  kernel line-buffers the binary stream (only newline-delimited scraps ever
  arrive) and mangles bytes (icrnl/ixon). Sparse traffic looked like an
  intermittent instrument; it was the tty. defmt-print sets the port raw only
  when the port is its own stdin (its `serial` subcommand); piping defeats it.
  Rule: use defmt-print normally — `defmt-print serial <port>` owns the port
  and sets it raw. If piping is unavoidable, `stty -F <port> raw -echo -icanon
  -ixon -icrnl` first.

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
- The BMP's GDB connection is single-attach and session-shaped: a second
  connection freezes at the handshake, and killing a session that is attached
  and continuing latches the BMP's DTR low — after that the BMP discards
  every reply and all connects hang. Recovery is a DTR pulse (TIOCM ioctl) or
  a BMP power cycle. Rule: one connection at a time, `detach` to end a
  session; if the port goes silent anyway, re-sync DTR before debugging
  anything else.
- An on/off correlation across two builds looked decisive for a one-line
  change blamed for an instrument dying; the confound (whether a live session
  existed) moved with it, and a live register flip with everything else fixed
  exonerated the line. Rule: correlation with uncontrolled instrument state is
  a hypothesis; flip the suspected variable live.
- Flash writes at 1 MHz failed 7/7 while the core was executing and succeeded
  7/7 against a parked core (plus 1/1 mid-boot); the failure is "Error
  writing data to flash" mid-`.text`, leaving a partial image that parks the
  chip in HardFault — which is why the immediate retry works. One 500 kHz
  write succeeded against a running core (n=1). Rule: the first write is a
  freebie; retry before theorizing. Mechanism unproven: halting first did not
  reliably help.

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
- Reading rule before touching a peripheral: the entire chapter, plus the
  first 10 pages of registers, in order — no skips, no grep-hopping between
  register tables.

## Logging

- Levels: `info` = a received command and other events; `debug` = how we got
  there (the path that produced the event); `trace` = anything spammy enough to
  make the log hard to read (the 100 Hz tick stream). `warn`/`error` =
  wrongness.
- Compile with `debug` when debugging; the standing default is `info`.
- Never invent info just to log: only what is already computed, and no added
  complexity due to logging. ISRs may log too — just be careful.

- Don't log conditionally — log the value always, so a null result is visible;
  silence is ambiguous.

## Testing

- Any wire timing under test must be injected in gateware: host-side sleeps
  carry USB and process jitter the same size as the bit periods being
  measured, and the conclusions drawn from them are void. The owner of the
  bit clock generates the stimulus.

- The BMP keeps the RTT *configuration* across GDB sessions, not the
  *pumping*: search, drain and forwarding run only inside a connected session
  with the target running. A silent targ port while `monitor rtt` reports
  "enabled, found" is an unattended BMP, not a broken one — silence says
  nothing about firmware until a live session is verified. Bare `monitor rtt`
  is status only and lags the search (which runs on the poll timer): status
  right after `enable` reads "not found" because nothing has searched yet;
  `monitor rtt` `detect` is the synchronous verdict. While a session is
  attached and armed, polling halts the CPU repeatedly (halting I/O) —
  measured: with the timing bug fixed, that alone corrupts ~20% of bus
  responses; the identical build with the reader off runs 50/50.
  Wire-integrity measurements need the reader off; functional logging is fine.
  And the state is invisible and persistent, so check `monitor rtt` before
  trusting what an instrument is doing.

## Critical sections

- `critical_section::with` masks interrupts for its whole duration, so real
  computation inside one silently delays ISR-driven timing. The lighting tick
  ran the mixer's soft-float math inside its state lock: up to 121 us of
  masked interrupts stretched the bus bit engine's bits (0.6 of a bit period)
  and corrupted ~20% of responses at random. Moving the computation outside
  the lock took the identical run from 39/50 answered to 50/50. Rule: a
  critical section covers state access — compute outside, copy results in.

## Panics

- Panics are allowed only where the only sensible response is a watchdog
  reset. Everything else either does something safe (possibly nothing) or
  returns an error.
