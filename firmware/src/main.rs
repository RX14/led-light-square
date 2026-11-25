#![no_std]
#![no_main]

use defmt_rtt as _;
use panic_probe as _;

use firmware::bus::link;
use firmware::light::mixer;

use firmware::light::output;
use firmware::light::ramp;
use firmware::measure;
use firmware::watchdog;

#[embassy_executor::main]
async fn main(spawner: embassy_executor::Spawner) -> ! {
    let p = embassy_mspm0::init(embassy_mspm0::Config::default());
    // Stops the embassy timebase while the core is halted.
    embassy_mspm0::pac::TIMG1.pdbgctl().write(|w| w.set_free(false));
    defmt::info!("init: clocks");
    let wdt = watchdog::init(p.WWDT0);
    output::init(p.TIMG0, p.PA23, p.PA13);

    spawner.spawn(link::run(p.UART1, p.PA11, p.TIMG2, 0).unwrap()); // boots with id 0
    spawner.spawn(measure::run(p.ADC0, p.PA27, p.PA21, p.PA15, p.PA22, p.PA16).unwrap());
    let _ = ramp::set_cct(mixer::M_2700K, 0);
    ramp::set_brightness(0.05, 10);
    spawner.spawn(ramp::run(wdt).unwrap());
    defmt::info!("init: done");

    loop {
        // Static test state; scripted waits and set calls go here.
        embassy_time::Timer::after_secs(3600).await;
    }
}
