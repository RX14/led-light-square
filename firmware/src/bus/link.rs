//! The link: the wire and the framing around it.
//!
//! A frame is an address header, a message, and a crc footer. Frames are
//! gap-delimited: within one, bytes stream back-to-back — the stop bit and
//! any idle before the next start bit are at most 1.5 bit periods. Between
//! frames the bus sits undriven for at least 10 bit periods. Byte arrivals
//! therefore fall in a [10.5, 20] bit-period window, and RX_TIMEOUT in its
//! middle ends a frame. TX_TIMEOUT sits under the controller's 50 ms
//! re-send: a handler that outlives it would drive into the re-send and
//! collide, so it panics instead.

use core::cell::RefCell;

use bin_proto::{BitDecodeExt, BitEncodeExt};
use critical_section::Mutex;
use embassy_mspm0::bind_interrupts;
use embassy_mspm0::gpio::Pin;
use embassy_mspm0::interrupt::InterruptExt;
use embassy_mspm0::interrupt::typelevel::{Handler, Interrupt};
use embassy_mspm0::pac;
use embassy_mspm0::uart::{BufferedInterruptHandler, BufferedUartRx, RxPin};
use embassy_mspm0::{Peri, peripherals};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, with_timeout};

use crate::bus::message::Request;
use crate::bus::handler;

const BAUD_RATE: u32 = 4800;
const CLOCK_HZ: u32 = 32_000_000;

/// One bit period in clock cycles.
const BIT_CYCLES: u32 = CLOCK_HZ / BAUD_RATE;

/// The middle of the [10.5, 20] bit-period arrival window: 15 bit periods
/// at the baud rate.
const RX_TIMEOUT: Duration = Duration::from_micros((15 * 1_000_000 / BAUD_RATE) as u64);

/// Under the controller's 50 ms re-send: a handler that outlives this
/// would drive into the re-send and collide, so it panics instead.
const RESPONSE_TIMEOUT: Duration = Duration::from_millis(40);

/// How long a transmission may take once driving: the longest legal frame
/// on the wire plus 50 ms.
const TRANSMIT_TIMEOUT: Duration = Duration::from_millis(
    MAX_FRAME as u64 * SLOTS_PER_BYTE as u64 * 1000 / BAUD_RATE as u64 + 50,
);

/// Sized to the largest message plus its header and crc bytes.
const MAX_FRAME: usize = 24;

/// Slots per byte on the wire: start bit, 8 data bits, stop bit.
const SLOTS_PER_BYTE: usize = 10;

/// The pad is owned by the UART driver; taking it over is raw register
/// work behind the driver's back, so the bit number and the function codes
/// are written here directly.
const BUS_PIN: usize = 11;
const PF_GPIO: u8 = 1;

/// CRC-8, polynomial 0x07, init 0x00: every odd-weight error pattern and
/// every burst up to a full byte.
fn crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in bytes {
        crc ^= b;
        for _ in 0..8 {
            crc = (crc << 1) ^ if crc & 0x80 != 0 { 0x07 } else { 0 };
        }
    }
    crc
}

struct TxState {
    buf: [u8; MAX_FRAME],
    len: usize,
    pos: usize,
}

static TX: Mutex<RefCell<TxState>> = Mutex::new(RefCell::new(TxState {
    buf: [0; MAX_FRAME],
    len: 0,
    pos: 0,
}));
static TX_DONE: Signal<CriticalSectionRawMutex, ()> = Signal::new();

fn bus_set_high() {
    pac::GPIOA.doutset31_0().write(|w| w.set_dio(BUS_PIN, true));
}

fn bus_set_low() {
    pac::GPIOA.doutclr31_0().write(|w| w.set_dio(BUS_PIN, true));
}

/// Take the bus pad: the receiver stops, and the pad changes hands. The
/// documented peripheral-function change ends by enabling the driver with
/// the level already set, so the line never sees a glitch.
fn enter_bus_tx(pincm: usize) {
    pac::UART1.ctl0().modify(|w| w.set_enable(false));
    let p = pac::IOMUX.pincm(pincm);
    p.modify(|w| {
        w.set_pc(false);
        w.set_inena(false);
    });
    p.modify(|w| w.set_pf(0));
    p.modify(|w| w.set_pf(PF_GPIO));
    p.modify(|w| {
        w.set_pc(true);
        w.set_inena(false);
    });
    bus_set_high();
    pac::GPIOA.doeset31_0().write(|w| w.set_dio(BUS_PIN, true));
}

/// Release the bus: high-Z first, then the pad back to the receiver.
fn leave_bus_tx(pincm: usize, pf_rx: u8) {
    pac::GPIOA.doeclr31_0().write(|w| w.set_dio(BUS_PIN, true));
    let p = pac::IOMUX.pincm(pincm);
    p.modify(|w| {
        w.set_pc(false);
        w.set_inena(false);
    });
    p.modify(|w| w.set_pf(0));
    p.modify(|w| w.set_pf(pf_rx));
    p.modify(|w| {
        w.set_pc(true);
        w.set_inena(true);
    });
    pac::UART1.ctl0().modify(|w| w.set_enable(true));
}

fn drive_slot(buf: &[u8], slot: usize) {
    let byte = buf[slot / SLOTS_PER_BYTE];
    let level = match slot % SLOTS_PER_BYTE {
        0 => false, // start bit
        9 => true,  // stop bit
        n => byte & (1 << (n - 1)) != 0,
    };
    if level {
        bus_set_high();
    } else {
        bus_set_low();
    }
}

fn tx_isr() {
    pac::TIMG2.cpu_int(0).iclr().write(|w| w.set_z(true));
    let done = critical_section::with(|cs| {
        let mut tx = TX.borrow(cs).borrow_mut();
        let slot = tx.pos;
        tx.pos += 1;
        if slot < tx.len * SLOTS_PER_BYTE {
            drive_slot(&tx.buf, slot);
            false
        } else {
            // The stop bit has completed its full period: frame done.
            pac::TIMG2.counterregs(0).ctrctl().modify(|w| w.set_en(false));
            pac::TIMG2.cpu_int(0).imask().modify(|w| w.set_z(false));
            true
        }
    });
    if done {
        TX_DONE.signal(());
    }
}

struct TxIrq;

impl Handler<embassy_mspm0::interrupt::typelevel::TIMG2> for TxIrq {
    unsafe fn on_interrupt() {
        tx_isr();
    }
}

bind_interrupts!(struct Irqs {
    UART1 => BufferedInterruptHandler<peripherals::UART1>;
    TIMG2 => TxIrq;
});

/// TIMG2 is the bit clock: one counter wrap is one bit period, and the zero
/// event shifts the next bit from the ISR.
fn init_tx_timer(_tim: Peri<'static, peripherals::TIMG2>) {
    let t = pac::TIMG2;

    t.gprcm(0).pwren().write(|w| {
        w.set_enable(true);
        w.set_key(pac::tim::vals::PwrenKey::Key);
    });
    cortex_m::asm::delay(4); // settle before further register access

    t.clksel().write(|w| w.set_busclk_sel(true));
    t.clkdiv().write(|w| w.set_ratio(0));
    t.commonregs(0).cps().write(|w| w.set_pcnt(0));
    t.commonregs(0).cclkctl().write(|w| w.set_clken(true));

    t.counterregs(0).ctrctl().modify(|w| {
        w.set_cm(pac::tim::vals::Cm::Down);
        w.set_repeat(pac::tim::vals::Repeat::Repeat1);
        w.set_cac(pac::tim::vals::CxC::Cctl0);
        w.set_cvae(pac::tim::vals::Cvae::Ldval);
    });
    t.counterregs(0).ccctl(0).modify(|w| w.set_acond(pac::tim::vals::Acond::Timclk));
    t.counterregs(0).load().write_value(BIT_CYCLES - 1); // period = LOAD + 1

    t.cpu_int(0).iclr().write(|w| w.set_z(true));
    t.cpu_int(0).imask().modify(|w| w.set_z(true));

    // Safe because bind_interrupts! has bound TIMG2 to a real handler.
    unsafe {
        embassy_mspm0::interrupt::typelevel::TIMG2::IRQ.enable();
    }
}

async fn transmit(frame: &[u8]) {
    critical_section::with(|cs| {
        let mut tx = TX.borrow(cs).borrow_mut();
        tx.buf[..frame.len()].copy_from_slice(frame);
        tx.len = frame.len();
        tx.pos = 0;
    });
    TX_DONE.reset();

    // Re-arm the bit clock: the ISR masks Z again at frame end.
    pac::TIMG2.cpu_int(0).iclr().write(|w| w.set_z(true));
    pac::TIMG2.cpu_int(0).imask().modify(|w| w.set_z(true));
    pac::TIMG2.counterregs(0).ctrctl().modify(|w| w.set_en(true));

    TX_DONE.wait().await;
}

async fn consume_until_gap(rx: &mut BufferedUartRx<'_>) {
    let mut b = [0u8; 1];
    while with_timeout(RX_TIMEOUT, rx.read(&mut b)).await.is_ok() {}
}

#[embassy_executor::task]
pub async fn run(
    uart: Peri<'static, peripherals::UART1>,
    pin: Peri<'static, peripherals::PA11>,
    tim: Peri<'static, peripherals::TIMG2>,
    our_id: u8,
) {
    let pincm = pin.pin_cm() as usize;
    let pf_rx = pin.pf_num();
    init_tx_timer(tim);
    let mut config = embassy_mspm0::uart::Config::default();
    config.baudrate = BAUD_RATE;
    let rx_buf = cortex_m::singleton!(: [u8; 64] = [0; 64]).unwrap();
    let mut rx = BufferedUartRx::new(uart, pin, Irqs, rx_buf, config).unwrap();

    'link: loop {
        let mut buf = [0u8; MAX_FRAME];
        let mut n;
        let mut b = [0u8; 1];

        // wait for the start of a frame
        loop {
            if rx.read(&mut b).await.is_ok() {
                buf[0] = b[0];
                n = 1;
                break;
            }
        }

        // read the frame into a buffer until the gap
        loop {
            if n == MAX_FRAME {
                defmt::warn!("oversized frame dropped");
                consume_until_gap(&mut rx).await;
                continue 'link;
            }
            match with_timeout(RX_TIMEOUT, rx.read(&mut b)).await {
                Ok(Ok(_)) => {
                    buf[n] = b[0];
                    n += 1;
                }
                Ok(Err(_)) => {
                    // Bus error
                    defmt::warn!("bus error");
                    consume_until_gap(&mut rx).await;
                    continue 'link;
                }
                Err(_) => break, // Timeout: we have reached the frame end gap
            }
        }

        defmt::debug!("frame {=usize} bytes", n);
        if n < 3 {
            // addr | cmd | crc is the shortest frame
            continue 'link;
        }
        // The crc gates the rest: a corrupt frame is never interpreted.
        if crc8(&buf[..n - 1]) != buf[n - 1] {
            defmt::warn!("crc mismatch");
            continue 'link;
        }
        if buf[0] != our_id {
            continue 'link;
        }
        let request = match Request::decode_all_bytes::<bin_proto::LittleEndian>(&buf[1..n - 1]) {
            Ok(request) => request,
            Err(_) => {
                defmt::warn!("undecodable message");
                continue 'link;
            }
        };

        defmt::info!("command {=u8}", buf[1]);
        // respond
        let response = match with_timeout(RESPONSE_TIMEOUT, handler::handle(request)).await {
            Ok(response) => response,
            Err(_) => panic!("handler exceeded the response window"),
        };
        let mut out = [0u8; MAX_FRAME];
        out[0] = our_id;
        let body = response
            .encode_bytes_buf::<bin_proto::LittleEndian>(&mut out[1..])
            .unwrap() as usize;
        let frame = body + 1;
        out[frame] = crc8(&out[..frame]);

        if pac::UART1.stat().read().busy() {
            defmt::warn!("respond while bus busy");
        }
        defmt::debug!("responding {=usize} bytes", frame + 1);
        enter_bus_tx(pincm);
        if with_timeout(TRANSMIT_TIMEOUT, transmit(&out[..frame + 1])).await.is_err() {
            panic!("transmit exceeded the wire budget");
        }
        leave_bus_tx(pincm, pf_rx);
    }
}
