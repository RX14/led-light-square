//! The lighting state: two ramps and the task that turns them into output.
//!
//! A ramp moves a value toward its target over a duration counted in ticks of
//! 100 ms, taking one step every 10 ms. Brightness runs 0..1 (L*/100 of panel
//! max), colour runs in mireds; both channels use the same ramp.

use core::cell::RefCell;

use critical_section::Mutex;

use crate::error::Error;

/// One channel of the lighting state.
pub struct Ramp {
    target: f32,
    commanded: f32,
    /// 10 ms updates left: wire ticks * 10. Zero means settled.
    steps: u32,
}

impl Ramp {
    const fn new(value: f32) -> Self {
        Ramp {
            target: value,
            commanded: value,
            steps: 0,
        }
    }

    /// Move to `target` over `ticks` * 100 ms. Zero ticks is a jump.
    pub fn set(&mut self, target: f32, ticks: u16) {
        self.target = target;
        self.steps = ticks as u32 * 10;
    }

    /// One 10 ms update.
    pub fn tick(&mut self) {
        if self.steps == 0 {
            self.commanded = self.target;
        } else {
            self.commanded += (self.target - self.commanded) / self.steps as f32;
            self.steps -= 1;
        }
    }

    /// Commanded value, target, and the 100 ms ticks left to get there.
    pub fn state(&self) -> (f32, f32, u16) {
        (self.commanded, self.target, ((self.steps + 9) / 10) as u16)
    }
}

/// Both channels together: what the tick advances and commands mutate.
pub struct Lights {
    brightness: Ramp,
    cct: Ramp,
}

impl Lights {
    /// Both channels settled at the given values.
    pub const fn new(brightness: f32, mireds: f32) -> Self {
        Lights {
            brightness: Ramp::new(brightness),
            cct: Ramp::new(mireds),
        }
    }

    /// One 10 ms update: advance both ramps and return their values.
    pub fn step(&mut self) -> (f32, f32) {
        self.brightness.tick();
        self.cct.tick();
        (self.brightness.state().0, self.cct.state().0)
    }

}

static LIGHTS: Mutex<RefCell<Lights>> = Mutex::new(RefCell::new(Lights::new(0.0, 0.0)));

pub fn set_brightness(target: f32, ticks: u16) {
    critical_section::with(|cs| LIGHTS.borrow(cs).borrow_mut().brightness.set(target, ticks));
    defmt::info!("set: brightness {=f32}, {=u32} ticks", target, ticks as u32);
}

pub fn set_cct(target: f32, ticks: u16) -> Result<(), Error> {
    if let Err(e) = super::mixer::check_cct(target) {
        defmt::warn!("set: cct refused, target {=f32} mireds", target);
        return Err(e);
    }
    critical_section::with(|cs| LIGHTS.borrow(cs).borrow_mut().cct.set(target, ticks));
    defmt::info!("set: cct {=f32} mireds, {=u32} ticks", target, ticks as u32);
    Ok(())
}

pub fn brightness_state() -> (f32, f32, u16) {
    critical_section::with(|cs| LIGHTS.borrow(cs).borrow().brightness.state())
}

pub fn cct_state() -> (f32, f32, u16) {
    critical_section::with(|cs| LIGHTS.borrow(cs).borrow().cct.state())
}

/// The 10 ms loop: lighting state to drive fractions to PWM registers.
#[cfg(target_os = "none")]
#[embassy_executor::task]
pub async fn run(mut wdt: embassy_mspm0::wwdt::Watchdog) -> ! {
    use embassy_time::{Duration, Instant, Ticker};

    /// Maximum rate at which the temperature handed to the mixer may move.
    const TEMP_SLEW: f32 = 0.2; // K/s

    let mut ticker = Ticker::every(Duration::from_millis(10));
    // Starts at the derate knee: below it the derate factor is flat, so a
    // cold boot is unaffected while the limiter converges.
    let mut limited = 95.0;
    let mut last = Instant::now();
    defmt::info!("lighting task: started");
    loop {
        ticker.next().await;

        let (brightness, mireds) = critical_section::with(|cs| LIGHTS.borrow(cs).borrow_mut().step());
        let raw_temp = crate::measure::get().temp_c;

        let now = Instant::now();
        let step = TEMP_SLEW * (now - last).as_millis() as f32 / 1000.0;
        limited += (raw_temp - limited).clamp(-step, step);
        last = now;

        let (warm, cool) = super::mixer::mix(brightness, mireds, limited);
        defmt::trace!("tick: frac_w={=f32} frac_c={=f32}", warm, cool);
        super::output::set(warm, cool);
        wdt.pet();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(start: f32, target: f32, ticks: u16) -> Ramp {
        let mut r = Ramp::new(start);
        r.set(target, ticks);
        r
    }

    #[test]
    fn landing() {
        let mut r = ramp(0.2, 0.75, 3);
        for _ in 0..30 {
            r.tick();
        }
        let (current, target, left) = r.state();
        assert_eq!(target, 0.75);
        assert_eq!(left, 0);
        // The walk lands within float noise; the next tick settles it exactly.
        assert!((current - 0.75).abs() <= f32::EPSILON, "current {current}");
        r.tick();
        assert_eq!(r.state().0, 0.75);
    }

    #[test]
    fn uniform_rate() {
        let mut r = ramp(0.0, 1.0, 1);
        let mut previous = 0.0;
        for _ in 0..10 {
            r.tick();
            let (current, ..) = r.state();
            let delta = current - previous;
            assert!((delta - 0.1).abs() <= 1e-6, "delta {delta}");
            previous = current;
        }
    }

    #[test]
    fn no_overshoot() {
        for (start, target) in [(0.0, 1.0), (0.9, 0.1), (0.3, 0.3001), (1.0, 0.0)] {
            let mut r = ramp(start, target, 2);
            let lo = start.min(target) - f32::EPSILON;
            let hi = start.max(target) + f32::EPSILON;
            for _ in 0..20 {
                r.tick();
                let (current, ..) = r.state();
                assert!((lo..=hi).contains(&current), "current {current}");
            }
        }
    }

    #[test]
    fn set_mid_ramp_relands() {
        let mut r = ramp(0.0, 1.0, 10);
        for _ in 0..35 {
            r.tick();
        }
        let (from, ..) = r.state();
        r.set(0.5, 2);
        r.tick();
        let (next, ..) = r.state();
        assert!((next - from).abs() <= 0.5 / 20.0, "jumped too far: {from} -> {next}");
        for _ in 0..19 {
            r.tick();
        }
        assert!((r.state().0 - 0.5).abs() <= f32::EPSILON);
    }

    #[test]
    fn jump() {
        let mut r = Ramp::new(0.1);
        r.set(0.9, 0);
        r.tick();
        assert_eq!(r.state().0, 0.9);
    }

    #[test]
    fn settled_is_exact() {
        let mut r = ramp(0.4, 0.6, 1);
        for _ in 0..11 {
            r.tick();
        }
        assert_eq!(r.state().0, 0.6);
    }

    #[test]
    fn remaining_ticks_round_up() {
        let mut r = ramp(0.0, 1.0, 2);
        assert_eq!(r.state().2, 2);
        r.tick();
        assert_eq!(r.state().2, 2); // 19 steps left is still two ticks
        for _ in 0..10 {
            r.tick();
        }
        assert_eq!(r.state().2, 1);
        for _ in 0..9 {
            r.tick();
        }
        assert_eq!(r.state().2, 0);

        let r = Ramp::new(0.0);
        assert_eq!(r.state().2, 0);
    }

    #[test]
    fn step_feeds_the_mixer_its_own_state() {
        let mut lights = Lights::new(0.4, 250.0);
        assert_eq!(lights.step(), (0.4, 250.0));
    }
}
