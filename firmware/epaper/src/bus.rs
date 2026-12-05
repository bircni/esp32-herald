//! The four-wire SPI connection every e-paper controller here uses: data
//! over SPI, a data/command pin, a reset pin and a busy pin. Controllers
//! differ in which level of the busy pin means busy.

use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use esp_idf_svc::hal::{
    delay::FreeRtos,
    gpio::{Input, Output, PinDriver},
    spi::{SpiDeviceDriver, SpiDriver},
};

/// A full refresh of a large panel takes a few seconds; anything far
/// beyond that means the panel is not answering.
const BUSY_TIMEOUT: Duration = Duration::from_secs(30);

/// Which level of the busy pin means the controller is busy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    /// Solomon `SSD16xx` controllers.
    High,
    /// `UltraChip` `UC81xx` controllers.
    Low,
}

pub struct Bus<'d> {
    spi: SpiDeviceDriver<'d, SpiDriver<'d>>,
    dc: PinDriver<'d, Output>,
    reset: PinDriver<'d, Output>,
    busy: PinDriver<'d, Input>,
    busy_when: Busy,
}

impl<'d> Bus<'d> {
    pub const fn new(
        spi: SpiDeviceDriver<'d, SpiDriver<'d>>,
        dc: PinDriver<'d, Output>,
        reset: PinDriver<'d, Output>,
        busy: PinDriver<'d, Input>,
        busy_when: Busy,
    ) -> Self {
        Self {
            spi,
            dc,
            reset,
            busy,
            busy_when,
        }
    }

    /// Resets the controller: the reset pin high for `high_ms`, low for
    /// `low_ms`, then high again and `after_ms` to wake up.
    ///
    /// # Errors
    /// When the pin cannot be set.
    pub fn reset(&mut self, (high_ms, low_ms, after_ms): (u32, u32, u32)) -> Result<()> {
        self.reset.set_high()?;
        FreeRtos::delay_ms(high_ms);
        self.reset.set_low()?;
        FreeRtos::delay_ms(low_ms);
        self.reset.set_high()?;
        FreeRtos::delay_ms(after_ms);
        Ok(())
    }

    /// Sends a command byte, then its data, if any.
    ///
    /// # Errors
    /// When SPI or the data/command pin fails.
    pub fn command(&mut self, cmd: u8, data: &[u8]) -> Result<()> {
        self.dc.set_low()?;
        self.spi.write(&[cmd])?;
        if !data.is_empty() {
            self.dc.set_high()?;
            self.spi.write(data)?;
        }
        Ok(())
    }

    fn busy(&self) -> bool {
        match self.busy_when {
            Busy::High => self.busy.is_high(),
            Busy::Low => self.busy.is_low(),
        }
    }

    /// Waits while the controller is busy.
    ///
    /// # Errors
    /// When it stays busy far longer than any refresh takes.
    pub fn wait(&self) -> Result<()> {
        let start = Instant::now();
        while self.busy() {
            if start.elapsed() > BUSY_TIMEOUT {
                bail!("e-paper stays busy");
            }
            FreeRtos::delay_ms(5);
        }
        Ok(())
    }
}
