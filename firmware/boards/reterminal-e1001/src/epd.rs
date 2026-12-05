//! The 7.5" e-paper panel (GDEY075T7) with its `UltraChip` UC8179
//! controller, in black-and-white (KW) mode with the waveforms stored in
//! the controller.
//!
//! Every refresh starts from a reset and ends in deep sleep, so the panel
//! draws no power in between and no state is left to get out of step.
//! Both memories are written each time: "old" with what the panel shows,
//! "new" with the picture; a partial refresh only drives the pixels that
//! differ. Sequence and parameters follow Waveshare's and Good Display's
//! drivers for this panel.

use std::time::Instant;

use anyhow::Result;
use esp_idf_svc::hal::delay::FreeRtos;
use herald_epaper::{Bus, Panel};
use ui::{
    Profile,
    present::{
        Frame, Refresh,
        panel::{self, UC8179_800X480 as GEOMETRY},
    },
};

const PANEL_SETTING: u8 = 0x00;
const POWER_SETTING: u8 = 0x01;
const POWER_OFF: u8 = 0x02;
const POWER_ON: u8 = 0x04;
const BOOSTER: u8 = 0x06;
const DEEP_SLEEP: u8 = 0x07;
const WRITE_OLD: u8 = 0x10;
const REFRESH: u8 = 0x12;
const WRITE_NEW: u8 = 0x13;
const DUAL_SPI: u8 = 0x15;
const VCOM_DATA: u8 = 0x50;
const TCON: u8 = 0x60;
const RESOLUTION: u8 = 0x61;
const PARTIAL_WINDOW: u8 = 0x90;
const PARTIAL_IN: u8 = 0x91;
const PARTIAL_OUT: u8 = 0x92;
const CASCADE: u8 = 0xE0;
const FORCE_TEMP: u8 = 0xE5;

/// Black-and-white mode, waveforms from the controller's OTP, scanning up
/// and to the right, booster on.
const KW_OTP: u8 = 0x1F;
/// VCOM and data interval: a set bit is white (DDX = 01). The partial
/// one also leaves the border floating and copies "new" to "old" after the
/// refresh.
const VCOM_FULL: [u8; 2] = [0x11, 0x07];
const VCOM_PARTIAL: [u8; 2] = [0xA9, 0x07];
/// The fast waveform is picked by forcing the temperature the controller
/// reads its waveforms for (0x6E = 110 °C, the partial-refresh table).
const FAST_TEMP: u8 = 0x6E;
/// Deep sleep only takes this check code.
const SLEEP_CHECK: u8 = 0xA5;

const LAST_X: u16 = GEOMETRY.cols as u16 - 1;
const LAST_Y: u16 = GEOMETRY.rows as u16 - 1;

pub struct Epd<'d> {
    bus: Bus<'d>,
    /// What the panel shows, for the partial refresh to compare against.
    shown: Option<Vec<u8>>,
}

impl<'d> Epd<'d> {
    /// `bus` with [`herald_epaper::Busy::Low`].
    pub const fn new(bus: Bus<'d>) -> Self {
        Self { bus, shown: None }
    }

    /// Wakes the controller and sets it up for a refresh.
    fn init(&mut self, full: bool) -> Result<()> {
        self.bus.reset((20, 2, 20))?;
        self.bus.wait()?;
        self.bus.command(POWER_SETTING, &[0x07, 0x07, 0x3F, 0x3F])?;
        self.bus.command(BOOSTER, &[0x17, 0x17, 0x28, 0x17])?;
        self.bus.command(POWER_ON, &[])?;
        FreeRtos::delay_ms(100);
        self.bus.wait()?;
        self.bus.command(PANEL_SETTING, &[KW_OTP])?;
        let [w_hi, w_lo] = (GEOMETRY.cols as u16).to_be_bytes();
        let [h_hi, h_lo] = (GEOMETRY.rows as u16).to_be_bytes();
        self.bus.command(RESOLUTION, &[w_hi, w_lo, h_hi, h_lo])?;
        self.bus.command(DUAL_SPI, &[0x00])?;
        self.bus.command(TCON, &[0x22])?;
        if full {
            self.bus.command(VCOM_DATA, &VCOM_FULL)
        } else {
            self.bus.command(CASCADE, &[0x02])?;
            self.bus.command(FORCE_TEMP, &[FAST_TEMP])?;
            self.bus.command(VCOM_DATA, &VCOM_PARTIAL)
        }
    }

    /// The whole panel as the partial window.
    fn whole_window(&mut self) -> Result<()> {
        let [x_hi, x_lo] = LAST_X.to_be_bytes();
        let [y_hi, y_lo] = LAST_Y.to_be_bytes();
        // The last byte: refresh inside the window only.
        self.bus.command(
            PARTIAL_WINDOW,
            &[0x00, 0x00, x_hi, x_lo, 0x00, 0x00, y_hi, y_lo, 0x01],
        )
    }

    /// Shows `memory` in the panel's layout. Blocks until the panel is
    /// done (about 1 s partial, 4 s full).
    fn show_memory(&mut self, memory: &[u8], refresh: Refresh) -> Result<()> {
        let full = refresh == Refresh::Full || self.shown.is_none();
        let old = if full { None } else { self.shown.take() };
        self.init(full)?;
        if !full {
            self.bus.command(PARTIAL_IN, &[])?;
            self.whole_window()?;
        }
        self.bus
            .command(WRITE_OLD, old.as_deref().unwrap_or(memory))?;
        self.bus.command(WRITE_NEW, memory)?;
        self.bus.command(REFRESH, &[])?;
        FreeRtos::delay_ms(10);
        let started = Instant::now();
        let result = self.bus.wait();
        log::info!(
            "e-paper: {} refresh in {} ms",
            if full { "full" } else { "partial" },
            started.elapsed().as_millis()
        );
        result?;
        if !full {
            self.bus.command(PARTIAL_OUT, &[])?;
        }
        self.shown = Some(memory.to_vec());
        self.sleep()
    }

    /// Switches the high voltages off and the controller to deep sleep,
    /// until the next reset.
    fn sleep(&mut self) -> Result<()> {
        self.bus.command(POWER_OFF, &[])?;
        self.bus.wait()?;
        self.bus.command(DEEP_SLEEP, &[SLEEP_CHECK])
    }
}

impl Panel for Epd<'_> {
    const PROFILE: Profile = Profile::RETERMINAL_E1001;

    fn show(&mut self, frame: &Frame, upside_down: bool, refresh: Refresh) -> Result<()> {
        let memory = panel::pack(frame, GEOMETRY, upside_down);
        self.show_memory(&memory, refresh)
    }
}
