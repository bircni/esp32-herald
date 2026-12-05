//! Seeed reTerminal E1001: ESP32-S3R8 (8 MB PSRAM) with 32 MB flash, a
//! 7.5" 800x480 black-and-white e-paper (GDEY075T7, `UltraChip` UC8179
//! controller), three buttons, no touch.
//!
//! The pins are taken from `Peripherals` in `main.rs`; this table documents
//! them. From Seeed's wiki (Arduino and `ESPHome` examples).
//!
//! | Function            | GPIO | Notes                                |
//! |---------------------|------|--------------------------------------|
//! | E-paper SCK         | 7    | shared with the SD card              |
//! | E-paper MOSI        | 9    | shared with the SD card              |
//! | E-paper CS          | 10   |                                      |
//! | E-paper DC          | 11   |                                      |
//! | E-paper reset       | 12   | low resets                           |
//! | E-paper busy        | 13   | low while refreshing                 |
//! | Green button        | 3    | right; low when pressed              |
//! | White button        | 4    | middle; low when pressed             |
//! | White button        | 5    | left; low when pressed               |
//! | Battery voltage     | 1    | ADC, through a 1:2 divider           |
//! | Battery divider     | 21   | high switches the divider on         |
//!
//! Not used yet: LED (6, low lights it), buzzer (45), I2C with an `SHT4x`
//! and a `PCF8563` clock (SDA 19, SCL 20), SD card (MISO 8, CS 14, detect
//! 15, power 16).

pub const NAME: &str = "Seeed reTerminal E1001";

/// After switching the battery divider on, before reading.
pub const BATTERY_SETTLE_MS: u32 = 10;
/// Samples averaged into one battery reading.
pub const BATTERY_SAMPLES: usize = 16;

/// The UC8179 takes up to 20 MHz for writes; Seeed's example uses 2.
pub const EPD_SPI_HZ: u32 = 10_000_000;
