//! Custom screens: whole views that other machines define, AWTRIX style.
//!
//! They are saved on the device (made in the web app, or sent over HTTP),
//! or pushed as MQTT messages (`<prefix>/data/screen/<name>`), which live
//! in RAM. Both join navigation and rotation next to the built-in views.
//! See [`Screen`] for the format.
//!
//! A screen is kept as its template, the JSON as sent, whose text may hold
//! placeholders (see [`crate::values`]); what is drawn is the template
//! filled with the current values, filled again when one of them changes.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    color::Color,
    de::{number, number_f32, numbers, opt_number, opt_number_f32, text},
    values::{self, MISSING, Values},
    views::icons::IconRef,
};

/// Screens kept at once.
pub const MAX_SCREENS: usize = 8;
/// Widgets on one screen.
pub const MAX_WIDGETS: usize = 12;
/// Most columns and rows of a grid.
pub const GRID_MAX: u8 = 8;
/// Rows of a list, tiles of a grid.
pub const MAX_ROWS: usize = 6;
/// Values of a chart.
pub const MAX_VALUES: usize = 48;
pub const NAME_MAX: usize = 24;
/// Names of built-in views, and the rotation entry for all screens.
const RESERVED: [&str; 5] = [
    "home",
    "forecast",
    "calendar",
    "info",
    crate::model::ALL_SCREENS,
];
const TEXT_MAX: usize = 120;
const LABEL_MAX: usize = 24;

/// One custom screen: an optional title and 1 to 6 widgets, laid out
/// automatically (1 full, 2 side by side, 3 in a row, 4 as 2x2, 5-6 as 3x2).
///
/// ```json
/// {"title": "Energy", "lifetime": 900, "widgets": [
///   {"type": "value", "label": "Solar", "value": 3.2, "unit": "kW", "color": "yellow"},
///   {"type": "gauge", "label": "Battery", "value": 64, "unit": "%"},
///   {"type": "chart", "label": "Today", "values": [0, 0.4, 1.8, 3.2], "unit": "kW"}]}
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Screen {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Seconds without an update after which the screen disappears.
    #[serde(
        default,
        deserialize_with = "opt_number",
        skip_serializing_if = "Option::is_none"
    )]
    pub lifetime: Option<u32>,
    /// Columns and rows to place the widgets in; without, they are laid
    /// out by count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<Grid>,
    pub widgets: Vec<Widget>,
    /// Where each widget goes, from its `span` and `frame` in the
    /// template; empty means the defaults.
    #[serde(skip)]
    pub places: Vec<Place>,
}

/// A grid for a screen's widgets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grid {
    pub cols: u8,
    pub rows: u8,
}

/// How a widget sits in the grid. In a template these are the widget's
/// `span` (`[columns, rows]`) and `frame` (`false` drops its card).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub span: (u8, u8),
    pub frame: bool,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            span: (1, 1),
            frame: true,
        }
    }
}

impl Screen {
    /// Where widget `i` goes.
    #[must_use]
    pub fn place(&self, i: usize) -> Place {
        self.places.get(i).copied().unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum Widget {
    /// A big number or word, with label and unit.
    Value {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        label: String,
        #[serde(deserialize_with = "text")]
        value: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        unit: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<Color>,
        /// A thinner number in the web app; kept for compatibility.
        #[serde(default, skip_serializing_if = "is_false")]
        digits: bool,
    },
    /// A value within a range, as a ring or a bar.
    Gauge {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        label: String,
        #[serde(deserialize_with = "number_f32")]
        value: f32,
        #[serde(default, deserialize_with = "number_f32")]
        min: f32,
        #[serde(default = "hundred", deserialize_with = "number_f32")]
        max: f32,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        unit: String,
        #[serde(default)]
        style: GaugeStyle,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<Color>,
        /// Colour bands: the first zone whose `to` is at least the value wins.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        zones: Vec<Zone>,
    },
    /// A line or bar chart.
    Chart {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        label: String,
        #[serde(deserialize_with = "numbers")]
        values: Vec<f32>,
        #[serde(
            default,
            deserialize_with = "opt_number_f32",
            skip_serializing_if = "Option::is_none"
        )]
        min: Option<f32>,
        #[serde(
            default,
            deserialize_with = "opt_number_f32",
            skip_serializing_if = "Option::is_none"
        )]
        max: Option<f32>,
        #[serde(default)]
        style: ChartStyle,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<Color>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        unit: String,
    },
    /// Label and value rows.
    List {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        label: String,
        rows: Vec<Row>,
    },
    /// Small tiles with label and value.
    Grid { tiles: Vec<Row> },
    /// A bar from 0 to `max`.
    Progress {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        label: String,
        #[serde(deserialize_with = "number_f32")]
        value: f32,
        #[serde(default = "hundred", deserialize_with = "number_f32")]
        max: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<Color>,
    },
    /// Time left until a Unix time; counts down on the device.
    Countdown {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        label: String,
        #[serde(deserialize_with = "number")]
        until: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<Color>,
    },
    /// A wrapped paragraph.
    /// Line breaks (`\n`) start a new line.
    Text {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        label: String,
        #[serde(deserialize_with = "text")]
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<Color>,
        #[serde(default)]
        size: TextSize,
    },
    /// A symbol with an optional label and value.
    Icon {
        icon: IconRef,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        label: String,
        #[serde(
            default,
            deserialize_with = "text",
            skip_serializing_if = "String::is_empty"
        )]
        value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<Color>,
    },
    /// The current time.
    Clock,
    /// The current weather.
    Weather,
    /// Today's weekday and date.
    Date,
    /// The next hours of the forecast.
    Hours,
    /// The next days of the forecast.
    Days,
    /// The feed, as many items as fit.
    Feed,
    /// This month, today marked.
    Month,
    /// Sunrise and sunset.
    Sun,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    #[serde(deserialize_with = "text")]
    pub label: String,
    #[serde(deserialize_with = "text")]
    pub value: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    #[serde(deserialize_with = "number_f32")]
    pub to: f32,
    pub color: Color,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GaugeStyle {
    #[default]
    Ring,
    Bar,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChartStyle {
    #[default]
    Line,
    Bar,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    Small,
    #[default]
    Medium,
    Large,
}

const fn hundred() -> f32 {
    100.0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "signature required by serde"
)]
const fn is_false(b: &bool) -> bool {
    !*b
}

/// 1 to 24 characters of `a-z 0-9 - _`; also the topic level, so no `/`.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    (1..=NAME_MAX).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

fn check_len(what: &str, s: &str, max: usize) -> Result<(), String> {
    if s.chars().count() > max {
        Err(format!("{what} must be at most {max} characters"))
    } else {
        Ok(())
    }
}

impl Screen {
    /// Checks the limits; parsing already checked types and names.
    ///
    /// # Errors
    /// A message naming the first widget and field that is out of range.
    pub fn validate(&self) -> Result<(), String> {
        check_len("title", &self.title, LABEL_MAX)?;
        if !(1..=MAX_WIDGETS).contains(&self.widgets.len()) {
            return Err(format!("a screen needs 1 to {MAX_WIDGETS} widgets"));
        }
        if self.lifetime == Some(0) {
            return Err("lifetime must be at least 1 second".to_owned());
        }
        for (i, w) in self.widgets.iter().enumerate() {
            w.validate().map_err(|e| format!("widget {}: {e}", i + 1))?;
        }
        if let Some(g) = self.grid {
            if !(1..=GRID_MAX).contains(&g.cols) || !(1..=GRID_MAX).contains(&g.rows) {
                return Err(format!("a grid has 1 to {GRID_MAX} columns and rows"));
            }
            for i in 0..self.widgets.len() {
                let (w, h) = self.place(i).span;
                if !(1..=g.cols).contains(&w) || !(1..=g.rows).contains(&h) {
                    return Err(format!(
                        "widget {}: span {w}x{h} does not fit the {}x{} grid",
                        i + 1,
                        g.cols,
                        g.rows
                    ));
                }
            }
        }
        Ok(())
    }
}

impl Widget {
    fn validate(&self) -> Result<(), String> {
        match self {
            Self::Value {
                label, value, unit, ..
            } => {
                check_len("label", label, LABEL_MAX)?;
                check_len("value", value, LABEL_MAX)?;
                check_len("unit", unit, 8)
            }
            Self::Gauge {
                label,
                value,
                min,
                max,
                unit,
                zones,
                ..
            } => {
                check_len("label", label, LABEL_MAX)?;
                check_len("unit", unit, 8)?;
                // Also rejects NaN, which compares as neither.
                if !value.is_finite() || min.partial_cmp(max) != Some(std::cmp::Ordering::Less) {
                    return Err("gauge needs a value and min below max".to_owned());
                }
                if zones.len() > MAX_ROWS {
                    return Err(format!("at most {MAX_ROWS} zones"));
                }
                Ok(())
            }
            Self::Chart {
                label,
                values,
                min,
                max,
                unit,
                ..
            } => {
                check_len("label", label, LABEL_MAX)?;
                check_len("unit", unit, 8)?;
                if values.is_empty() || values.len() > MAX_VALUES {
                    return Err(format!("chart needs 1 to {MAX_VALUES} values"));
                }
                if values.iter().any(|v| !v.is_finite()) {
                    return Err("chart values must be numbers".to_owned());
                }
                if let (Some(lo), Some(hi)) = (min, max)
                    && lo >= hi
                {
                    return Err("chart min must be below max".to_owned());
                }
                Ok(())
            }
            Self::List { label, rows } => {
                check_len("label", label, LABEL_MAX)?;
                check_rows(rows)
            }
            Self::Grid { tiles } => check_rows(tiles),
            Self::Progress {
                label, value, max, ..
            } => {
                check_len("label", label, LABEL_MAX)?;
                if !value.is_finite() || *max <= 0.0 {
                    return Err("progress needs a value and a max above 0".to_owned());
                }
                Ok(())
            }
            Self::Countdown { label, .. } => check_len("label", label, LABEL_MAX),
            Self::Text { label, text, .. } => {
                check_len("label", label, LABEL_MAX)?;
                check_len("text", text, TEXT_MAX)
            }
            Self::Icon { label, value, .. } => {
                check_len("label", label, LABEL_MAX)?;
                check_len("value", value, LABEL_MAX)
            }
            Self::Clock
            | Self::Weather
            | Self::Date
            | Self::Hours
            | Self::Days
            | Self::Feed
            | Self::Month
            | Self::Sun => Ok(()),
        }
    }
}

fn check_rows(rows: &[Row]) -> Result<(), String> {
    if rows.is_empty() || rows.len() > MAX_ROWS {
        return Err(format!("needs 1 to {MAX_ROWS} rows"));
    }
    for r in rows {
        check_len("label", &r.label, LABEL_MAX)?;
        check_len("value", &r.value, LABEL_MAX)?;
        check_len("unit", &r.unit, 8)?;
    }
    Ok(())
}

/// A stored screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    /// The JSON as sent, with its placeholders.
    pub template: Value,
    /// The keys its placeholders use.
    pub keys: BTreeSet<String>,
    /// The template filled with the current values: what is drawn.
    pub screen: Screen,
    /// Saved on the device; otherwise pushed over MQTT and kept in RAM.
    pub saved: bool,
    /// When it disappears, from `lifetime`.
    pub until_ms: Option<u64>,
    /// Hash of the content, for redraw keys; computed once on arrival.
    pub key: i64,
}

impl Entry {
    /// A screen kept in RAM, from its template.
    ///
    /// # Errors
    /// When the template is not a valid screen.
    pub fn new(name: &str, template: Value, values: &Values) -> Result<Self, String> {
        check_template(&template)?;
        let screen = resolve(&template, values)?;
        Ok(Self {
            name: name.to_owned(),
            keys: values::keys(&template),
            template,
            key: content_key(&screen),
            screen,
            saved: false,
            until_ms: None,
        })
    }

    /// Fills the screen again if it uses `key`; returns whether what is
    /// drawn changed.
    pub fn refill(&mut self, key: &str, values: &Values) -> bool {
        if !self.keys.contains(key) {
            return false;
        }
        // Checked on arrival; values cannot make a template invalid, only
        // widgets fall back to a dash.
        let Ok(screen) = resolve(&self.template, values) else {
            return false;
        };
        if screen == self.screen {
            return false;
        }
        self.key = content_key(&screen);
        self.screen = screen;
        true
    }
}

/// The screens in fixed slots, so a view can refer to one by its slot
/// while others come and go.
#[derive(Debug, Default)]
pub struct Screens {
    slots: [Option<Entry>; MAX_SCREENS],
    /// Changes whenever a screen is added, changed or removed.
    rev: u64,
}

impl Screens {
    /// Adds or replaces the screen `name`.
    ///
    /// # Errors
    /// When the name is invalid, the screen breaks a limit or all slots are
    /// taken.
    pub fn put(
        &mut self,
        name: &str,
        template: Value,
        values: &Values,
        now_ms: u64,
        saved: bool,
    ) -> Result<u8, String> {
        if !valid_name(name) {
            return Err(format!(
                "screen name must be 1..={NAME_MAX} characters of a-z, 0-9, '-', '_'"
            ));
        }
        if RESERVED.contains(&name) {
            return Err(format!(
                "{name:?} is taken by a built-in view; pick another name"
            ));
        }
        let mut entry = Entry::new(name, template, values)?;
        entry.saved = saved;
        entry.until_ms = entry.screen.lifetime.map(|s| now_ms + u64::from(s) * 1000);
        let slot = match self.slot(name) {
            Some(slot) => slot,
            None => self
                .slots
                .iter()
                .position(Option::is_none)
                .ok_or_else(|| format!("at most {MAX_SCREENS} screens; remove one first"))?
                as u8,
        };
        let cell = &mut self.slots[usize::from(slot)];
        if cell.as_ref() != Some(&entry) {
            *cell = Some(entry);
            self.rev += 1;
        }
        Ok(slot)
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let Some(slot) = self.slot(name) else {
            return false;
        };
        self.slots[usize::from(slot)] = None;
        self.rev += 1;
        true
    }

    /// Fills the screens that use `key` again, after its value changed.
    pub fn refill(&mut self, key: &str, values: &Values) {
        for entry in self.slots.iter_mut().flatten() {
            if entry.refill(key, values) {
                self.rev += 1;
            }
        }
    }

    /// Every key the screens use.
    #[must_use]
    pub fn keys(&self) -> BTreeSet<String> {
        self.slots
            .iter()
            .flatten()
            .flat_map(|e| e.keys.iter().cloned())
            .collect()
    }

    /// Drops screens whose lifetime ran out.
    pub fn expire(&mut self, now_ms: u64) {
        for cell in &mut self.slots {
            if cell
                .as_ref()
                .and_then(|e| e.until_ms)
                .is_some_and(|until| now_ms >= until)
            {
                *cell = None;
                self.rev += 1;
            }
        }
    }

    /// The screen called `name`.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<&Entry> {
        self.get(self.slot(name)?)
    }

    /// The saved screens' templates by name, as stored on the device.
    #[must_use]
    pub fn saved(&self) -> serde_json::Map<String, Value> {
        self.slots
            .iter()
            .flatten()
            .filter(|e| e.saved)
            .map(|e| (e.name.clone(), e.template.clone()))
            .collect()
    }

    #[must_use]
    pub fn slot(&self, name: &str) -> Option<u8> {
        self.slots
            .iter()
            .position(|e| e.as_ref().is_some_and(|e| e.name == name))
            .map(|i| i as u8)
    }

    #[must_use]
    pub fn get(&self, slot: u8) -> Option<&Entry> {
        self.slots.get(usize::from(slot))?.as_ref()
    }

    /// Slots of all screens, ordered by name.
    #[must_use]
    pub fn ordered(&self) -> Vec<u8> {
        let mut slots: Vec<u8> = (0..MAX_SCREENS as u8)
            .filter(|s| self.get(*s).is_some())
            .collect();
        slots.sort_by(|a, b| {
            let name = |s: &u8| self.get(*s).map(|e| e.name.as_str());
            name(a).cmp(&name(b))
        });
        slots
    }

    #[must_use]
    pub const fn rev(&self) -> u64 {
        self.rev
    }
}

/// Hash of what is drawn, for redraw keys.
fn content_key(screen: &Screen) -> i64 {
    let json = serde_json::to_string(screen).unwrap_or_default();
    crate::gfx::str_key(&format!("{json}{:?}", screen.places))
}

/// The parts of a screen besides its widgets.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Head {
    #[serde(default, deserialize_with = "text")]
    title: String,
    #[serde(default, deserialize_with = "opt_number")]
    lifetime: Option<u32>,
    #[serde(default)]
    grid: Option<Grid>,
}

/// Takes a widget's `span` and `frame` out of its JSON.
fn take_place(fields: &mut serde_json::Map<String, Value>) -> Result<Place, String> {
    let mut place = Place::default();
    if let Some(span) = fields.remove("span") {
        let pair: [u8; 2] = serde_json::from_value(span)
            .map_err(|_| "span is [columns, rows], e.g. [2, 1]".to_owned())?;
        place.span = pair.into();
    }
    if let Some(frame) = fields.remove("frame") {
        place.frame = frame
            .as_bool()
            .ok_or_else(|| "frame is true or false".to_owned())?;
    }
    Ok(place)
}

/// Fields whose value may be a list of rules instead of one choice. Text
/// first, so icon and colour rules compare the chosen value.
const RULED: [&str; 4] = ["value", "text", "icon", "color"];

/// Replaces rule lists in `value`, `text`, `icon` and `color` with the
/// first rule that matches, e.g. `[{"below": 0, "icon": "snow"}, {"above": 25, "icon":
/// "sun"}, {"icon": "cloud"}]`. A rule compares the widget's `value`, or
/// its own `of` (usually a placeholder), with `below`, `above` or `is`;
/// a rule without a condition always matches. Without a match the field
/// is left out.
fn apply_rules(fields: &mut serde_json::Map<String, Value>) {
    for field in RULED {
        let value = fields.get("value").cloned();
        let Some(Value::Array(rules)) = fields.get(field) else {
            continue;
        };
        let chosen = rules.iter().find_map(|rule| {
            // Without a subject only a rule without a condition matches.
            let subject = rule.get("of").or(value.as_ref()).unwrap_or(&Value::Null);
            matches(rule, subject).then(|| rule.get(field).cloned())?
        });
        match chosen {
            Some(v) => fields.insert(field.to_owned(), v),
            None => fields.remove(field),
        };
    }
}

fn matches(rule: &Value, subject: &Value) -> bool {
    let number = match subject {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        Value::Null | Value::Bool(_) | Value::Array(_) | Value::Object(_) => None,
    };
    let text = match subject {
        Value::String(s) => Some(s.as_str()),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_) => {
            None
        }
    };
    let limit = |key| rule.get(key).and_then(Value::as_f64);
    limit("below").is_none_or(|b| number.is_some_and(|n| n < b))
        && limit("above").is_none_or(|a| number.is_some_and(|n| n > a))
        && rule.get("is").is_none_or(|is| match is {
            Value::String(s) => text == Some(s.as_str()),
            Value::Number(n) => n
                .as_f64()
                .zip(number)
                .is_some_and(|(a, b)| (a - b).abs() < 1e-9),
            Value::Bool(b) => text == Some(if *b { "true" } else { "false" }),
            Value::Null | Value::Array(_) | Value::Object(_) => false,
        })
}

/// Every choice in a widget's rule lists must be valid on its own.
fn check_rules(widget: &Value) -> Result<(), String> {
    for field in RULED {
        let Some(Value::Array(rules)) = widget.get(field) else {
            continue;
        };
        for rule in rules {
            if !rule.is_object() {
                return Err(format!("{field} rules are objects"));
            }
            for key in rule.as_object().into_iter().flat_map(|o| o.keys()) {
                if !["below", "above", "is", "of", field].contains(&key.as_str()) {
                    return Err(format!("unknown {field} rule field {key:?}"));
                }
            }
            let Some(choice) = rule.get(field) else {
                return Err(format!("every {field} rule needs an {field}"));
            };
            let ok = match field {
                "icon" => serde_json::from_value::<IconRef>(choice.clone()).is_ok(),
                "color" => serde_json::from_value::<Color>(choice.clone()).is_ok(),
                _ => choice.is_string() || choice.is_number(),
            };
            if !ok {
                return Err(format!("{field} rule: {choice} is not a valid {field}"));
            }
        }
    }
    Ok(())
}

fn parts(template: &Value) -> Result<(Value, &[Value]), String> {
    let Value::Object(fields) = template else {
        return Err("a screen is a JSON object".to_owned());
    };
    let Some(Value::Array(widgets)) = fields.get("widgets") else {
        return Err("a screen needs a list of widgets".to_owned());
    };
    let mut head = fields.clone();
    head.remove("widgets");
    Ok((Value::Object(head), widgets))
}

/// The screen to draw: `template` filled with `values`. A widget that
/// cannot be drawn with the values it has (one is missing, or out of
/// range) shows its label and a dash.
///
/// # Errors
/// When the template is not a screen.
pub fn resolve(template: &Value, values: &Values) -> Result<Screen, String> {
    let (head, widgets) = parts(template)?;
    let head: Head =
        serde_json::from_value(values::fill(&head, values)).map_err(|e| e.to_string())?;
    let (widgets, places) = widgets
        .iter()
        .enumerate()
        .map(|(i, w)| resolve_widget(w, values).map_err(|e| format!("widget {}: {e}", i + 1)))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .unzip();
    let screen = Screen {
        title: head.title,
        lifetime: head.lifetime,
        grid: head.grid,
        widgets,
        places,
    };
    screen.validate()?;
    Ok(screen)
}

/// Widgets that take a unit from a placeholder's reading.
const UNIT_FROM_VALUE: [&str; 2] = ["value", "gauge"];

fn resolve_widget(template: &Value, values: &Values) -> Result<(Widget, Place), String> {
    let mut filled = values::fill(template, values);
    let fields = filled
        .as_object_mut()
        .ok_or_else(|| "a widget is a JSON object".to_owned())?;
    let place = take_place(fields)?;
    apply_rules(fields);
    let takes_unit = template
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|t| UNIT_FROM_VALUE.contains(&t));
    if takes_unit
        && let Some(fields) = filled.as_object_mut()
        && fields
            .get("unit")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        && let Some(unit) = template
            .get("value")
            .and_then(|v| values::unit_of(v, values))
    {
        fields.insert("unit".to_owned(), Value::from(unit));
    }
    let label = filled
        .get("label")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let parsed = serde_json::from_value::<Widget>(filled)
        .map_err(|e| e.to_string())
        .and_then(|w| w.validate().map(|()| w));
    match parsed {
        Ok(w) => Ok((w, place)),
        Err(_) if !values::keys(template).is_empty() => Ok((
            Widget::Value {
                label,
                value: MISSING.to_owned(),
                unit: String::new(),
                color: None,
                digits: false,
            },
            place,
        )),
        Err(e) => Err(e),
    }
}

/// Checks a template as if every placeholder had a value: `"0"`, or
/// `[0]` for a chart's values. So mistakes show when the screen is sent, not
/// later when its values arrive.
///
/// # Errors
/// A message naming the first widget and field that is wrong.
pub fn check_template(template: &Value) -> Result<(), String> {
    let (head, widgets) = parts(template)?;
    let head = serde_json::from_value::<Head>(sample(&head, "")).map_err(|e| e.to_string())?;
    let (widgets, places) = widgets
        .iter()
        .enumerate()
        .map(|(i, w)| check_widget(w).map_err(|e| format!("widget {}: {e}", i + 1)))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .unzip();
    let screen = Screen {
        title: String::new(),
        lifetime: None,
        grid: head.grid,
        widgets,
        places,
    };
    screen.validate()
}

fn check_widget(template: &Value) -> Result<(Widget, Place), String> {
    check_rules(template)?;
    let mut filled = sample(template, "");
    let fields = filled
        .as_object_mut()
        .ok_or_else(|| "a widget is a JSON object".to_owned())?;
    let place = take_place(fields)?;
    apply_rules(fields);
    let widget = serde_json::from_value::<Widget>(filled).map_err(|e| e.to_string())?;
    Ok((widget, place))
}

/// `template` with each placeholder replaced by a sample value; `field`
/// is the name the value sits under.
fn sample(template: &Value, field: &str) -> Value {
    match template {
        Value::String(s) if !values::keys(template).is_empty() => {
            let whole = values::keys(template).len() == 1 && s.starts_with('{') && s.ends_with('}');
            if whole && field == "values" {
                serde_json::json!([0])
            } else {
                Value::from("0")
            }
        }
        Value::Array(items) => Value::Array(items.iter().map(|v| sample(v, field)).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(k, v)| {
                    let v = if k == "type" { v.clone() } else { sample(v, k) };
                    (k.clone(), v)
                })
                .collect(),
        ),
        Value::String(_) | Value::Null | Value::Bool(_) | Value::Number(_) => template.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::icons::Symbol;

    fn parse(json: &str) -> Result<Screen, String> {
        let s: Screen = serde_json::from_str(json).map_err(|e| e.to_string())?;
        s.validate()?;
        Ok(s)
    }

    #[test]
    fn every_widget_type_parses_and_round_trips() {
        let json = r##"{"title":"All","widgets":[
            {"type":"value","label":"Solar","value":3.2,"unit":"kW","color":"yellow","digits":true},
            {"type":"gauge","label":"Battery","value":"64","unit":"%","style":"bar","zones":[{"to":20,"color":"red"},{"to":100,"color":"#00FF00"}]},
            {"type":"chart","values":[1,"2",3],"style":"bar","max":5},
            {"type":"list","rows":[{"label":"Kitchen","value":21.5,"unit":"°C"}]},
            {"type":"grid","tiles":[{"label":"CO2","value":812,"color":[255,128,0]}]},
            {"type":"countdown","label":"Train","until":1800000000}
        ]}"##;
        let s = parse(json).unwrap();
        assert_eq!(s.widgets.len(), 6);
        let back: Screen = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(
            back, s,
            "serialising and parsing again gives the same screen"
        );

        for extra in [
            r#"{"type":"progress","value":40}"#,
            r#"{"type":"text","text":"Hello there","size":"large"}"#,
            r#"{"type":"icon","icon":"window","label":"Kitchen","value":"open","color":"red"}"#,
            r#"{"type":"clock"}"#,
            r#"{"type":"weather"}"#,
        ] {
            parse(&format!(r#"{{"widgets":[{extra}]}}"#)).unwrap();
        }
    }

    #[test]
    fn limits_and_mistakes_are_reported() {
        for (bad, needle) in [
            (r#"{"widgets":[]}"#, "1 to 12"),
            (r#"{"widgets":[{"type":"dial"}]}"#, "unknown variant"),
            (r#"{"widgets":[{"type":"value"}]}"#, "missing field"),
            (
                r#"{"widgets":[{"type":"gauge","value":1,"min":5,"max":5}]}"#,
                "widget 1",
            ),
            (r#"{"widgets":[{"type":"chart","values":[]}]}"#, "1 to 48"),
            (r#"{"widgets":[{"type":"list","rows":[]}]}"#, "rows"),
            // Any icon name may be uploaded; only malformed ones are wrong.
            (
                r#"{"widgets":[{"type":"icon","icon":"Uni Corn"}]}"#,
                "not an icon name",
            ),
            (r#"{"lifetime":0,"widgets":[{"type":"clock"}]}"#, "lifetime"),
            (r#"{"widgets":[{"type":"clock"}],"wat":1}"#, "unknown field"),
        ] {
            let err = parse(bad).unwrap_err();
            assert!(err.contains(needle), "{bad}: {err}");
        }
    }

    #[test]
    fn grids_spans_frames_and_rules() {
        use serde_json::json;
        let mut values = Values::default();
        let template = json!({"grid": {"cols": 3, "rows": 2}, "widgets": [
            {"type": "clock", "frame": false},
            {"type": "hours"},
            {"type": "feed", "span": [1, 2]},
            {"type": "icon", "value": "{temp}", "icon": [
                {"below": 0, "icon": "warning"}, {"above": 25, "icon": "sun"}, {"icon": "temperature"}
            ], "color": [{"above": 25, "color": "red"}]},
            {"type": "days"}
        ]});
        check_template(&template).unwrap();
        let shown = |values: &Values| resolve(&template, values).unwrap();
        let s = shown(&values);
        assert_eq!(s.grid, Some(Grid { cols: 3, rows: 2 }));
        assert!(!s.place(0).frame);
        assert_eq!(s.place(2).span, (1, 2));
        let icon = |s: &Screen| {
            let Widget::Icon { icon, color, .. } = &s.widgets[3] else {
                panic!("an icon widget");
            };
            (icon.clone(), *color)
        };
        assert_eq!(
            icon(&s).0,
            IconRef::Builtin(Symbol::Temperature),
            "no value: the catch-all"
        );
        values.set("temp", Some(reading(json!(30)))).unwrap();
        assert_eq!(
            icon(&shown(&values)),
            (IconRef::Builtin(Symbol::Sun), Some(Color::Red))
        );
        values.set("temp", Some(reading(json!(-4)))).unwrap();
        assert_eq!(
            icon(&shown(&values)),
            (IconRef::Builtin(Symbol::Warning), None)
        );

        for (bad, needle) in [
            (
                json!({"grid": {"cols": 9, "rows": 1}, "widgets": [{"type": "clock"}]}),
                "1 to 8",
            ),
            (
                json!({"grid": {"cols": 2, "rows": 1}, "widgets": [{"type": "clock", "span": [3, 1]}]}),
                "does not fit",
            ),
            (
                json!({"widgets": [{"type": "clock", "span": 2}]}),
                "span is",
            ),
            (
                json!({"widgets": [{"type": "icon", "icon": [{"icon": "Not An Icon"}]}]}),
                "not a valid icon",
            ),
            (
                json!({"widgets": [{"type": "icon", "icon": [{"when": 1, "icon": "sun"}]}]}),
                "unknown icon rule",
            ),
        ] {
            let err = check_template(&bad).unwrap_err();
            assert!(err.contains(needle), "{bad}: {err}");
        }
    }

    #[test]
    fn text_follows_rules_too() {
        use serde_json::json;
        // A text widget has no value: rules compare their own `of`, and
        // one without a condition always matches.
        let text = json!({"widgets": [{"type": "text",
            "text": [{"of": "{b}", "is": "-", "text": "{a}"}, {"text": "{a} and {b}"}]}]});
        check_template(&text).unwrap();
        let shown = resolve(&text, &Values::default()).unwrap();
        assert!(matches!(&shown.widgets[0], Widget::Text { text, .. } if text == "-"));
        let template = json!({"widgets": [{"type": "icon", "label": "Open",
            "value": [{"of": "{open}", "is": "-", "value": "all closed"}, {"value": "{open}"}],
            "icon": [{"is": "all closed", "icon": "check"}, {"icon": "window"}]}]});
        check_template(&template).unwrap();
        let mut values = Values::default();
        let shown = |values: &Values| match resolve(&template, values).unwrap().widgets.remove(0) {
            Widget::Icon { icon, value, .. } => (icon, value),
            Widget::Value { .. }
            | Widget::Gauge { .. }
            | Widget::Chart { .. }
            | Widget::List { .. }
            | Widget::Grid { .. }
            | Widget::Progress { .. }
            | Widget::Countdown { .. }
            | Widget::Text { .. }
            | Widget::Clock
            | Widget::Weather
            | Widget::Date
            | Widget::Hours
            | Widget::Days
            | Widget::Feed
            | Widget::Month
            | Widget::Sun => panic!("an icon widget"),
        };
        assert_eq!(
            shown(&values),
            (IconRef::Builtin(Symbol::Check), "all closed".to_owned())
        );
        values.set("open", Some(reading(json!("kitchen")))).unwrap();
        assert_eq!(
            shown(&values),
            (IconRef::Builtin(Symbol::Window), "kitchen".to_owned())
        );
    }

    #[test]
    fn store_keeps_slots_and_order() {
        let clock = || serde_json::json!({"widgets": [{"type": "clock"}]});
        let none = Values::default();
        let mut s = Screens::default();
        let zed = s.put("zed", clock(), &none, 0, false).unwrap();
        let alpha = s.put("alpha", clock(), &none, 0, false).unwrap();
        assert_eq!(s.ordered(), [alpha, zed], "ordered by name");
        let rev = s.rev();
        assert_eq!(
            s.put("zed", clock(), &none, 0, false).unwrap(),
            zed,
            "same slot"
        );
        assert_eq!(s.rev(), rev, "unchanged screen keeps the revision");
        s.put("Bad Name", clock(), &none, 0, false).unwrap_err();
        for i in 0..MAX_SCREENS - 2 {
            s.put(&format!("s{i}"), clock(), &none, 0, false).unwrap();
        }
        assert!(
            s.put("one-too-many", clock(), &none, 0, false)
                .unwrap_err()
                .contains("at most")
        );
        for taken in ["home", "forecast", "calendar", "screens"] {
            let err = s.put(taken, clock(), &none, 0, false).unwrap_err();
            assert!(err.contains("built-in"), "{taken}: {err}");
        }
        assert!(s.remove("alpha"));
        assert!(!s.remove("alpha"));
        assert_eq!(s.slot("zed"), Some(zed), "others keep their slot");
    }

    #[test]
    fn lifetime_removes_stale_screens() {
        let mut s = Screens::default();
        let screen = serde_json::json!({"lifetime": 10, "widgets": [{"type": "clock"}]});
        s.put("temp", screen, &Values::default(), 1_000, false)
            .unwrap();
        s.expire(10_999);
        assert!(s.slot("temp").is_some());
        s.expire(11_000);
        assert!(s.slot("temp").is_none());
    }

    fn reading(v: serde_json::Value) -> crate::values::Reading {
        crate::values::Reading {
            value: v,
            unit: String::new(),
        }
    }

    #[test]
    fn placeholders_fill_from_values_and_refill_on_change() {
        use serde_json::json;
        let template = json!({"title": "Power {who}", "widgets": [
            {"type": "value", "label": "Solar", "value": "{solar:.1}"},
            {"type": "gauge", "label": "Battery", "value": "{battery}"},
            {"type": "chart", "label": "Today", "values": "{today}"}
        ]});
        let mut values = Values::default();
        let mut s = Screens::default();
        let slot = s.put("power", template, &values, 0, false).unwrap();
        let shown = |s: &Screens| s.get(slot).unwrap().screen.clone();
        // Nothing set yet: dashes, labels kept.
        let first = shown(&s);
        assert_eq!(first.title, "Power -");
        for w in &first.widgets {
            assert!(
                matches!(w, Widget::Value { value, .. } if value == MISSING),
                "{w:?}"
            );
        }
        assert!(matches!(&first.widgets[1], Widget::Value { label, .. } if label == "Battery"));
        assert_eq!(
            s.keys().into_iter().collect::<Vec<_>>(),
            ["battery", "solar", "today", "who"]
        );

        let rev = s.rev();
        values.set("battery", Some(reading(json!(64)))).unwrap();
        s.refill("battery", &values);
        assert!(s.rev() > rev, "a used value redraws");
        assert!(
            matches!(shown(&s).widgets[1], Widget::Gauge { value, .. } if (value - 64.0).abs() < 0.01)
        );

        values
            .set("today", Some(reading(json!([0, 1.5, 3]))))
            .unwrap();
        values.set("solar", Some(reading(json!(3.247)))).unwrap();
        s.refill("today", &values);
        s.refill("solar", &values);
        let now = shown(&s);
        assert!(matches!(&now.widgets[2], Widget::Chart { values, .. } if values.len() == 3));
        assert!(matches!(&now.widgets[0], Widget::Value { value, .. } if value == "3.2"));

        let rev = s.rev();
        values.set("other", Some(reading(json!(1)))).unwrap();
        s.refill("other", &values);
        assert_eq!(s.rev(), rev, "an unused value changes nothing");
    }

    #[test]
    #[expect(
        clippy::literal_string_with_formatting_args,
        reason = "placeholders look like format arguments"
    )]
    fn units_come_from_readings_and_templates_are_checked() {
        use serde_json::json;
        let mut values = Values::default();
        let r = crate::values::parse_reading(r#"{"value": 21, "unit": "°C"}"#.as_bytes()).unwrap();
        values.set("temp", Some(r)).unwrap();
        let t = json!({"widgets": [{"type": "value", "value": "{temp}"}]});
        let screen = resolve(&t, &values).unwrap();
        assert!(matches!(&screen.widgets[0], Widget::Value { unit, .. } if unit == "°C"));

        for (bad, needle) in [
            (
                json!({"widgets": [{"type": "dial", "value": "{x}"}]}),
                "unknown variant",
            ),
            (
                json!({"widgets": [{"type": "gauge", "label": "{x}"}]}),
                "missing field",
            ),
            (json!({"widgets": "{x}"}), "list of widgets"),
            (json!([1]), "JSON object"),
        ] {
            let err = check_template(&bad).unwrap_err();
            assert!(err.contains(needle), "{bad}: {err}");
        }
        check_template(&json!({"widgets": [
            {"type": "chart", "values": "{today}", "max": "{top}"},
            {"type": "countdown", "until": "{train}"},
            {"type": "list", "rows": [{"label": "{a}", "value": "{b:.1}"}]}
        ]}))
        .unwrap();
    }
}
