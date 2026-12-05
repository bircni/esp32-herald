//! Herald on the Elecrow `CrowPanel` ESP32 5.79" e-paper display, used
//! upright: a black-and-white panel, a rotary switch and two buttons. The
//! loop around them is [`herald_epaper::Paper`].

mod board;
mod epd;

use anyhow::Result;
use esp_idf_svc::hal::{
    delay::FreeRtos,
    gpio::{AnyIOPin, PinDriver, Pull},
    spi::{
        Dma, SpiDeviceDriver, SpiDriver,
        config::{Config as SpiConfig, DriverConfig},
    },
    units::Hertz,
};
use herald_epaper::{Bus, Busy, Buttons, Paper};
use ui::Action;

use crate::epd::Epd;

/// Every pin the board uses, see `board.rs`.
const PINS: [i32; 12] = [7, 12, 11, 45, 46, 47, 48, 1, 2, 4, 5, 6];

fn main() -> Result<()> {
    let (p, start) = herald_esp::start(board::NAME)?;

    // The panel has its own power switch; it stays on for good.
    let mut power = PinDriver::output(p.pins.gpio7)?;
    power.set_high()?;
    core::mem::forget(power);
    FreeRtos::delay_ms(50);

    let spi = SpiDriver::new(
        p.spi2,
        p.pins.gpio12,
        p.pins.gpio11,
        None::<AnyIOPin<'static>>,
        &DriverConfig::new().dma(Dma::Auto(4096)),
    )?;
    let device = SpiDeviceDriver::new(
        spi,
        Some(p.pins.gpio45),
        &SpiConfig::new().baudrate(Hertz(board::EPD_SPI_HZ)),
    )?;
    let epd = Epd::new(Bus::new(
        device,
        PinDriver::output(p.pins.gpio46)?,
        PinDriver::output(p.pins.gpio47)?,
        PinDriver::input(p.pins.gpio48, Pull::Floating)?,
        Busy::High,
    ))?;
    // EXIT and pressing the switch go home; MENU clears ghosting with a
    // full refresh; turning the switch pages.
    let buttons = Buttons::new([
        (PinDriver::input(p.pins.gpio1, Pull::Up)?, Action::Home),
        (PinDriver::input(p.pins.gpio2, Pull::Up)?, Action::Refresh),
        (PinDriver::input(p.pins.gpio4, Pull::Up)?, Action::Next),
        (PinDriver::input(p.pins.gpio5, Pull::Up)?, Action::Home),
        (PinDriver::input(p.pins.gpio6, Pull::Up)?, Action::Previous),
    ]);
    herald_epaper::keep_pins_in_sleep(&PINS)?;

    herald_esp::run(Paper::new(epd, buttons), p.modem, start)
}
