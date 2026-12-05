//! The 5.79" e-paper panel: two SSD1683 controllers in cascade, each
//! driving one half of the 792 pixel rows. Commands with the top bit set go
//! to the second controller, which scans its half mirrored.
//!
//! Sequence and parameters follow Elecrow's example code and the `ESPHome`
//! driver for this panel.

use std::time::Instant;

use anyhow::Result;
use esp_idf_svc::hal::delay::FreeRtos;
use herald_epaper::{Bus, Panel};
use ui::{
    Profile,
    present::{
        Frame, Refresh,
        panel::{self, SSD1683_CASCADE as GEOMETRY},
    },
};

const SECOND: u8 = 0x80;

const SOFT_RESET: u8 = 0x12;
const DATA_ENTRY: u8 = 0x11;
const SET_X_RANGE: u8 = 0x44;
const SET_Y_RANGE: u8 = 0x45;
const SET_X: u8 = 0x4E;
const SET_Y: u8 = 0x4F;
const BORDER: u8 = 0x3C;
const UPDATE_CTRL1: u8 = 0x21;
const UPDATE_SEQ: u8 = 0x22;
const UPDATE: u8 = 0x20;
const WRITE_NEW: u8 = 0x24;
const WRITE_OLD: u8 = 0x26;

const PANEL_ROW_BYTES: usize = GEOMETRY.row_bytes();
const PANEL_ROWS: usize = GEOMETRY.rows;
/// Each controller takes 50 bytes of a row; they share the middle byte.
const HALF: usize = PANEL_ROW_BYTES.div_ceil(2);
const SECOND_START: usize = PANEL_ROW_BYTES / 2;
/// Last byte column of a controller (0x31 = 49).
const LAST_X: u8 = (HALF - 1) as u8;
const LAST_Y: u16 = PANEL_ROWS as u16 - 1;

pub struct Epd<'d> {
    bus: Bus<'d>,
    /// What the panel shows, for the partial refresh to compare against.
    shown: Option<Vec<u8>>,
    /// One controller's half of the picture, reused.
    half: Vec<u8>,
}

impl<'d> Epd<'d> {
    /// `bus` with [`herald_epaper::Busy::High`].
    pub fn new(bus: Bus<'d>) -> Result<Self> {
        let mut epd = Self {
            bus,
            shown: None,
            half: vec![0; HALF * PANEL_ROWS],
        };
        epd.init()?;
        Ok(epd)
    }

    fn init(&mut self) -> Result<()> {
        self.bus.reset((100, 10, 10))?;
        self.command(SOFT_RESET, &[])?;
        FreeRtos::delay_ms(10);
        self.wait()?;
        let [y_lo, y_hi] = LAST_Y.to_le_bytes();
        // First controller: left to right; second: right to left.
        self.command(DATA_ENTRY, &[0x03])?;
        self.command(SET_X_RANGE, &[0x00, LAST_X])?;
        self.command(SET_Y_RANGE, &[0x00, 0x00, y_lo, y_hi])?;
        self.command(DATA_ENTRY | SECOND, &[0x02])?;
        self.command(SET_X_RANGE | SECOND, &[LAST_X, 0x00])?;
        self.command(SET_Y_RANGE | SECOND, &[0x00, 0x00, y_lo, y_hi])?;
        self.wait()
    }

    fn command(&mut self, cmd: u8, data: &[u8]) -> Result<()> {
        self.bus.command(cmd, data)
    }

    fn wait(&self) -> Result<()> {
        self.bus.wait()
    }

    fn home_cursors(&mut self) -> Result<()> {
        self.command(SET_X, &[0x00])?;
        self.command(SET_Y, &[0x00, 0x00])?;
        self.command(SET_X | SECOND, &[LAST_X])?;
        self.command(SET_Y | SECOND, &[0x00, 0x00])
    }

    /// Writes `frame` (in the panel's layout) to one of the two memories
    /// of both controllers.
    fn write(&mut self, memory: u8, frame: &[u8]) -> Result<()> {
        for (cmd, start) in [(memory, 0), (memory | SECOND, SECOND_START)] {
            for (row, out) in self.half.chunks_exact_mut(HALF).enumerate() {
                let from = row * PANEL_ROW_BYTES + start;
                out.copy_from_slice(&frame[from..from + HALF]);
            }
            let half = std::mem::take(&mut self.half);
            let result = self.command(cmd, &half);
            self.half = half;
            result?;
        }
        Ok(())
    }

    /// Shows `frame` in the panel's memory layout. Blocks until the panel
    /// is done (about 0.6 s partial, 3 s full).
    fn show_memory(&mut self, frame: &[u8], refresh: Refresh) -> Result<()> {
        let full = refresh == Refresh::Full || self.shown.is_none();
        self.wait()?;
        self.command(BORDER, &[if full { 0x05 } else { 0x80 }])?;
        self.command(UPDATE_CTRL1, &[if full { 0x40 } else { 0x00 }, 0x10])?;
        self.home_cursors()?;
        // A partial refresh drives only the pixels that differ from the
        // "old" memory, so that must hold what the panel shows.
        let old = if full { None } else { self.shown.take() };
        self.write(WRITE_OLD, old.as_deref().unwrap_or(frame))?;
        self.home_cursors()?;
        self.write(WRITE_NEW, frame)?;
        self.command(UPDATE_SEQ, &[if full { 0xF7 } else { 0xFF }])?;
        self.command(UPDATE, &[])?;
        FreeRtos::delay_ms(10);
        let started = Instant::now();
        let result = self.wait();
        log::info!(
            "e-paper: {} refresh in {} ms",
            if full { "full" } else { "partial" },
            started.elapsed().as_millis()
        );
        self.shown = Some(frame.to_vec());
        result
    }
}

impl Panel for Epd<'_> {
    const PROFILE: Profile = Profile::CROWPANEL_579;

    fn show(&mut self, frame: &Frame, upside_down: bool, refresh: Refresh) -> Result<()> {
        let memory = panel::pack(frame, GEOMETRY, upside_down);
        self.show_memory(&memory, refresh)
    }
}
