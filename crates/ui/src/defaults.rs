//! The built-in pages as screens, for editing.
//!
//! Until a page is edited the device draws it as made (see
//! [`crate::views`] and [`crate::layout`]); these templates are where the
//! designer starts, one per layout, and saving one under the page's name
//! replaces the page. Deleting it brings the page back.

use serde_json::{Value, json};

use crate::layout::Layout;

/// Built-in pages that can be edited, by name.
pub const EDITABLE: [&str; 3] = ["home", "forecast", "calendar"];

/// A widget without its card.
fn bare(kind: &str) -> Value {
    json!({ "type": kind, "frame": false })
}

fn spanned(kind: &str, cols: u8, rows: u8) -> Value {
    json!({ "type": kind, "frame": false, "span": [cols, rows] })
}

fn grid(cols: u8, rows: u8, widgets: &[Value]) -> Value {
    json!({ "grid": { "cols": cols, "rows": rows }, "widgets": widgets })
}

/// The page `name` as a screen for `layout`; `None` for other names.
#[must_use]
pub fn template(name: &str, layout: Layout) -> Option<Value> {
    let screen = match (name, layout) {
        // Clock, date and weather on the left, the next hours and days in
        // the middle, the feed down the right.
        ("home", Layout::Wide(_)) => grid(
            3,
            4,
            &[
                bare("clock"),
                spanned("hours", 1, 2),
                spanned("feed", 1, 4),
                bare("date"),
                spanned("weather", 1, 2),
                spanned("days", 1, 2),
            ],
        ),
        // Everything stacked, the feed taking what is left.
        ("home", Layout::Portrait) => grid(
            1,
            8,
            &[
                bare("clock"),
                bare("date"),
                bare("weather"),
                bare("hours"),
                spanned("feed", 1, 3),
                bare("days"),
            ],
        ),
        ("home", Layout::Landscape) => grid(
            2,
            3,
            &[
                bare("clock"),
                bare("weather"),
                spanned("date", 2, 1),
                spanned("feed", 2, 1),
            ],
        ),
        ("forecast", Layout::Portrait) => {
            grid(1, 3, &[bare("weather"), bare("hours"), bare("days")])
        }
        ("forecast", Layout::Wide(_) | Layout::Landscape) => grid(
            2,
            2,
            &[bare("weather"), bare("hours"), spanned("days", 2, 1)],
        ),
        ("calendar", Layout::Portrait) => {
            grid(1, 4, &[bare("date"), bare("sun"), spanned("month", 1, 2)])
        }
        ("calendar", Layout::Wide(_) | Layout::Landscape) => grid(
            3,
            2,
            &[spanned("date", 2, 1), bare("sun"), spanned("month", 3, 1)],
        ),
        _ => return None,
    };
    Some(screen)
}

#[cfg(test)]
mod tests {
    use embedded_graphics::prelude::Size;

    use super::*;
    use crate::{screen, values::Values};

    #[test]
    fn every_default_is_a_valid_screen() {
        for layout in [
            Layout::Landscape,
            Layout::Portrait,
            Layout::Wide(Size::new(792, 272)),
            Layout::Wide(Size::new(800, 480)),
        ] {
            for name in EDITABLE {
                let t = template(name, layout).unwrap_or_else(|| panic!("{name} {layout:?}"));
                screen::check_template(&t).unwrap_or_else(|e| panic!("{name} {layout:?}: {e}"));
                screen::resolve(&t, &Values::default())
                    .unwrap_or_else(|e| panic!("{name} {layout:?}: {e}"));
            }
        }
        assert_eq!(template("info", Layout::Portrait), None);
    }
}
