//! QR codes, so a phone's camera can join the setup network without
//! typing the password.

use embedded_graphics::{
    pixelcolor::{Rgb565, RgbColor},
    prelude::*,
};
use qrcodegen::{QrCode, QrCodeEcc};

use crate::gfx::{self, Canvas};

/// Light modules around the code that scanners need to find it.
const QUIET: i32 = 2;

/// The text phone cameras read as "join this `WiFi` network" (WPA).
#[must_use]
pub fn wifi_text(ssid: &str, password: &str) -> String {
    format!("WIFI:T:WPA;S:{};P:{};;", escape(ssid), escape(password))
}

/// Characters with a meaning in [`wifi_text`] get a backslash.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if matches!(ch, '\\' | ';' | ',' | ':' | '"') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Draws `text` as a QR code centred on `center`; returns the side drawn
/// (quiet zone included), 0 when it does not fit.
///
/// As large as fits in a square of `max` pixels with whole pixels per
/// module. Always dark on light, whatever the theme: not every scanner
/// reads inverted codes.
pub fn paint(c: &mut Canvas<'_>, text: &str, center: Point, max: i32) -> i32 {
    let Ok(code) = QrCode::encode_text(text, QrCodeEcc::Low) else {
        return 0;
    };
    let modules = code.size() + 2 * QUIET;
    let scale = max / modules;
    if scale < 1 {
        return 0;
    }
    let side = modules * scale;
    let top_left = center - Point::new(side / 2, side / 2);
    gfx::fill(
        c,
        gfx::rect(top_left.x, top_left.y, side as u32, side as u32),
        Rgb565::WHITE,
    );
    for y in 0..code.size() {
        for x in 0..code.size() {
            if code.get_module(x, y) {
                let at = top_left + Point::new((x + QUIET) * scale, (y + QUIET) * scale);
                gfx::fill(
                    c,
                    gfx::rect(at.x, at.y, scale as u32, scale as u32),
                    Rgb565::BLACK,
                );
            }
        }
    }
    side
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wifi_text_escapes_special_characters() {
        assert_eq!(
            wifi_text("Herald-1234", "secret12"),
            "WIFI:T:WPA;S:Herald-1234;P:secret12;;"
        );
        assert_eq!(
            wifi_text("a;b", r#"p:w,"\"#),
            r#"WIFI:T:WPA;S:a\;b;P:p\:w\,\"\\;;"#
        );
    }

    #[test]
    fn setup_code_fits_a_small_square() {
        let code = QrCode::encode_text(&wifi_text("Herald-ABCD", "abcd1234"), QrCodeEcc::Low)
            .unwrap_or_else(|e| panic!("{e:?}"));
        // Version 3 (29 modules): with the quiet zone, 4 pixels per module
        // fit in 132 pixels.
        assert!(code.size() <= 29, "size {}", code.size());
    }
}
