//! Icons of one's own, AWTRIX style.
//!
//! Small one-colour bitmaps uploaded to the device and used by name like
//! the built-in symbols, in icon widgets and icon rules. The web app turns
//! a picture into this form; the device needs no image decoder.
//!
//! ```json
//! {"w": 8, "h": 8, "bits": "3C42A581A599423C"}
//! ```
//!
//! `bits` is hex, row by row from the top, each row padded to whole
//! bytes, the leftmost pixel in a byte's top bit; a set bit is drawn.

use std::collections::BTreeMap;

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};
use serde_json::{Value, json};

use crate::gfx::{self, Canvas};

/// Icons kept at once.
pub const MAX_ICONS: usize = 16;
/// Largest side in pixels.
pub const MAX_SIDE: u8 = 32;

/// 1 to 24 characters of `a-z 0-9 - _`, like screen names.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    crate::screen::valid_name(name)
}

/// One icon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bitmap {
    w: u8,
    h: u8,
    bits: Vec<u8>,
}

impl Bitmap {
    const fn row_bytes(w: u8) -> usize {
        (w as usize).div_ceil(8)
    }

    /// An icon from its JSON form.
    ///
    /// # Errors
    /// When a field is missing, the size is out of range, or `bits` is not
    /// hex of the right length.
    pub fn parse(json: &Value) -> Result<Self, String> {
        let side = |key| {
            json.get(key)
                .and_then(Value::as_u64)
                .and_then(|v| u8::try_from(v).ok())
                .filter(|v| (1..=MAX_SIDE).contains(v))
                .ok_or_else(|| format!("{key} must be 1..={MAX_SIDE}"))
        };
        let (w, h) = (side("w")?, side("h")?);
        let hex = json
            .get("bits")
            .and_then(Value::as_str)
            .ok_or_else(|| "bits must be a hex string".to_owned())?;
        let want = Self::row_bytes(w) * usize::from(h);
        if hex.len() != want * 2 {
            return Err(format!("bits must be {} hex digits for {w}x{h}", want * 2));
        }
        let bits = (0..want)
            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16))
            .collect::<Result<_, _>>()
            .map_err(|_| "bits must be hex".to_owned())?;
        if let Some(extra) = json
            .as_object()
            .and_then(|o| o.keys().find(|k| !["w", "h", "bits"].contains(&k.as_str())))
        {
            return Err(format!("unknown field {extra:?}"));
        }
        Ok(Self { w, h, bits })
    }

    #[must_use]
    pub fn to_json(&self) -> Value {
        let hex = self.bits.iter().fold(String::new(), |mut hex, b| {
            use std::fmt::Write;
            let _ = write!(hex, "{b:02X}");
            hex
        });
        json!({ "w": self.w, "h": self.h, "bits": hex })
    }

    fn set(&self, x: u8, y: u8) -> bool {
        let i = usize::from(y) * Self::row_bytes(self.w) + usize::from(x) / 8;
        self.bits[i] & (0x80 >> (x % 8)) != 0
    }

    /// Draws the icon as large as fits a `size` x `size` box centred on
    /// `at`, in whole pixels per icon pixel where it can.
    pub fn draw(&self, c: &mut Canvas<'_>, at: Point, size: u32, color: Rgb565) {
        let longest = u32::from(self.w.max(self.h));
        let scale = (size / longest).max(1);
        let (w, h) = (u32::from(self.w) * scale, u32::from(self.h) * scale);
        let left = at.x - (w / 2) as i32;
        let top = at.y - (h / 2) as i32;
        for y in 0..self.h {
            for x in 0..self.w {
                if self.set(x, y) {
                    let px = left + (u32::from(x) * scale) as i32;
                    let py = top + (u32::from(y) * scale) as i32;
                    gfx::fill(c, gfx::rect(px, py, scale, scale), color);
                }
            }
        }
    }
}

/// The uploaded icons.
#[derive(Debug, Default)]
pub struct OwnIcons {
    map: BTreeMap<String, Bitmap>,
    rev: u64,
}

impl OwnIcons {
    /// Adds or replaces an icon.
    ///
    /// # Errors
    /// When the name is invalid, taken by a built-in symbol, or all places
    /// are taken.
    pub fn put(&mut self, name: &str, icon: Bitmap) -> Result<(), String> {
        if !valid_name(name) {
            return Err("icon name must be 1..=24 characters of a-z, 0-9, '-', '_'".to_owned());
        }
        if crate::views::icons::Symbol::named(name).is_some() {
            return Err(format!("{name:?} is a built-in icon; pick another name"));
        }
        if self.map.len() >= MAX_ICONS && !self.map.contains_key(name) {
            return Err(format!("at most {MAX_ICONS} icons; remove one first"));
        }
        self.map.insert(name.to_owned(), icon);
        self.rev += 1;
        Ok(())
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let removed = self.map.remove(name).is_some();
        if removed {
            self.rev += 1;
        }
        removed
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Bitmap> {
        self.map.get(name)
    }

    /// Changes whenever an icon is added, changed or removed.
    #[must_use]
    pub const fn rev(&self) -> u64 {
        self.rev
    }

    /// All icons by name, as stored and as `GET /api/icons` returns them.
    #[must_use]
    pub fn to_json(&self) -> Value {
        Value::Object(
            self.map
                .iter()
                .map(|(name, icon)| (name.clone(), icon.to_json()))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_parse_and_round_trip() {
        let smile = json!({"w": 8, "h": 8, "bits": "3C42A581A599423C"});
        let icon = Bitmap::parse(&smile).unwrap();
        assert!(icon.set(2, 0) && !icon.set(0, 0));
        assert_eq!(icon.to_json(), smile);
        // 10 wide: rows of two bytes.
        Bitmap::parse(&json!({"w": 10, "h": 1, "bits": "FFC0"})).unwrap();
        for bad in [
            json!({"w": 8, "h": 8, "bits": "3C"}),
            json!({"w": 0, "h": 8, "bits": ""}),
            json!({"w": 33, "h": 1, "bits": "FFFFFFFFFF"}),
            json!({"w": 8, "h": 1, "bits": "ZZ"}),
            json!({"w": 8, "h": 1, "bits": "FF", "extra": 1}),
        ] {
            Bitmap::parse(&bad).unwrap_err();
        }
    }

    #[test]
    fn names_are_checked() {
        let icon = Bitmap::parse(&json!({"w": 1, "h": 1, "bits": "80"})).unwrap();
        let mut icons = OwnIcons::default();
        icons.put("plant", icon.clone()).unwrap();
        icons.put("sun", icon.clone()).unwrap_err();
        icons.put("Bad Name", icon.clone()).unwrap_err();
        for i in 1..MAX_ICONS {
            icons.put(&format!("i{i}"), icon.clone()).unwrap();
        }
        icons.put("full", icon).unwrap_err();
        assert!(icons.remove("plant"));
        assert!(!icons.remove("plant"));
    }
}
