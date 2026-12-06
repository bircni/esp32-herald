//! Plain data types shared by the UI, the HTTP API and the platforms.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};
use serde::{Deserialize, Serialize};

pub use crate::i18n::Language;

/// A view: one of the built-in ones, or a custom screen by its slot in
/// [`crate::screen::Screens`]. Names are resolved by the app, as custom
/// screens come and go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewId {
    Home,
    Forecast,
    Calendar,
    Screen(u8),
    /// The device's own state: address, MQTT, battery, settings. Reached
    /// by stepping through the pages or the web app, never by rotation.
    Info,
}

impl ViewId {
    /// The built-in views, in navigation order.
    pub const BUILT_IN: [Self; 3] = [Self::Home, Self::Forecast, Self::Calendar];

    /// The name of a built-in view; custom screens are named by the app.
    #[must_use]
    pub const fn built_in_name(self) -> Option<&'static str> {
        match self {
            Self::Home => Some("home"),
            Self::Forecast => Some("forecast"),
            Self::Calendar => Some("calendar"),
            Self::Info => Some("info"),
            Self::Screen(_) => None,
        }
    }

    #[must_use]
    pub fn built_in(name: &str) -> Option<Self> {
        Self::BUILT_IN
            .into_iter()
            .chain([Self::Info])
            .find(|v| v.built_in_name() == Some(name))
    }
}

/// In `rotate_views`: all custom screens, in name order.
pub const ALL_SCREENS: &str = "screens";

/// Colour of the dot in front of a feed item. Also its urgency: items are
/// listed in this order.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default,
)]
#[serde(rename_all = "lowercase")]
pub enum ItemColor {
    Red,
    Yellow,
    #[default]
    Blue,
    Green,
    Grey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeKind {
    #[default]
    Dark,
    Light,
}

/// How a screen that works both ways is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Orientation {
    /// The board's own way (see [`crate::Profile`]).
    #[default]
    Default,
    /// Taller than wide.
    Upright,
    /// Wider than tall.
    Landscape,
}

/// Colour of the on-board RGB LED.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Led {
    #[default]
    Off,
    Red,
    Green,
    Blue,
    Yellow,
    Cyan,
    Magenta,
    White,
}

impl Led {
    /// (red, green, blue) channels that should be lit.
    #[must_use]
    pub const fn channels(self) -> (bool, bool, bool) {
        match self {
            Self::Off => (false, false, false),
            Self::Red => (true, false, false),
            Self::Green => (false, true, false),
            Self::Blue => (false, false, true),
            Self::Yellow => (true, true, false),
            Self::Cyan => (false, true, true),
            Self::Magenta => (true, false, true),
            Self::White => (true, true, true),
        }
    }
}

/// Longest accepted hostname. ESP-IDF reads it back into 30 bytes.
pub const HOSTNAME_MAX: usize = 30;

/// A single DNS label (RFC 1123), short enough for ESP-IDF.
#[must_use]
pub fn valid_hostname(name: &str) -> bool {
    (1..=HOSTNAME_MAX).contains(&name.len())
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// A host name or IP address, at most 64 characters; may be empty.
fn valid_host(host: &str) -> bool {
    host.len() <= 64
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_:".contains(c))
}

/// User settings. Persisted as JSON and exposed through `/api/settings`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// POSIX TZ string, e.g. `CET-1CEST,M3.5.0,M10.5.0/3`.
    pub timezone: String,
    /// Time server, host name or IP address.
    pub ntp_server: String,
    pub theme: ThemeKind,
    /// Turns the picture by 180 degrees, for a board standing the other way
    /// round (e-paper boards).
    pub upside_down: bool,
    /// What the displays say: English or German.
    pub language: Language,
    /// Upright or landscape, on boards whose screen works both ways
    /// (`Profile::rotatable`); others ignore it.
    pub orientation: Orientation,
    /// Accent colour as `#RRGGBB`.
    pub accent_color: String,
    /// Backlight brightness in percent (5..=100).
    pub brightness: u8,
    /// Seconds without touch until the display sleeps. 0 = never.
    pub sleep_secs: u32,
    /// Optional shared secret required in the `X-Herald-Token` header.
    pub token: String,
    /// Network name: sent to the router over DHCP and announced over mDNS
    /// as `<hostname>.local`.
    pub hostname: String,
    /// Step through `rotate_views` on its own.
    pub rotate: bool,
    /// Seconds each view is shown while rotating (5..=3600).
    pub rotate_secs: u32,
    /// Views to rotate through, in this order: built-in view names, custom
    /// screen names, or `screens` for all custom screens. Names of screens
    /// that do not exist (yet) are skipped.
    pub rotate_views: Vec<String>,
    /// Built-in pages switched off (`home`, `forecast`, `calendar`): not
    /// shown, not paged to, not rotated.
    pub hidden: Vec<String>,
    /// Local time window (`HH:MM`) in which rotation runs. Equal values
    /// mean all day; `from` after `until` wraps past midnight.
    pub rotate_from: String,
    pub rotate_until: String,
    /// Dim the display or turn it off between `night_from` and
    /// `night_until` (local time; may wrap past midnight).
    pub night: bool,
    pub night_from: String,
    pub night_until: String,
    /// Backlight during the night in percent; 0 turns the display off.
    pub night_brightness: u8,
    /// MQTT broker host name or address. Empty switches MQTT off.
    pub mqtt_host: String,
    pub mqtt_port: u16,
    pub mqtt_user: String,
    pub mqtt_password: String,
    /// This display's own topics: `<prefix>/cmd/...` and `<prefix>/state/...`.
    pub mqtt_prefix: String,
    /// Where items, values and the weather come from, e.g. a prefix that
    /// several displays share. Empty means `<mqtt_prefix>/data`.
    pub mqtt_data_prefix: String,
    /// Values fed from other MQTT topics, by key.
    pub bindings: std::collections::BTreeMap<String, crate::values::Binding>,
}

impl Settings {
    /// The defaults for a board: black on white on black-and-white screens
    /// (e-paper), dark on colour ones.
    #[must_use]
    pub fn for_profile(profile: &crate::Profile) -> Self {
        let theme = if profile.color {
            ThemeKind::Dark
        } else {
            ThemeKind::Light
        };
        Self {
            theme,
            ..Self::default()
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            timezone: "CET-1CEST,M3.5.0,M10.5.0/3".into(),
            ntp_server: "pool.ntp.org".into(),
            theme: ThemeKind::Dark,
            upside_down: false,
            language: Language::En,
            orientation: Orientation::Default,
            accent_color: "#35D0FF".into(),
            brightness: 80,
            sleep_secs: 300,
            token: String::new(),
            hostname: "herald".into(),
            rotate: false,
            rotate_secs: 20,
            hidden: Vec::new(),
            rotate_views: ["home", "forecast", "calendar", ALL_SCREENS]
                .map(str::to_owned)
                .to_vec(),
            rotate_from: "00:00".into(),
            rotate_until: "00:00".into(),
            night: false,
            night_from: "22:00".into(),
            night_until: "07:00".into(),
            night_brightness: 0,
            mqtt_host: String::new(),
            mqtt_port: 1883,
            mqtt_user: String::new(),
            mqtt_password: String::new(),
            mqtt_prefix: "herald".into(),
            mqtt_data_prefix: String::new(),
            bindings: std::collections::BTreeMap::new(),
        }
    }
}

impl Settings {
    ///
    /// # Errors
    /// A message naming the first invalid setting.
    pub fn validate(&self) -> Result<(), String> {
        if self.timezone.is_empty() || self.timezone.len() > 64 {
            return Err("timezone must be 1..=64 characters".into());
        }
        if !self
            .timezone
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-,./:<>".contains(c))
        {
            return Err("timezone contains invalid characters".into());
        }
        if parse_hex_color(&self.accent_color).is_none() {
            return Err("accent_color must look like #RRGGBB".into());
        }
        if !(5..=100).contains(&self.brightness) {
            return Err("brightness must be 5..=100".into());
        }
        if self.sleep_secs > 86_400 {
            return Err("sleep_secs must be at most 86400".into());
        }
        if self.token.len() > 64 || !self.token.chars().all(|c| c.is_ascii_graphic()) {
            return Err("token must be at most 64 printable ASCII characters".into());
        }
        if !valid_hostname(&self.hostname) {
            return Err(format!(
                "hostname must be 1..={HOSTNAME_MAX} of a-z, A-Z, 0-9 and '-', not starting or ending with '-'"
            ));
        }
        if !(5..=3600).contains(&self.rotate_secs) {
            return Err("rotate_secs must be 5..=3600".into());
        }
        if self.rotate_views.is_empty() {
            return Err("rotate_views must name at least one view".into());
        }
        for (i, v) in self.rotate_views.iter().enumerate() {
            if ViewId::built_in(v).is_none() && v != ALL_SCREENS && !crate::screen::valid_name(v) {
                return Err(format!("rotate_views: {v:?} is not a view or screen name"));
            }
            if self.rotate_views[..i].contains(v) {
                return Err(format!("rotate_views lists {v} twice"));
            }
        }
        if parse_hhmm(&self.rotate_from).is_none() || parse_hhmm(&self.rotate_until).is_none() {
            return Err("rotate_from and rotate_until must look like HH:MM".into());
        }
        if parse_hhmm(&self.night_from).is_none() || parse_hhmm(&self.night_until).is_none() {
            return Err("night_from and night_until must look like HH:MM".into());
        }
        if self.night_brightness > 100 {
            return Err("night_brightness must be 0..=100".into());
        }
        if self.ntp_server.is_empty() || !valid_host(&self.ntp_server) {
            return Err("ntp_server must be a host name or IP address".into());
        }
        if !valid_host(&self.mqtt_host) {
            return Err("mqtt_host must be a host name or IP address".into());
        }
        if self.mqtt_port == 0 {
            return Err("mqtt_port must be 1..=65535".into());
        }
        for (name, value) in [
            ("mqtt_user", &self.mqtt_user),
            ("mqtt_password", &self.mqtt_password),
        ] {
            if value.len() > 64 || value.chars().any(char::is_control) {
                return Err(format!("{name} must be at most 64 characters"));
            }
        }
        if !valid_prefix(&self.mqtt_prefix) {
            return Err("mqtt_prefix must be 1..=32 of a-z, A-Z, 0-9, '-', '_', '/'".into());
        }
        if !self.mqtt_data_prefix.is_empty() && !valid_prefix(&self.mqtt_data_prefix) {
            return Err(
                "mqtt_data_prefix must be empty or 1..=32 of a-z, A-Z, 0-9, '-', '_', '/'".into(),
            );
        }
        if let Some(name) = self
            .hidden
            .iter()
            .find(|n| !crate::defaults::EDITABLE.contains(&n.as_str()))
        {
            return Err(format!(
                "hidden takes home, forecast or calendar, not {name:?}"
            ));
        }
        if self.bindings.len() > crate::values::MAX_BINDINGS {
            return Err(format!("at most {} bindings", crate::values::MAX_BINDINGS));
        }
        for (key, binding) in &self.bindings {
            if !crate::values::valid_key(key) || key.starts_with(crate::info::PREFIX) {
                return Err(format!("binding key {key:?} is not a value key"));
            }
            binding.validate()?;
        }
        Ok(())
    }

    /// Whether the rotation window includes `t`. Without a synchronised
    /// clock only an all-day window counts as open.
    #[must_use]
    pub fn in_rotate_window(&self, t: Option<&LocalTime>) -> bool {
        in_window(&self.rotate_from, &self.rotate_until, t).unwrap_or(false)
    }

    /// Whether night mode applies at `t`. Needs a synchronised clock, and
    /// equal times mean no night.
    #[must_use]
    pub fn is_night(&self, t: Option<&LocalTime>) -> bool {
        self.night
            && self.night_from != self.night_until
            && in_window(&self.night_from, &self.night_until, t) == Some(true)
    }

    /// Where items, values and the weather come from: the data prefix, or
    /// `<mqtt_prefix>/data` without one.
    #[must_use]
    pub fn data_prefix(&self) -> String {
        if self.mqtt_data_prefix.is_empty() {
            format!("{}/data", self.mqtt_prefix)
        } else {
            self.mqtt_data_prefix.clone()
        }
    }
}

/// A topic prefix: 1..=32 characters of letters, digits, `-`, `_` and
/// `/`, which neither starts nor ends with `/` nor has an empty level.
fn valid_prefix(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 32
        && !p.starts_with('/')
        && !p.ends_with('/')
        && !p.contains("//")
        && p.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_/".contains(c))
}

/// Whether `t` lies in the window `from..until` (`HH:MM`, wrapping past
/// midnight when `from` is later). Equal times cover the whole day. `None`
/// when the times are invalid, or when the window is not the whole day and
/// the clock is not synchronised.
fn in_window(from: &str, until: &str, t: Option<&LocalTime>) -> Option<bool> {
    let (from, until) = (parse_hhmm(from)?, parse_hhmm(until)?);
    if from == until {
        return Some(true);
    }
    let now = t?.minute_of_day();
    Some(if from < until {
        (from..until).contains(&now)
    } else {
        now >= from || now < until
    })
}

/// Parses `HH:MM` into minutes since midnight.
#[must_use]
pub fn parse_hhmm(s: &str) -> Option<u16> {
    let (h, m) = s.split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Parses `#RRGGBB` into an RGB565 colour.
#[must_use]
pub fn parse_hex_color(text: &str) -> Option<Rgb565> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    let (r, g, b) = ((value >> 16) as u8, (value >> 8) as u8, value as u8);
    Some(Rgb565::new(r >> 3, g >> 2, b >> 3))
}

/// A raw sample from the resistive touch controller (12-bit ADC values).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct RawTouch {
    pub x: u16,
    pub y: u16,
}

/// Deserialises an `f32` by way of `f64`.
///
/// serde's own `f32` visitor makes the Xtensa LLVM backend of the ESP Rust
/// toolchain abort ("Cannot select: `XtensaISD::PCREL_WRAPPER`"), so no type
/// in this crate may derive `Deserialize` for a bare `f32` field.
pub(crate) fn de_f32<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    f64::deserialize(d).map(|v| v as f32)
}

/// Maps raw touch ADC values to screen coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Calibration {
    pub swap_xy: bool,
    #[serde(deserialize_with = "de_f32")]
    pub ax: f32,
    #[serde(deserialize_with = "de_f32")]
    pub bx: f32,
    #[serde(deserialize_with = "de_f32")]
    pub ay: f32,
    #[serde(deserialize_with = "de_f32")]
    pub by: f32,
    /// Screen size the calibration was made for. A calibration from another
    /// layout (e.g. portrait) maps to the wrong place and is discarded.
    #[serde(default)]
    pub screen: (i32, i32),
}

impl Calibration {
    /// Raw values already are screen coordinates, on a screen of `width`
    /// by `height` (used by the simulator and boards without touch).
    #[must_use]
    pub const fn identity(width: i32, height: i32) -> Self {
        Self {
            swap_xy: false,
            ax: 1.0,
            bx: 0.0,
            ay: 1.0,
            by: 0.0,
            screen: (width, height),
        }
    }

    /// Whether the calibration was made for a screen of this size.
    #[must_use]
    pub fn fits(&self, width: i32, height: i32) -> bool {
        self.screen == (width, height)
    }

    #[must_use]
    pub fn map(&self, raw: RawTouch) -> Point {
        let (rx, ry) = if self.swap_xy {
            (raw.y, raw.x)
        } else {
            (raw.x, raw.y)
        };
        let x = (self.ax * f32::from(rx) + self.bx).round() as i32;
        let y = (self.ay * f32::from(ry) + self.by).round() as i32;
        let (w, h) = self.screen;
        Point::new(x.clamp(0, w - 1), y.clamp(0, h - 1))
    }

    /// Derives a calibration from the four corner targets, given in the order
    /// top-left, top-right, bottom-right, bottom-left, on a screen of `size`.
    #[must_use]
    pub fn from_corners(
        targets: &[Point; 4],
        raw: &[RawTouch; 4],
        size: (i32, i32),
    ) -> Option<Self> {
        let f = |v: u16| f32::from(v);
        // Does the raw X axis follow the screen X axis, or the screen Y axis?
        let dx_along_x = (f(raw[1].x) - f(raw[0].x)).abs() + (f(raw[2].x) - f(raw[3].x)).abs();
        let dx_along_y = (f(raw[3].x) - f(raw[0].x)).abs() + (f(raw[2].x) - f(raw[1].x)).abs();
        let swap_xy = dx_along_y > dx_along_x;
        let pick = |r: RawTouch| {
            if swap_xy {
                (f(r.y), f(r.x))
            } else {
                (f(r.x), f(r.y))
            }
        };
        let r = [pick(raw[0]), pick(raw[1]), pick(raw[2]), pick(raw[3])];

        let left = f32::midpoint(r[0].0, r[3].0);
        let right = f32::midpoint(r[1].0, r[2].0);
        let top = f32::midpoint(r[0].1, r[1].1);
        let bottom = f32::midpoint(r[2].1, r[3].1);
        // The corners must be clearly apart, otherwise the taps were bogus.
        if (right - left).abs() < 500.0 || (bottom - top).abs() < 500.0 {
            return None;
        }
        let (sx0, sx1) = (targets[0].x as f32, targets[1].x as f32);
        let (sy0, sy1) = (targets[0].y as f32, targets[3].y as f32);
        let ax = (sx1 - sx0) / (right - left);
        let ay = (sy1 - sy0) / (bottom - top);
        Some(Self {
            swap_xy,
            ax,
            bx: sx0 - ax * left,
            ay,
            by: sy0 - ay * top,
            screen: size,
        })
    }
}

/// 0 = Monday .. 6 = Sunday, for any Gregorian date.
#[must_use]
pub fn weekday_of(year: u16, month: u8, day: u8) -> u8 {
    // Sakamoto's method, which counts from Sunday.
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let (mut y, m, d) = (
        i32::from(year),
        usize::from(month.clamp(1, 12)),
        i32::from(day),
    );
    if m < 3 {
        y -= 1;
    }
    let sunday_based = (y + y / 4 - y / 100 + y / 400 + T[m - 1] + d).rem_euclid(7);
    ((sunday_based + 6) % 7) as u8
}

#[must_use]
pub const fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        _ => 31,
    }
}

/// Wall-clock time in the configured time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    /// 1..=12
    pub month: u8,
    /// 1..=31
    pub day: u8,
    /// 0 = Monday .. 6 = Sunday
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl LocalTime {
    #[must_use]
    pub fn minute_of_day(&self) -> u16 {
        u16::from(self.hour) * 60 + u16::from(self.minute)
    }

    /// 1 for 1 January.
    #[must_use]
    pub fn day_of_year(&self) -> u16 {
        (1..self.month)
            .map(|m| u16::from(days_in_month(self.year, m)))
            .sum::<u16>()
            + u16::from(self.day)
    }

    /// ISO 8601 week number.
    #[must_use]
    pub fn iso_week(&self) -> u8 {
        let thursday = i32::from(self.day_of_year()) - i32::from(self.weekday) + 3;
        let year_days = |y: u16| if days_in_month(y, 2) == 29 { 366 } else { 365 };
        if thursday < 1 {
            // Belongs to the last week of the previous year.
            let prev = self.year - 1;
            let dec31 = Self {
                year: prev,
                month: 12,
                day: 31,
                weekday: weekday_of(prev, 12, 31),
                ..*self
            };
            return dec31.iso_week();
        }
        if thursday > year_days(self.year) {
            return 1;
        }
        ((thursday - 1) / 7 + 1) as u8
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum NetState {
    #[default]
    Offline,
    Connecting {
        ssid: String,
    },
    Connected {
        ip: String,
    },
    /// The device runs its own access point and waits for `WiFi` credentials.
    Setup {
        ssid: String,
        password: String,
        /// Address of the device on its own network (ESP-IDF 5.5 uses
        /// 192.168.71.1, older versions 192.168.4.1).
        ip: String,
    },
}

/// Everything the platform tells the app on each tick.
#[derive(Clone, Debug, Default)]
pub struct Env {
    /// Monotonic milliseconds since boot.
    pub now_ms: u64,
    /// `None` until the clock has been synchronised.
    pub local: Option<LocalTime>,
    pub net: NetState,
    /// Seconds since 1970 (UTC), `None` until the clock is synchronised.
    pub unix_s: Option<i64>,
    /// `None` while MQTT is switched off, else whether the broker is connected.
    pub mqtt: Option<bool>,
    /// Signal strength of the `WiFi` connection in dBm.
    pub rssi: Option<i8>,
    /// Free heap in bytes, where the platform knows it.
    pub heap_free: Option<u32>,
    /// The firmware slot running now, e.g. `ota_0`; `None` without OTA.
    pub firmware_slot: Option<String>,
    /// `None` on boards without a battery.
    pub battery: Option<Battery>,
}

/// Turns raw battery readings into a steady charge.
///
/// One reading varies by tens of millivolts (ADC noise, load from `WiFi`
/// and the display), which near full is several percent; readings are
/// averaged over about a minute and the percentage only moves when the
/// average has really moved.
#[derive(Clone, Copy, Debug, Default)]
pub struct BatteryFilter {
    average_mv: Option<f32>,
    shown: Option<u8>,
}

impl BatteryFilter {
    /// Weight of a new reading; with one every 10 s, about a minute.
    const WEIGHT: f32 = 0.15;

    /// Takes one reading and returns the charge to show.
    pub fn push(&mut self, millivolts: u16) -> Battery {
        let mv = f32::from(millivolts);
        let average = self
            .average_mv
            .map_or(mv, |avg| avg + (mv - avg) * Self::WEIGHT);
        self.average_mv = Some(average);
        let now = Battery::from_millivolts(average.round() as u16);
        // Half a percent beyond the shown value before it moves.
        let precise = Battery::percent_at(average);
        let shown = match self.shown {
            Some(shown) if (precise - f32::from(shown)).abs() < 1.5 => shown,
            _ => now.percent,
        };
        self.shown = Some(shown);
        Battery {
            millivolts: average.round() as u16,
            percent: shown,
        }
    }
}

/// A battery's charge, read by the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub millivolts: u16,
    pub percent: u8,
}

impl Battery {
    /// Resting voltage of a lithium cell against its charge, from full to
    /// empty; the charge in between is interpolated.
    const CURVE: [(u16, u8); 11] = [
        (4200, 100),
        (4100, 90),
        (4000, 80),
        (3920, 70),
        (3870, 60),
        (3830, 50),
        (3790, 40),
        (3760, 30),
        (3730, 20),
        (3680, 10),
        (3300, 0),
    ];

    /// The charge at `millivolts`, unrounded.
    fn percent_at(millivolts: f32) -> f32 {
        Self::CURVE
            .windows(2)
            .find(|pair| millivolts >= f32::from(pair[1].0))
            .map_or(0.0, |pair| {
                let ((hi_mv, hi_pct), (lo_mv, lo_pct)) = (pair[0], pair[1]);
                if millivolts >= f32::from(hi_mv) {
                    return f32::from(hi_pct);
                }
                let frac = (millivolts - f32::from(lo_mv)) / f32::from(hi_mv - lo_mv);
                f32::from(lo_pct) + frac * f32::from(hi_pct - lo_pct)
            })
    }

    /// The charge of a single lithium cell at `millivolts`.
    #[must_use]
    pub fn from_millivolts(millivolts: u16) -> Self {
        let percent = Self::CURVE
            .windows(2)
            .find(|pair| millivolts >= pair[1].0)
            .map_or(0, |pair| {
                let ((hi_mv, hi_pct), (lo_mv, lo_pct)) = (pair[0], pair[1]);
                if millivolts >= hi_mv {
                    return hi_pct;
                }
                let span = u32::from(hi_mv - lo_mv);
                let above = u32::from(millivolts - lo_mv);
                let pct = u32::from(lo_pct) + above * u32::from(hi_pct - lo_pct) / span;
                pct as u8
            });
        Self {
            millivolts,
            percent,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beep {
    /// Two short beeps, asked for by a feed item.
    Notice,
}

/// Side effects the platform has to carry out after a tick or an API call.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    SaveSettings,
    SaveCalibration(Calibration),
    Beep(Beep),
    /// Forget the `WiFi` credentials and open the setup access point.
    StartWifiSetup,
    /// Store new `WiFi` credentials and reconnect.
    SetWifi {
        ssid: String,
        password: String,
    },
    /// Store [`crate::App::saved_screens_json`] on the device.
    SaveScreens,
    /// Store [`crate::App::icons`] (as JSON) on the device.
    SaveIcons,
    Restart,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noisy_battery_readings_give_a_steady_charge() {
        let mut f = BatteryFilter::default();
        assert_eq!(f.push(4140).percent, 94);
        // Readings jumping by 40 mV, as measured on the reTerminal.
        for mv in [4178, 4140, 4178, 4140, 4178, 4140, 4160, 4150] {
            let p = f.push(mv).percent;
            assert!((94..=96).contains(&p), "{mv}: {p}");
        }
        // A real drop comes through.
        for _ in 0..40 {
            f.push(4000);
        }
        assert_eq!(f.push(4000).percent, 80);
    }

    #[test]
    fn battery_charge_follows_the_cell_voltage() {
        let pct = |mv| Battery::from_millivolts(mv).percent;
        assert_eq!(pct(4300), 100, "charging");
        assert_eq!(pct(4200), 100);
        assert_eq!(pct(4050), 85);
        assert_eq!(pct(3830), 50);
        assert_eq!(pct(3300), 0);
        assert_eq!(pct(3000), 0, "flat");
    }

    #[test]
    fn hex_colors() {
        assert_eq!(parse_hex_color("#FFFFFF"), Some(Rgb565::WHITE));
        assert_eq!(parse_hex_color("#000000"), Some(Rgb565::BLACK));
        assert_eq!(parse_hex_color("#ff0000"), Some(Rgb565::RED));
        assert_eq!(parse_hex_color("FFFFFF"), None);
        assert_eq!(parse_hex_color("#FFF"), None);
        assert_eq!(parse_hex_color("#GGGGGG"), None);
        assert_eq!(parse_hex_color("#ääa"), None);
    }

    #[test]
    fn default_settings_are_valid() {
        assert_eq!(Settings::default().validate(), Ok(()));
        let paper = Settings::for_profile(&crate::Profile::RETERMINAL_E1001);
        assert_eq!(paper.theme, ThemeKind::Light, "e-paper is black on white");
        let tft = Settings::for_profile(&crate::Profile::FREENOVE_35);
        assert_eq!(tft.theme, ThemeKind::Dark);
    }

    #[test]
    fn settings_validation_rejects_bad_values() {
        let ok = Settings::default();
        let mut s = ok.clone();
        s.brightness = 0;
        assert!(s.validate().is_err());
        let mut s = ok.clone();
        s.timezone = "CET; rm -rf".into();
        assert!(s.validate().is_err());
        let mut s = ok.clone();
        s.accent_color = "blue".into();
        assert!(s.validate().is_err());
        let mut s = ok;
        s.token = "has space".into();
        assert!(s.validate().is_err());
    }

    const TARGETS: [Point; 4] = [
        Point::new(30, 30),
        Point::new(450, 30),
        Point::new(450, 290),
        Point::new(30, 290),
    ];

    #[test]
    fn calibration_plain_axes() {
        // raw = 10 * screen + 200
        let raw = TARGETS.map(|p| RawTouch {
            x: (p.x * 10 + 200) as u16,
            y: (p.y * 8 + 100) as u16,
        });
        let c = Calibration::from_corners(&TARGETS, &raw, (480, 320)).unwrap();
        assert!(!c.swap_xy);
        assert_eq!(c.map(RawTouch { x: 2600, y: 1380 }), Point::new(240, 160));
    }

    #[test]
    fn calibration_swapped_and_inverted_axes() {
        // raw.x follows screen Y, raw.y follows inverted screen X.
        let raw = TARGETS.map(|p| RawTouch {
            x: (p.y * 10 + 300) as u16,
            y: (4000 - p.x * 8) as u16,
        });
        let c = Calibration::from_corners(&TARGETS, &raw, (480, 320)).unwrap();
        assert!(c.swap_xy);
        let p = c.map(RawTouch {
            x: (160 * 10 + 300) as u16,
            y: (4000 - 240 * 8) as u16,
        });
        assert_eq!(p, Point::new(240, 160));
    }

    #[test]
    fn calibration_rejects_degenerate_taps() {
        let raw = [RawTouch { x: 2000, y: 2000 }; 4];
        assert_eq!(Calibration::from_corners(&TARGETS, &raw, (480, 320)), None);
    }

    #[test]
    fn calibration_survives_storage() {
        let c = Calibration {
            swap_xy: true,
            ax: 0.0912,
            bx: -22.5,
            ay: -0.1431,
            by: 512.0,
            screen: (480, 320),
        };
        let json = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<Calibration>(&json).unwrap(), c);
        // Whole numbers are written without a fraction by some tools.
        let c: Calibration = serde_json::from_str(
            r#"{"swap_xy":false,"ax":1,"bx":0,"ay":1,"by":0,"screen":[480,320]}"#,
        )
        .unwrap();
        assert_eq!(c, Calibration::identity(480, 320));
    }

    #[test]
    fn calibration_from_the_portrait_layout_does_not_fit() {
        let old: Calibration =
            serde_json::from_str(r#"{"swap_xy":true,"ax":0.1,"bx":0,"ay":0.1,"by":0}"#).unwrap();
        assert!(!old.fits(480, 320));
        assert!(Calibration::identity(480, 320).fits(480, 320));
    }

    #[test]
    fn calibration_clamps_to_screen() {
        let c = Calibration::identity(480, 320);
        assert_eq!(c.map(RawTouch { x: 4000, y: 4000 }), Point::new(479, 319));
    }

    #[test]
    fn date_formatting() {
        let t = LocalTime {
            year: 2026,
            month: 11,
            day: 19,
            weekday: 3,
            hour: 18,
            minute: 5,
            second: 0,
        };
        assert_eq!(t.minute_of_day(), 18 * 60 + 5);
    }

    fn date(year: u16, month: u8, day: u8) -> LocalTime {
        LocalTime {
            year,
            month,
            day,
            weekday: weekday_of(year, month, day),
            hour: 12,
            minute: 0,
            second: 0,
        }
    }

    #[test]
    fn calendar_arithmetic() {
        assert_eq!(weekday_of(2026, 11, 19), 3, "Thursday");
        assert_eq!(weekday_of(2024, 2, 29), 3, "Thursday");
        assert_eq!(weekday_of(2000, 1, 1), 5, "Saturday");
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2100, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(days_in_month(2026, 11), 30);
        assert_eq!(date(2026, 1, 1).day_of_year(), 1);
        assert_eq!(date(2024, 12, 31).day_of_year(), 366);
        // ISO weeks, including the edges of the year.
        assert_eq!(date(2026, 11, 19).iso_week(), 47);
        assert_eq!(date(2021, 1, 3).iso_week(), 53, "belongs to 2020");
        assert_eq!(date(2024, 12, 30).iso_week(), 1, "belongs to 2025");
        assert_eq!(date(2026, 1, 1).iso_week(), 1);
        assert_eq!(date(2027, 1, 1).iso_week(), 53, "belongs to 2026");
    }

    #[test]
    fn hhmm() {
        assert_eq!(parse_hhmm("00:00"), Some(0));
        assert_eq!(parse_hhmm("07:30"), Some(450));
        assert_eq!(parse_hhmm("23:59"), Some(1439));
        for bad in ["24:00", "7:30", "07:60", "0730", "", "ab:cd", "07:3"] {
            assert_eq!(parse_hhmm(bad), None, "{bad}");
        }
    }

    #[test]
    fn night_window() {
        let at = |hour, minute| LocalTime {
            year: 2026,
            month: 11,
            day: 22,
            weekday: 6,
            hour,
            minute,
            second: 0,
        };
        let mut s = Settings::default();
        assert!(!s.is_night(Some(&at(23, 0))), "off by default");
        s.night = true;
        assert!(s.is_night(Some(&at(23, 0))));
        assert!(s.is_night(Some(&at(6, 59))));
        assert!(!s.is_night(Some(&at(7, 0))));
        assert!(!s.is_night(None), "no night without a clock");
        s.night_until = s.night_from.clone();
        assert!(!s.is_night(Some(&at(23, 0))), "equal times mean no night");
    }

    #[test]
    fn rotate_window() {
        let at = |h: u8, m: u8| LocalTime {
            hour: h,
            minute: m,
            ..date(2026, 11, 19)
        };
        let mut s = Settings::default();
        assert!(s.in_rotate_window(None), "all day, even without a clock");
        assert!(s.in_rotate_window(Some(&at(3, 0))));

        s.rotate_from = "08:00".into();
        s.rotate_until = "18:30".into();
        assert!(!s.in_rotate_window(None));
        assert!(!s.in_rotate_window(Some(&at(7, 59))));
        assert!(s.in_rotate_window(Some(&at(8, 0))));
        assert!(s.in_rotate_window(Some(&at(18, 29))));
        assert!(!s.in_rotate_window(Some(&at(18, 30))));

        // Across midnight.
        s.rotate_from = "22:00".into();
        s.rotate_until = "06:00".into();
        assert!(s.in_rotate_window(Some(&at(23, 0))));
        assert!(s.in_rotate_window(Some(&at(5, 59))));
        assert!(!s.in_rotate_window(Some(&at(12, 0))));
    }

    #[test]
    fn mqtt_settings_are_validated() {
        let ok = Settings {
            mqtt_host: "192.168.1.10".into(),
            mqtt_prefix: "home/office/herald".into(),
            ..Settings::default()
        };
        assert_eq!(ok.validate(), Ok(()));
        assert_eq!(ok.data_prefix(), "home/office/herald/data");
        let shared = Settings {
            mqtt_data_prefix: "home/shared".into(),
            ..ok.clone()
        };
        assert_eq!(shared.validate(), Ok(()));
        assert_eq!(shared.data_prefix(), "home/shared");
        for broken in [
            Settings {
                mqtt_host: "evil host".into(),
                ..ok.clone()
            },
            Settings {
                mqtt_port: 0,
                ..ok.clone()
            },
            Settings {
                mqtt_password: "a\nb".into(),
                ..ok.clone()
            },
            Settings {
                mqtt_prefix: String::new(),
                ..ok.clone()
            },
            Settings {
                mqtt_prefix: "herald/#".into(),
                ..ok.clone()
            },
            Settings {
                mqtt_prefix: "herald/+/x".into(),
                ..ok.clone()
            },
            Settings {
                mqtt_prefix: "/herald".into(),
                ..ok.clone()
            },
            Settings {
                mqtt_prefix: "herald/".into(),
                ..ok.clone()
            },
            Settings {
                mqtt_prefix: "a//b".into(),
                ..ok.clone()
            },
            Settings {
                mqtt_data_prefix: "shared/#".into(),
                ..ok
            },
        ] {
            assert!(broken.validate().is_err(), "{broken:?}");
        }
    }

    #[test]
    fn ntp_server_must_be_a_host() {
        for ok in ["pool.ntp.org", "192.168.1.1", "fritz.box"] {
            let s = Settings {
                ntp_server: ok.into(),
                ..Settings::default()
            };
            assert_eq!(s.validate(), Ok(()), "{ok}");
        }
        for bad in ["", "ntp server", "a/b"] {
            let s = Settings {
                ntp_server: bad.into(),
                ..Settings::default()
            };
            assert!(s.validate().is_err(), "{bad}");
        }
    }

    #[test]
    fn hostnames_are_single_dns_labels() {
        for ok in ["herald", "Desk-Herald-2", "a", &"x".repeat(HOSTNAME_MAX)] {
            assert!(valid_hostname(ok), "{ok}");
        }
        for bad in [
            "",
            "-herald",
            "herald-",
            "desk herald",
            "desk.herald",
            "desk_herald",
            "büddy",
            &"x".repeat(HOSTNAME_MAX + 1),
        ] {
            assert!(!valid_hostname(bad), "{bad}");
        }
        let s = Settings {
            hostname: "desk.herald".into(),
            ..Settings::default()
        };
        assert!(s.validate().is_err());
    }

    #[test]
    fn rotation_settings_are_validated() {
        let ok = Settings::default();
        let mut s = ok.clone();
        s.rotate_secs = 2;
        assert!(s.validate().is_err());
        let mut s = ok.clone();
        s.rotate_views.clear();
        assert!(s.validate().is_err());
        let mut s = ok.clone();
        s.rotate_views = vec!["home".into(), "home".into()];
        assert!(s.validate().is_err());
        let mut s = ok.clone();
        s.rotate_views = vec!["Not A Name".into()];
        assert!(s.validate().is_err());
        let mut s = ok.clone();
        s.rotate_views = vec!["home".into(), "energy".into(), "screens".into()];
        assert_eq!(s.validate(), Ok(()), "screen names and 'screens' are fine");
        let mut s = ok;
        s.rotate_until = "25:00".into();
        assert!(s.validate().is_err());
    }

    #[test]
    fn settings_from_older_firmware_load_with_defaults() {
        // Settings that no longer exist are ignored.
        let s: Settings = serde_json::from_str(
            r#"{"brightness":40,"location":"Berlin","latitude":52.5,"longitude":13.4}"#,
        )
        .unwrap();
        assert_eq!(s.brightness, 40);
        assert_eq!(s.hostname, "herald");
        assert_eq!(s.rotate_views, ["home", "forecast", "calendar", "screens"]);
        assert!(!s.night);
        assert_eq!(s.validate(), Ok(()));
    }
}
