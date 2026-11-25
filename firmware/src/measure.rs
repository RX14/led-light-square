//! Die temperature and the three sense voltages, averaged over 100 ms blocks.
//!
//! One task owns the ADC. Each pass reads all four channels as a single
//! hardware sequence; each channel keeps the last three samples, of which the
//! median feeds the block sum. A block publishes its averages and starts
//! again; consumers read the last published block.

use core::cell::RefCell;
use core::num::NonZeroU16;

use critical_section::Mutex;
use embassy_mspm0::adc::{
    Adc, AdcChannel, Config as AdcConfig, Conversion, SampleTimeComparator, TempSensor, Vrsel,
};
use embassy_mspm0::bind_interrupts;
use embassy_mspm0::{Peri, peripherals};

/// The last completed measurement block.
#[derive(Clone, Copy)]
pub struct Measured {
    /// LED supply voltage.
    pub vled_v: f32,
    /// Cool chain cathode voltage.
    pub v6500_v: f32,
    /// Warm chain cathode voltage.
    pub v2700_v: f32,
    /// Die temperature, celsius.
    pub temp_c: f32,
}

/// Divider above the sense point, ohms (schematic).
const R_TOP: f32 = 1_000_000.0;
/// Divider below the sense point, ohms (schematic).
const R_BOT: f32 = 52_300.0;
/// ADC reference voltage; every channel samples against it.
pub(crate) const VREF: f32 = 2.5;
/// ADC full scale, codes.
pub(crate) const ADC_MAX: f32 = 4096.0;
/// Factory trim temperature, celsius.
const TSTRIM: f32 = 30.0;
/// Temperature sensor slope, volts per celsius.
const TSC: f32 = 0.00175;

/// Factory trim code for the temperature sensor. The FACTORY region has no
/// register definitions in the PAC: address from the datasheet memory map
/// (FACTORY at 0x41C4_0000) and TRM table 1-116 (TEMP_SENSE0 at 3Ch).
const TEMP_SENSE0_ADDR: u32 = 0x41C4_003C;

/// One channel's samples: the median of the last three feeds the block sum.
struct Channel {
    window: [u16; 3],
    sum: u32,
    count: u32,
}

impl Channel {
    const fn new() -> Self {
        Channel {
            window: [0; 3],
            sum: 0,
            count: 0,
        }
    }

    fn push(&mut self, code: u16) {
        self.window = [self.window[1], self.window[2], code];
        self.sum += median3(self.window) as u32;
        self.count += 1;
    }

    /// Average of the block's medians. Resets the block, keeps the window.
    fn take(&mut self) -> f32 {
        let avg = self.sum as f32 / self.count as f32;
        self.sum = 0;
        self.count = 0;
        avg
    }
}

fn median3(mut v: [u16; 3]) -> u16 {
    v.sort_unstable();
    v[1]
}

struct Channels {
    vled: Channel,
    v6500: Channel,
    v2700: Channel,
    temp: Channel,
}

static MEASURED: Mutex<RefCell<Measured>> = Mutex::new(RefCell::new(Measured {
    vled_v: 0.0,
    v6500_v: 0.0,
    v2700_v: 0.0,
    temp_c: 0.0,
}));

/// The last completed measurement block.
pub fn get() -> Measured {
    critical_section::with(|cs| *MEASURED.borrow(cs).borrow())
}

/// Sense code to volts at the divider top.
fn volts(code: f32) -> f32 {
    code * VREF / ADC_MAX * ((R_TOP + R_BOT) / R_BOT)
}

/// Die temperature from a sample code and the factory trim code. The trim is
/// referred to the 1.4 V reference, the sample to 2.5 V like every channel.
fn temp_c(code: f32, trim: f32) -> f32 {
    let v_s = code * VREF / ADC_MAX;
    let v_t = trim * 1.4 / ADC_MAX;
    TSTRIM + (v_t - v_s) / TSC
}

bind_interrupts!(struct Irqs {
    ADC0 => embassy_mspm0::adc::InterruptHandler<peripherals::ADC0>;
});

/// The measurement task: sample the four channels as fast as sequences
/// complete, publish the block average every 100 ms, then sample the gate
/// drives for base calibration.
#[embassy_executor::task]
pub async fn run(
    adc: Peri<'static, peripherals::ADC0>,
    mut p_a0: Peri<'static, peripherals::PA27>,
    mut p_a5: Peri<'static, peripherals::PA21>,
    mut p_a9: Peri<'static, peripherals::PA15>,
    mut p_a22: Peri<'static, peripherals::PA22>,
    mut p_a16: Peri<'static, peripherals::PA16>,
) -> ! {
    use embassy_time::{Duration, Instant};

    let trim = unsafe { (TEMP_SENSE0_ADDR as *const u32).read_volatile() as u16 };
    defmt::info!("TEMP_SENSE0 = {=u16}", trim);

    // 256 sample clocks (~31 us) cover both the 50k divider sources and the
    // temp sensor's settling in one window.
    let mut config = AdcConfig::default();
    config.sample_period_0 = NonZeroU16::new(256).unwrap();
    config.sample_period_1 = NonZeroU16::new(256).unwrap();
    let mut adc = Adc::new_async(adc, Irqs, config);
    let conv = Conversion {
        vrsel: Vrsel::IntrefVssa,
        stime: SampleTimeComparator::Scomp0,
    };

    let mut ch = Channels {
        vled: Channel::new(),
        v6500: Channel::new(),
        v2700: Channel::new(),
        temp: Channel::new(),
    };
    let mut temp_sensor = TempSensor;
    let mut block_end = Instant::now() + Duration::from_millis(100);
    defmt::info!("measurement task: started");
    loop {
        let mut codes = [0u16; 4];
        adc.irq_read_sequence(
            [
                (p_a0.reborrow_adc(), conv),
                (p_a5.reborrow_adc(), conv),
                (p_a9.reborrow_adc(), conv),
                (temp_sensor.reborrow_adc(), conv),
            ]
            .into_iter(),
            &mut codes,
        )
        .await;

        ch.v6500.push(codes[0]);
        ch.v2700.push(codes[1]);
        ch.vled.push(codes[2]);
        ch.temp.push(codes[3]);

        if Instant::now() >= block_end {
            let conversions = ch.temp.count;
            defmt::trace!("block: {=u32} conversions per channel", conversions);

            let m = Measured {
                v6500_v: volts(ch.v6500.take()),
                v2700_v: volts(ch.v2700.take()),
                vled_v: volts(ch.vled.take()),
                temp_c: temp_c(ch.temp.take(), trim as f32),
            };
            critical_section::with(|cs| *MEASURED.borrow(cs).borrow_mut() = m);
            crate::light::output::step(&mut adc, &mut p_a22, &mut p_a16).await;
            block_end += Duration::from_millis(100);
        }
    }
}
