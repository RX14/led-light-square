#![no_std]
#![no_main]

use defmt_rtt as _;
use panic_probe as _;

use firmware::bus::link;
use firmware::light::output;
use firmware::light::ramp;

#[embassy_executor::main]
async fn main(spawner: embassy_executor::Spawner) -> ! {
    let p = embassy_mspm0::init(embassy_mspm0::Config::default());
    defmt::info!("init: clocks");
    output::init(p.TIMG0, p.PA23, p.PA13);

    spawner.spawn(link::run(p.UART1, p.PA11, p.TIMG2, 0).unwrap()); // boots with id 0
    ramp::set_brightness(1.0, 0);
    let _ = ramp::set_cct(210.0, 0);
    spawner.spawn(ramp::run().unwrap());
    defmt::info!("init: done");

    loop {
        // Static test state; scripted waits and set calls go here.
        embassy_time::Timer::after_secs(3600).await;
    }
}
