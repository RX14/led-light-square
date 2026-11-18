//! Arms the window watchdog.
//!
//! The WWDT runs from LFCLK with a 54.69 ms period and a 12.5% closed
//! window. A restart inside the closed window or missing the period is a
//! violation: the chip resets through BOOTRST and boots dark. Arming starts
//! the counter and the closed window at once.

use embassy_mspm0::wwdt::{ClosedWindowPercentage, Config, Timeout, Watchdog};
use embassy_mspm0::{Peri, peripherals};

/// Arm the watchdog and return the handle.
pub fn init(wwdt: Peri<'static, peripherals::WWDT0>) -> Watchdog {
    embassy_mspm0::pac::WWDT0.pdbgctl().write(|w| w.set_free(false));
    let mut config = Config::default();
    config.timeout = Timeout::USec54690;
    config.closed_window = ClosedWindowPercentage::Twelve; // 6.84 ms
    let wdt = Watchdog::new(wwdt, config);
    defmt::info!("init: watchdog");
    wdt
}
