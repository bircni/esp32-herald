//! Values: live readings, each under a key, that fill the placeholders in
//! screens. A screen says `{solar} kW`; a sender publishes `3.2` to
//! `<prefix>/data/value/solar`.
//!
//! Values live in RAM only. Senders publish them retained, so they come
//! back from the broker after a restart, and frequent readings never wear
//! the flash.
//!
//! Placeholders, in any text of a screen except a widget's `type`:
//!
//! | Template            | Value      | Result                  |
//! |---------------------|------------|-------------------------|
//! | `"{solar}"`         | `3.2`      | `"3.2"`                 |
//! | `"{solar:.1}"`      | `3.247`    | `"3.2"`                 |
//! | `"Window {kitchen}"`| `"open"`   | `"Window open"`         |
//! | `"{today}"`         | `[0, 0.4]` | `[0, 0.4]` (a list)     |
//! | `"{missing}"`       | none       | `"-"`                   |
//!
//! Values become text, which number fields take as well (see
//! [`crate::de`]), so any field can be a placeholder. A string that is
//! one placeholder of a list becomes the list, for a chart's values.
//! `{{` and `}}` are literal braces.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Shown for a placeholder without a value. ASCII: the display fonts
/// have no dashes beyond it.
pub const MISSING: &str = "-";
/// Values kept at once.
pub const MAX_VALUES: usize = 64;
pub const KEY_MAX: usize = 24;
/// Longest text value.
const TEXT_MAX: usize = 120;
/// Longest list value (a chart's points).
const LIST_MAX: usize = crate::screen::MAX_VALUES;

/// Where a value comes from besides its own topic: any MQTT topic, and
/// optionally one field of the JSON published there, e.g. `power` or
/// `state.temperature` (`.` steps into objects and lists).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub topic: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub field: String,
}

/// Bindings kept at once.
pub const MAX_BINDINGS: usize = 32;

impl Binding {
    /// # Errors
    /// When the topic has wildcards or is too long, or the field too long.
    pub fn validate(&self) -> Result<(), String> {
        let t = &self.topic;
        if t.is_empty() || t.len() > 128 || t.contains(['+', '#']) {
            return Err(format!(
                "binding topic {t:?} must be 1..=128 characters without + or #"
            ));
        }
        if self.field.len() > 64 {
            return Err("binding field must be at most 64 characters".to_owned());
        }
        Ok(())
    }

    /// The reading in `payload` for this binding.
    ///
    /// # Errors
    /// When the payload is no reading, or has no such field.
    pub fn reading(&self, payload: &[u8]) -> Result<Reading, String> {
        if self.field.is_empty() {
            return parse_reading(payload);
        }
        let json: Value = serde_json::from_slice(payload).map_err(|_| {
            format!(
                "{} is not JSON, so it has no field {:?}",
                self.topic, self.field
            )
        })?;
        let mut at = &json;
        for step in self.field.split('.') {
            at = match at {
                Value::Object(fields) => fields.get(step),
                Value::Array(items) => step.parse::<usize>().ok().and_then(|i| items.get(i)),
                Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => None,
            }
            .ok_or_else(|| format!("{} has no field {:?}", self.topic, self.field))?;
        }
        check(at)?;
        Ok(Reading {
            value: at.clone(),
            unit: String::new(),
        })
    }
}

/// One reading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// A number, a string or a list of numbers.
    pub value: Value,
    /// Used where a placeholder fills a widget's value and the widget has
    /// no unit of its own.
    pub unit: String,
}

/// 1 to 24 characters of `a-z 0-9 _ - .`, like item ids.
#[must_use]
pub fn valid_key(key: &str) -> bool {
    (1..=KEY_MAX).contains(&key.len())
        && key.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'.')
        })
}

/// A reading from a message body: a JSON number, string or list of
/// numbers, `{"value": …, "unit": "…"}`, or plain text.
///
/// # Errors
/// When the body is not UTF-8, the value has another type, or is too long.
pub fn parse_reading(body: &[u8]) -> Result<Reading, String> {
    let text = std::str::from_utf8(body).map_err(|_| "value must be UTF-8 text".to_owned())?;
    let text = text.trim();
    let json = serde_json::from_str::<Value>(text).unwrap_or_else(|_| Value::from(text));
    let (value, unit) = match json {
        Value::Object(mut fields) => {
            let value = fields
                .remove("value")
                .ok_or_else(|| "an object value needs a \"value\" field".to_owned())?;
            let unit = match fields.remove("unit") {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(u)) => u,
                Some(_) => return Err("unit must be text".to_owned()),
            };
            if let Some(extra) = fields.keys().next() {
                return Err(format!("unknown field {extra:?}; use value and unit"));
            }
            (value, unit)
        }
        other @ (Value::Null
        | Value::Bool(_)
        | Value::Number(_)
        | Value::String(_)
        | Value::Array(_)) => (other, String::new()),
    };
    check(&value)?;
    if unit.chars().count() > 8 {
        return Err("unit must be at most 8 characters".to_owned());
    }
    Ok(Reading { value, unit })
}

fn check(value: &Value) -> Result<(), String> {
    match value {
        Value::Number(_) | Value::Bool(_) => Ok(()),
        Value::String(s) if s.chars().count() <= TEXT_MAX => Ok(()),
        Value::String(_) => Err(format!("text values are at most {TEXT_MAX} characters")),
        Value::Array(items) if items.len() <= LIST_MAX && items.iter().all(Value::is_number) => {
            Ok(())
        }
        Value::Array(_) => Err(format!("lists hold at most {LIST_MAX} numbers")),
        Value::Null | Value::Object(_) => Err("a value is a number, text or list".to_owned()),
    }
}

/// The current readings.
#[derive(Debug, Default)]
pub struct Values {
    map: BTreeMap<String, Reading>,
}

impl Values {
    /// Sets or, with `None`, removes `key`. Returns whether anything
    /// changed.
    ///
    /// # Errors
    /// When the key is invalid or the store is full.
    pub fn set(&mut self, key: &str, reading: Option<Reading>) -> Result<bool, String> {
        if !valid_key(key) {
            return Err(format!(
                "value key must be 1..={KEY_MAX} characters of a-z, 0-9, '_', '-', '.'"
            ));
        }
        let Some(reading) = reading else {
            return Ok(self.map.remove(key).is_some());
        };
        if self.map.len() >= MAX_VALUES && !self.map.contains_key(key) {
            return Err(format!("at most {MAX_VALUES} values; remove one first"));
        }
        if self.map.get(key) == Some(&reading) {
            return Ok(false);
        }
        self.map.insert(key.to_owned(), reading);
        Ok(true)
    }

    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Reading> {
        self.map.get(key)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &Reading)> {
        self.map.iter()
    }
}

/// One piece of a template string.
#[derive(Debug, PartialEq, Eq)]
enum Part<'a> {
    Text(&'a str),
    Hole {
        key: &'a str,
        decimals: Option<usize>,
    },
}

/// Splits a string into text and placeholders. Anything that is not a
/// well-formed placeholder stays text.
fn parts(s: &str) -> Vec<Part<'_>> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(open) = rest.find(['{', '}']) {
        let (before, from) = rest.split_at(open);
        if !before.is_empty() {
            out.push(Part::Text(before));
        }
        if let Some(after) = from.strip_prefix("{{") {
            out.push(Part::Text("{"));
            rest = after;
        } else if let Some(after) = from.strip_prefix("}}") {
            out.push(Part::Text("}"));
            rest = after;
        } else if let Some((part, after)) = hole(from) {
            out.push(part);
            rest = after;
        } else {
            out.push(Part::Text(&from[..1]));
            rest = &from[1..];
        }
    }
    if !rest.is_empty() {
        out.push(Part::Text(rest));
    }
    out
}

/// `{key}` or `{key:.N}` at the start of `s`, and what follows it.
fn hole(s: &str) -> Option<(Part<'_>, &str)> {
    let inner = s.strip_prefix('{')?;
    let close = inner.find('}')?;
    let (spec, after) = (&inner[..close], &inner[close + 1..]);
    let (key, format) = spec
        .split_once(':')
        .map_or((spec, None), |(k, f)| (k, Some(f)));
    if !valid_key(key) {
        return None;
    }
    let decimals = match format {
        None => None,
        Some(f) => Some(f.strip_prefix('.')?.parse().ok().filter(|d| *d <= 6)?),
    };
    Some((Part::Hole { key, decimals }, after))
}

/// A value as text: numbers without a trailing `.0`, lists comma
/// separated.
fn display(value: &Value, decimals: Option<usize>) -> String {
    match (value, decimals) {
        (Value::Number(n), Some(d)) => n
            .as_f64()
            .map_or_else(|| n.to_string(), |f| format!("{f:.d$}")),
        (Value::Number(n), None) => n.to_string(),
        (Value::String(s), _) => s.clone(),
        (Value::Bool(b), _) => b.to_string(),
        (Value::Array(items), _) => items
            .iter()
            .map(|v| display(v, decimals))
            .collect::<Vec<_>>()
            .join(", "),
        (Value::Null | Value::Object(_), _) => MISSING.to_owned(),
    }
}

/// `template` with its placeholders filled from `values`. The `type` of
/// an object is never filled.
#[must_use]
pub fn fill(template: &Value, values: &Values) -> Value {
    match template {
        Value::String(s) => fill_str(s, values),
        Value::Array(items) => Value::Array(items.iter().map(|v| fill(v, values)).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(k, v)| {
                    let v = if k == "type" {
                        v.clone()
                    } else {
                        fill(v, values)
                    };
                    (k.clone(), v)
                })
                .collect(),
        ),
        Value::Null | Value::Bool(_) | Value::Number(_) => template.clone(),
    }
}

fn fill_str(s: &str, values: &Values) -> Value {
    let parts = parts(s);
    if let [Part::Hole { key, decimals }] = parts.as_slice()
        && let Some(r) = values.get(key)
        && r.value.is_array()
        && decimals.is_none()
    {
        return r.value.clone();
    }
    let mut out = String::with_capacity(s.len());
    for part in parts {
        match part {
            Part::Text(t) => out.push_str(t),
            Part::Hole { key, decimals } => match values.get(key) {
                Some(r) => out.push_str(&display(&r.value, decimals)),
                None => out.push_str(MISSING),
            },
        }
    }
    Value::from(out)
}

/// Every key a template's placeholders use.
#[must_use]
pub fn keys(template: &Value) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    collect_keys(template, &mut out);
    out
}

fn collect_keys(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::String(s) => {
            for part in parts(s) {
                if let Part::Hole { key, .. } = part {
                    out.insert(key.to_owned());
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|i| collect_keys(i, out)),
        Value::Object(fields) => fields
            .iter()
            .filter(|(k, _)| *k != "type")
            .for_each(|(_, v)| collect_keys(v, out)),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// The unit a placeholder's value brings, when `field` is exactly one
/// placeholder whose reading has a unit.
#[must_use]
pub fn unit_of(field: &Value, values: &Values) -> Option<String> {
    let Value::String(s) = field else {
        return None;
    };
    match parts(s).as_slice() {
        [Part::Hole { key, .. }] => values
            .get(key)
            .map(|r| r.unit.clone())
            .filter(|u| !u.is_empty()),
        _ => None,
    }
}

#[cfg(test)]
#[expect(
    clippy::literal_string_with_formatting_args,
    reason = "placeholders look like format arguments"
)]
mod tests {
    use serde_json::json;

    use super::*;

    fn values(pairs: &[(&str, Value)]) -> Values {
        let mut v = Values::default();
        for (k, value) in pairs {
            let reading = Reading {
                value: value.clone(),
                unit: String::new(),
            };
            v.set(k, Some(reading)).unwrap_or_else(|e| panic!("{e}"));
        }
        v
    }

    #[test]
    fn readings_parse_from_payloads() {
        let r = |s: &str| parse_reading(s.as_bytes());
        assert_eq!(r("3.2").map(|r| r.value), Ok(json!(3.2)));
        assert_eq!(r(" open ").map(|r| r.value), Ok(json!("open")));
        assert_eq!(r(r#""21""#).map(|r| r.value), Ok(json!("21")));
        assert_eq!(r("[0, 0.5, 2]").map(|r| r.value), Ok(json!([0, 0.5, 2])));
        let with_unit = r(r#"{"value": 21.5, "unit": "°C"}"#).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            (with_unit.value, with_unit.unit.as_str()),
            (json!(21.5), "°C")
        );
        r(r#"{"unit": "x"}"#).unwrap_err();
        r(r#"{"value": 1, "extra": 2}"#).unwrap_err();
        r(r#"["a"]"#).unwrap_err();
        r(&"x".repeat(121)).unwrap_err();
    }

    #[test]
    fn keys_are_checked_and_the_store_is_bounded() {
        let mut v = Values::default();
        let one = || {
            Some(Reading {
                value: json!(1),
                unit: String::new(),
            })
        };
        v.set("Bad Key", one()).unwrap_err();
        assert_eq!(v.set("a", one()), Ok(true));
        assert_eq!(v.set("a", one()), Ok(false), "unchanged");
        for i in 1..MAX_VALUES {
            v.set(&format!("k{i}"), one())
                .unwrap_or_else(|e| panic!("{e}"));
        }
        v.set("full", one()).unwrap_err();
        assert_eq!(v.set("a", None), Ok(true));
        assert_eq!(v.set("a", None), Ok(false));
    }

    #[test]
    fn placeholders_are_filled() {
        let v = values(&[
            ("solar", json!(3.247)),
            ("door", json!("open")),
            ("today", json!([0, 0.5])),
        ]);
        let f = |t: Value| fill(&t, &v);
        assert_eq!(f(json!("{solar}")), json!("3.247"), "text, for any field");
        assert_eq!(f(json!("{solar:.1}")), json!("3.2"));
        assert_eq!(f(json!("{solar:.0} kW")), json!("3 kW"));
        assert_eq!(f(json!("Door {door}!")), json!("Door open!"));
        assert_eq!(f(json!("{today}")), json!([0, 0.5]));
        assert_eq!(f(json!("{nope}")), json!(MISSING));
        assert_eq!(f(json!("a {nope} b")), json!("a - b"));
        assert_eq!(f(json!("{{solar}}")), json!("{solar}"), "escaped");
        assert_eq!(f(json!("{Not A Key} {")), json!("{Not A Key} {"));
        assert_eq!(
            f(json!({"type": "{solar}", "value": "{solar}", "n": 1})),
            json!({"type": "{solar}", "value": "3.247", "n": 1}),
            "type stays"
        );
    }

    #[test]
    fn keys_are_found_everywhere_but_type() {
        let t = json!({
            "title": "{a} and {b:.1}",
            "widgets": [{"type": "{x}", "rows": [{"label": "l", "value": "{c}"}]}]
        });
        let found: Vec<_> = keys(&t).into_iter().collect();
        assert_eq!(found, ["a", "b", "c"]);
    }

    #[test]
    fn units_come_with_whole_placeholders() {
        let mut v = Values::default();
        let reading = parse_reading(r#"{"value": 20, "unit": "°C"}"#.as_bytes())
            .unwrap_or_else(|e| panic!("{e}"));
        v.set("t", Some(reading)).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(unit_of(&json!("{t}"), &v).as_deref(), Some("°C"));
        assert_eq!(unit_of(&json!("{t} now"), &v), None);
        assert_eq!(unit_of(&json!("{x}"), &v), None);
    }

    #[test]
    fn bindings_pick_fields() {
        let b = |field: &str| Binding {
            topic: "zigbee2mqtt/plug".into(),
            field: field.into(),
        };
        let payload = br#"{"power": 41.5, "state": {"on": "ON"}, "list": [1, 2]}"#;
        assert_eq!(
            b("power").reading(payload).map(|r| r.value),
            Ok(json!(41.5))
        );
        assert_eq!(
            b("state.on").reading(payload).map(|r| r.value),
            Ok(json!("ON"))
        );
        assert_eq!(b("list.1").reading(payload).map(|r| r.value), Ok(json!(2)));
        assert_eq!(b("").reading(b"21.5").map(|r| r.value), Ok(json!(21.5)));
        b("nope").reading(payload).unwrap_err();
        b("power").reading(b"not json").unwrap_err();
        b("state").reading(payload).unwrap_err();
        let wild = Binding {
            topic: "a/+/b".into(),
            field: String::new(),
        };
        wild.validate().unwrap_err();
        b("").validate().unwrap();
    }
}
