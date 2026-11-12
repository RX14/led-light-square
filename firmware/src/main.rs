#![no_std]
#![no_main]

use defmt_rtt as _;
use panic_probe as _;

use embassy_mspm0::gpio::Pin;
use embassy_mspm0::pac;
use embassy_mspm0::pac::opa::vals as opa_vals;
use embassy_mspm0::pac::tim::vals;
use embassy_mspm0::tim::TimerPin;
use embassy_mspm0::{Peri, peripherals};

// Calibration of the LED current-control leg: BASE is the PWM count at zero LED
// current (the bias floor of the amplifier chain), BASE + RANGE is full channel
// current.
const BASE_6500K: u16 = 91;
const RANGE_6500K: u16 = 9910;
const BASE_2700K: u16 = 85;
const RANGE_2700K: u16 = 3955;

const SET_6500K: u16 = BASE_6500K + (RANGE_6500K >> 1);
const SET_2700K: u16 = BASE_2700K + RANGE_2700K;

/// 6500K: TIMG0 channel 0, 2700K: TIMG0 channel 1.
fn init_pwm(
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

    // Undivided bus clock (32 MHz) and the full 16-bit count: maximum duty
    // resolution, one count = 1/65536 of full channel current.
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
    t.counterregs(0).cc(0).write_value(SET_6500K as u32);
    t.counterregs(0).cc(1).write_value(SET_2700K as u32);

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
    });
    opa.ctl().write(|w| w.set_enable(true));
    while !opa.stat().read().rdy() {}

    opa.cfg().modify(|w| w.set_outpin(true));
}

#[embassy_executor::main]
async fn main(_spawner: embassy_executor::Spawner) -> ! {
    let p = embassy_mspm0::init(embassy_mspm0::Config::default());

    init_pwm(p.TIMG0, p.PA23, p.PA13);
    init_opa(pac::OPA0);
    init_opa(pac::OPA1);

    loop {
        embassy_time::Timer::after_secs(3600).await;
    }
}
