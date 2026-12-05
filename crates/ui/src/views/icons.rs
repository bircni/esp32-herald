//! Weather icons and symbols as outlines, the same as in the web app (see
//! [`crate::vector`]).

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::{
    gfx::Canvas,
    vector::{self, set},
    weather::Condition,
};

/// Small symbols for feed items and custom screens, named as in messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Symbol {
    Window,
    Door,
    Temperature,
    Humidity,
    Water,
    Power,
    Sun,
    Moon,
    Battery,
    Mail,
    Check,
    Warning,
    Info,
    Home,
    Car,
    Music,
    Clock,
    Bell,
    Wind,
}

impl Symbol {
    const fn markup(self) -> &'static str {
        match self {
            Self::Window => set::WINDOW,
            Self::Door => set::DOOR,
            Self::Temperature => set::TEMPERATURE,
            Self::Humidity => set::HUMIDITY,
            Self::Water => set::WATER,
            Self::Power => set::POWER,
            Self::Sun => set::SUN,
            Self::Moon => set::MOON,
            Self::Battery => set::BATTERY,
            Self::Mail => set::MAIL,
            Self::Check => set::CHECK,
            Self::Warning => set::WARNING,
            Self::Info => set::INFO,
            Self::Home => set::HOME,
            Self::Car => set::CAR,
            Self::Music => set::MUSIC,
            Self::Clock => set::CLOCK,
            Self::Bell => set::BELL,
            Self::Wind => set::WIND,
        }
    }
}

impl Symbol {
    /// The symbol called `name` in messages.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::from(name)).ok()
    }
}

/// An icon by name: a built-in symbol, or one uploaded to the device (see
/// [`crate::own_icons`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum IconRef {
    Builtin(Symbol),
    Own(String),
}

impl TryFrom<String> for IconRef {
    type Error = String;

    fn try_from(name: String) -> Result<Self, String> {
        Symbol::named(&name).map_or_else(
            || {
                if crate::own_icons::valid_name(&name) {
                    Ok(Self::Own(name.clone()))
                } else {
                    Err(format!("{name:?} is not an icon name"))
                }
            },
            |sym| Ok(Self::Builtin(sym)),
        )
    }
}

impl From<IconRef> for String {
    fn from(icon: IconRef) -> Self {
        match icon {
            IconRef::Builtin(sym) => serde_json::to_value(sym)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default(),
            IconRef::Own(name) => name,
        }
    }
}

/// Draws `icon` in a `size` x `size` box centred on `at`. An uploaded icon
/// that is not on the device shows as an empty square.
pub fn draw(
    c: &mut Canvas<'_>,
    own: &crate::own_icons::OwnIcons,
    icon: &IconRef,
    (at, size): (Point, u32),
    stroke: f32,
    color: Rgb565,
) {
    match icon {
        IconRef::Builtin(sym) => symbol(c, *sym, at, size, stroke, color),
        IconRef::Own(name) => {
            if let Some(bitmap) = own.get(name) {
                bitmap.draw(c, at, size, color);
            } else {
                let edge = size * 2 / 3;
                let square = embedded_graphics::primitives::Rectangle::with_center(
                    at,
                    Size::new(edge, edge),
                );
                crate::gfx::round_rect_outline(c, square, 2, 2, color);
            }
        }
    }
}

/// Draws `sym` in a `size` x `size` box centred on `at`, with a stroke of
/// `stroke` icon units (24 per icon).
pub fn symbol(c: &mut Canvas<'_>, sym: Symbol, at: Point, size: u32, stroke: f32, color: Rgb565) {
    vector::draw(c, sym.markup(), at, size, stroke, color);
}

/// Draws the icon for `condition` in a `size` x `size` box centred on `at`.
pub fn weather(
    c: &mut Canvas<'_>,
    at: Point,
    size: u32,
    condition: Condition,
    is_day: bool,
    stroke: f32,
    color: Rgb565,
) {
    let sky = if is_day { set::SUN } else { set::MOON };
    let up = format!(r#"<g transform="translate(0 -3)">{}</g>"#, set::CLOUD);
    let markup = match condition {
        Condition::Clear => sky.to_owned(),
        Condition::PartlyCloudy => format!(
            r#"<g transform="translate(-3 -3) scale(.7)">{sky}</g><g transform="translate(3 3) scale(.85)">{}</g>"#,
            set::CLOUD
        ),
        Condition::Cloudy => set::CLOUD.to_owned(),
        Condition::Fog => format!(r#"{up}<path d="M4 20h16M7 23h10"/>"#),
        Condition::Drizzle => format!(r#"{up}<path d="M9 19v1M15 19v1M12 21v1"/>"#),
        Condition::Rain => format!(r#"{up}<path d="m8 19-1 3M12 19l-1 3M16 19l-1 3"/>"#),
        Condition::Snow => format!(r#"{up}<path d="M8 20h.01M12 22h.01M16 20h.01"/>"#),
        Condition::Thunder => format!(r#"{up}<path d="m12 15-2 4h3l-2 4"/>"#),
    };
    vector::draw(c, &markup, at, size, stroke, color);
}
