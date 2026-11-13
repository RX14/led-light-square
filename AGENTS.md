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
