//! Herald on the Seeed reTerminal E1001, used in landscape: a 7.5"
//! black-and-white e-paper and three buttons. The loop around them is
//! [`herald_epaper::Paper`].

mod board;
mod epd;

use anyhow::Result;
use esp_idf_svc::hal::{
    adc::{
        attenuation::DB_12,
        oneshot::{
            AdcChannelDriver, AdcDriver,
            config::{AdcChannelConfig, Calibration},
        },
    },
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
const PINS: [i32; 10] = [7, 9, 10, 11, 12, 13, 3, 4, 5, 21];

fn main() -> Result<()> {
    let (p, start) = herald_esp::start(board::NAME)?;

    let spi = SpiDriver::new(
        p.spi2,
        p.pins.gpio7,
        p.pins.gpio9,
        None::<AnyIOPin<'static>>,
        &DriverConfig::new().dma(Dma::Auto(4096)),
    )?;
    let device = SpiDeviceDriver::new(
        spi,
        Some(p.pins.gpio10),
        &SpiConfig::new().baudrate(Hertz(board::EPD_SPI_HZ)),
    )?;
    let epd = Epd::new(Bus::new(
        device,
        PinDriver::output(p.pins.gpio11)?,
        PinDriver::output(p.pins.gpio12)?,
        PinDriver::input(p.pins.gpio13, Pull::Floating)?,
        Busy::Low,
    ));
    // The white buttons page, the green one goes home.
    let buttons = Buttons::new([
        (PinDriver::input(p.pins.gpio5, Pull::Up)?, Action::Previous),
        (PinDriver::input(p.pins.gpio4, Pull::Up)?, Action::Next),
        (PinDriver::input(p.pins.gpio3, Pull::Up)?, Action::Home),
    ]);
    // The battery sits behind a 1:2 divider that GPIO21 switches on, so
    // it draws nothing between readings.
    let mut divider = PinDriver::output(p.pins.gpio21)?;
    let config = AdcChannelConfig {
        attenuation: DB_12,
        calibration: Calibration::Curve,
        ..AdcChannelConfig::default()
    };
    let mut adc = AdcChannelDriver::new(AdcDriver::new(p.adc1)?, p.pins.gpio1, &config)?;
    let battery = move || {
        divider.set_high().ok()?;
        FreeRtos::delay_ms(board::BATTERY_SETTLE_MS);
        // The average of several samples: one varies by tens of mV.
        let samples: Vec<u32> = (0..board::BATTERY_SAMPLES)
            .filter_map(|_| adc.read().ok().map(u32::from))
            .collect();
        let _ = divider.set_low();
        let mean =
            samples.iter().sum::<u32>() / u32::try_from(samples.len()).ok().filter(|n| *n > 0)?;
        u16::try_from(mean * 2).ok()
    };
    herald_epaper::keep_pins_in_sleep(&PINS)?;

    let paper = Paper::new(epd, buttons).with_battery(battery);
    herald_esp::run(paper, p.modem, start)
}
