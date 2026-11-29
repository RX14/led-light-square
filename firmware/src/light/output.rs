//! Writes the PWM registers that set the LED current, and brings up the PWM
//! timer and the two buffer amplifiers that drive the LED strings.
//!
//! [`set`] takes two fractions between 0 and each channel's maximum current.
//! Every value it writes to the compare registers lands in
//! `base..=base + range` of the active calibration by construction: the clamp
//! bounds each fraction to [0, 1], the map is affine with non-negative
//! range, and rounding adds at most half a count. The clamp is `max` then
//! `min` on purpose — the f32 operations ignore NaN, so the other order
//! would send NaN to full output; this order sends it to dark.
//!
//! The fractional count (`base + frac * range`, before rounding) is where
//! the dither will later take over. That change stays inside `set`.
//!
//! This module owns TIMG0 and the two OPAs: no register of theirs is
//! written anywhere else.

use embassy_mspm0::gpio::Pin;
use embassy_mspm0::pac;
use embassy_mspm0::pac::opa::vals as opa_vals;
use embassy_mspm0::pac::tim::vals;
use embassy_mspm0::tim::TimerPin;
use embassy_mspm0::{Peri, peripherals};
use embassy_mspm0::adc::{Adc, AdcChannel, Conversion, SampleTimeComparator, Vrsel};
use embassy_mspm0::mode::Async;

use crate::measure::{ADC_MAX, VREF};

/// Calibration of the LED current-control leg: BASE is the PWM count at zero
/// LED current (the bias floor of the amplifier chain), BASE + RANGE is full
/// channel current. BASE starts at the chain's 4 mV bias floor in counts; the
/// servo walks each channel to its own knee. RANGE is per channel.
pub const BASE: u16 = (4.0e-3 / 3.3 * 65535.0) as u16;
pub const RANGE_6500K: u16 = 9910;
pub const RANGE_2700K: u16 = 3955;

/// Gate drive volts above which the loop counts as regulating. Below it the
/// loop is railed and the pass device is off.
const GATE_THRESHOLD: f32 = 0.8;
/// How far the servo may walk base from [`BASE`], counts.
const BASE_ADJ_RANGE: u16 = 16;
/// Gate samples per channel in one servo slice (~1 ms of passes).
const GATE_SAMPLES: usize = 12;

/// One channel's output map: `base` is the PWM count at zero LED current,
/// `base + range` is full channel current. Settable over the bus at runtime;
/// boots from the constants above and reset restores them.
#[derive(Clone, Copy)]
struct Cal {
    base: u16,
    range: u16,
}

static CAL_6500K: critical_section::Mutex<core::cell::RefCell<Cal>> =
    critical_section::Mutex::new(core::cell::RefCell::new(Cal {
        base: BASE,
        range: RANGE_6500K,
    }));
static CAL_2700K: critical_section::Mutex<core::cell::RefCell<Cal>> =
    critical_section::Mutex::new(core::cell::RefCell::new(Cal {
        base: BASE,
        range: RANGE_2700K,
    }));

/// Replaces the 6500K channel's base and range, in PWM counts. Range is
/// capped at 110% of the calibrated range (current protection).
pub fn set_cal_6500k(base: u16, range: u16) {
    let range = range.min(RANGE_6500K + RANGE_6500K / 10);
    critical_section::with(|cs| *CAL_6500K.borrow(cs).borrow_mut() = Cal { base, range });
    defmt::info!("cal: 6500k base={=u16} range={=u16}", base, range);
}

/// Replaces the 2700K channel's base and range, in PWM counts. Range is
/// capped at 110% of the calibrated range (current protection).
pub fn set_cal_2700k(base: u16, range: u16) {
    let range = range.min(RANGE_2700K + RANGE_2700K / 10);
    critical_section::with(|cs| *CAL_2700K.borrow(cs).borrow_mut() = Cal { base, range });
    defmt::info!("cal: 2700k base={=u16} range={=u16}", base, range);
}

/// Writes both channels' PWM compare values from fractions between 0 and
/// each channel's maximum current. 0.0 lands on base, 1.0 lands on
/// base + range, rounded to the nearer count (floor would bias dark by one
/// count, ~50 µA, exactly where output is thinnest).
pub fn set(frac_warm: f32, frac_cool: f32) {
    let frac_warm = frac_warm.max(0.0).min(1.0);
    let frac_cool = frac_cool.max(0.0).min(1.0);
    let cal_cool = critical_section::with(|cs| *CAL_6500K.borrow(cs).borrow());
    let cal_warm = critical_section::with(|cs| *CAL_2700K.borrow(cs).borrow());

    let t = pac::TIMG0;
    let cool_count = libm::roundf(cal_cool.base as f32 + frac_cool * cal_cool.range as f32) as u32;
    let warm_count = libm::roundf(cal_warm.base as f32 + frac_warm * cal_warm.range as f32) as u32;

    // Interrupts cannot interleave between reading the counter and writing
    // the compares, so the 100-count guard always has its promised runway.
    critical_section::with(|_| {
        let ctr = t.counterregs(0).ctr().read();
        if ctr + 100 < cool_count || cool_count < ctr {
            t.counterregs(0).cc(0).write_value(cool_count);
        }
        if ctr + 100 < warm_count || warm_count < ctr {
            t.counterregs(0).cc(1).write_value(warm_count);
        }
    });
}

/// Reads both channels' PWM compare values back and converts them to the
/// same fractions [`set`] takes. A value below base (the zeroed registers
/// before the first write) reads as 0.
pub fn read() -> (f32, f32) {
    let cal_cool = critical_section::with(|cs| *CAL_6500K.borrow(cs).borrow());
    let cal_warm = critical_section::with(|cs| *CAL_2700K.borrow(cs).borrow());
    let t = pac::TIMG0;
    let cool = t.counterregs(0).cc(0).read();
    let warm = t.counterregs(0).cc(1).read();
    (
        ((warm as f32 - cal_warm.base as f32) / cal_warm.range as f32).clamp(0.0, 1.0),
        ((cool as f32 - cal_cool.base as f32) / cal_cool.range as f32).clamp(0.0, 1.0),
    )
}

/// Brings up TIMG0's PWM and the two buffer amplifiers. The compare
/// registers are explicitly zeroed — not trusted from the reset value — so
/// the panel is dark until something calls [`set`].
pub fn init(
    _tim: Peri<'static, peripherals::TIMG0>,
    c0: Peri<'static, peripherals::PA23>,
    c1: Peri<'static, peripherals::PA13>,
) {
    let t = pac::TIMG0;

    // Pin muxing before any peripheral configuration.
    pac::IOMUX.pincm(c0.pin_cm() as usize).write(|w| {
        w.set_pf(c0.pf_num());
        w.set_pc(true);
        w.set_inena(true);
    });
    pac::IOMUX.pincm(c1.pin_cm() as usize).write(|w| {
        w.set_pf(c1.pf_num());
        w.set_pc(true);
        w.set_inena(true);
    });

    t.gprcm(0).pwren().write(|w| {
        w.set_enable(true);
        w.set_key(vals::PwrenKey::Key);
    });
    cortex_m::asm::delay(4); // settle before further register access

    // Undivided bus clock (32 MHz) and the full 16-bit count for maximum
    // duty resolution: the carrier runs at 32 MHz/65536 ≈ 488 Hz, and one
    // count of duty is ~50 µA of LED current.
    t.clksel().write(|w| w.set_busclk_sel(true));
    t.clkdiv().write(|w| w.set_ratio(0));
    t.commonregs(0).cps().write(|w| w.set_pcnt(0));
    t.commonregs(0).cclkctl().write(|w| w.set_clken(true));

    // Free-running up-counter, advancing on every timer clock.
    t.counterregs(0).ctrctl().modify(|w| {
        w.set_cm(vals::Cm::Up);
        w.set_repeat(vals::Repeat::Repeat1);
        w.set_cac(vals::CxC::Cctl0);
    });
    t.counterregs(0).ccctl(0).modify(|w| w.set_acond(vals::Acond::Timclk));

    t.counterregs(0).load().write_value(u16::MAX as u32);
    t.counterregs(0).cc(0).write_value(0);
    t.counterregs(0).cc(1).write_value(0);

    // Output high at zero, low at compare: duty = CC / 65536.
    for ch in [0, 1] {
        t.counterregs(0).ccact(ch).modify(|w| {
            w.set_zact(vals::Act::CcpHigh);
            w.set_cuact(vals::Act::CcpLow);
        });
    }

    t.commonregs(0).ccpd().write(|w| {
        w.set_c0ccp(0, true);
        w.set_c0ccp(1, true);
    });

    t.counterregs(0).ctrctl().modify(|w| w.set_en(true));
    defmt::info!("init: pwm");

    init_opa(pac::OPA0);
    defmt::info!("init: opa0 ready");
    init_opa(pac::OPA1);
    defmt::info!("init: opa1 ready");
}

/// The OPA is analog IP with no driver anywhere in the HAL.
///
/// The output pin is only connected once the amplifier core reports ready, so
/// the pin never drives an undefined level during power-up.
fn init_opa(opa: pac::opa::Opa) {
    opa.gprcm().pwren().write(|w| {
        w.set_enable(true);
        w.set_key(opa_vals::PwrenKey::Key);
    });
    cortex_m::asm::delay(4); // settle before further register access

    opa.cfgbase().write(|w| {
        w.set_gbw(opa_vals::Gbw::Highgain);
        w.set_rri(true);
    });
    opa.cfg().write(|w| {
        w.set_psel(opa_vals::Psel::Extpin0);
        w.set_nsel(opa_vals::Nsel::Extpin0);
        // Standard chopping; 125 kHz at GAIN = 0 (TRM Table 17-4).
        w.set_chop(opa_vals::Chop::On);
    });
    opa.ctl().write(|w| w.set_enable(true));
    while !opa.stat().read().rdy() {}

    opa.cfg().modify(|w| w.set_outpin(true));
}

/// One auto-base-cal slice: sample both gate drives for a millisecond, then
/// move each channel's base one count toward where the loop starts
/// regulating. BASE is the highest count with zero device current and
/// BASE + 1 is the smallest on; the walk lands there once a one-count demand
/// has been written and holds otherwise.
pub async fn step(
    adc: &mut Adc<'_, peripherals::ADC0, Async>,
    g_cool: &mut Peri<'static, peripherals::PA22>,
    g_warm: &mut Peri<'static, peripherals::PA16>,
) {
    let (gate_cool, gate_warm) = sample_gates(adc, g_cool, g_warm).await;
    let (fw, fc) = read();

    for (name, cal, demand, gate) in [
        ("6500k", &CAL_6500K, fc, gate_cool),
        ("2700k", &CAL_2700K, fw, gate_warm),
    ] {
        let base = critical_section::with(|cs| {
            let mut cal = cal.borrow(cs).borrow_mut();
            if demand == 0.0 && gate > GATE_THRESHOLD {
                cal.base = cal.base.saturating_sub(1);
            } else if demand > 0.0 && gate < GATE_THRESHOLD {
                cal.base = cal.base.saturating_add(1);
            }
            cal.base = cal.base.clamp(BASE - BASE_ADJ_RANGE, BASE + BASE_ADJ_RANGE);
            cal.base
        });
        defmt::trace!(
            "base: {=str} {=u16} gate {=f32} demand {=f32}",
            name,
            base,
            gate,
            demand
        );
    }
}

/// Median gate drive of both pads over one slice, in volts.
async fn sample_gates(
    adc: &mut Adc<'_, peripherals::ADC0, Async>,
    g_cool: &mut Peri<'static, peripherals::PA22>,
    g_warm: &mut Peri<'static, peripherals::PA16>,
) -> (f32, f32) {
    let conv = Conversion {
        vrsel: Vrsel::IntrefVssa,
        stime: SampleTimeComparator::Scomp0,
    };
    let mut cool = [0u16; GATE_SAMPLES];
    let mut warm = [0u16; GATE_SAMPLES];
    for i in 0..GATE_SAMPLES {
        let mut codes = [0u16; 2];
        adc.irq_read_sequence(
            [(g_cool.reborrow_adc(), conv), (g_warm.reborrow_adc(), conv)].into_iter(),
            &mut codes,
        )
        .await;
        cool[i] = codes[0];
        warm[i] = codes[1];
    }
    (
        median(cool) as f32 * VREF / ADC_MAX,
        median(warm) as f32 * VREF / ADC_MAX,
    )
}

/// The middle of the slice's samples.
fn median(mut v: [u16; GATE_SAMPLES]) -> u16 {
    v.sort_unstable();
    v[GATE_SAMPLES / 2]
}
