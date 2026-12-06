//! Changes to several displays at once: settings, copying a screen, and
//! simple requests such as showing a view.

use std::{collections::BTreeSet, thread};

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::{
    Rejection,
    device::Call,
    reject,
    server::{Hub, check_device_path},
    store::Display,
};

/// Settings that belong to one display: "apply to all" refuses them.
pub const PER_DISPLAY: [&str; 2] = ["hostname", "mqtt_prefix"];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub targets: Value,
    pub settings: Map<String, Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopyScreen {
    pub targets: Value,
    /// The display to copy from.
    pub source: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub targets: Value,
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub body: Option<Value>,
}

/// What a settings change means for one display.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// What to send: settings the display has, with another value.
    pub send: Map<String, Value>,
    pub unchanged: Vec<String>,
    /// Settings this display's firmware does not have (older or newer).
    pub unsupported: Vec<String>,
}

/// Compares `wanted` with a display's `current` settings.
#[must_use]
pub fn plan(current: &Map<String, Value>, wanted: &Map<String, Value>) -> Plan {
    let mut plan = Plan::default();
    for (key, value) in wanted {
        match current.get(key) {
            None => plan.unsupported.push(key.clone()),
            Some(now) if now == value => plan.unchanged.push(key.clone()),
            Some(_) => {
                plan.send.insert(key.clone(), value.clone());
            }
        }
    }
    plan
}

/// Names of the icons a screen uses: every text under an `icon` key, also
/// in rule lists such as `[{"below": 0, "icon": "snow"}]`.
#[must_use]
pub fn icons_used(screen: &Value) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    collect_icons(screen, false, &mut names);
    names
}

fn collect_icons(value: &Value, under_icon: bool, names: &mut BTreeSet<String>) {
    match value {
        Value::String(name) if under_icon => {
            names.insert(name.clone());
        }
        Value::Array(items) => {
            for item in items {
                collect_icons(item, under_icon, names);
            }
        }
        Value::Object(fields) => {
            for (key, v) in fields {
                collect_icons(v, key == "icon", names);
            }
        }
        Value::String(_) | Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// Runs `f` for every display at the same time; results in the same order.
#[expect(
    clippy::needless_collect,
    reason = "every thread is started before the first is waited for"
)]
pub fn each<T: Send>(displays: &[Display], f: impl Fn(&Display) -> T + Sync) -> Vec<T> {
    thread::scope(|s| {
        let f = &f;
        let running: Vec<_> = displays.iter().map(|d| s.spawn(move || f(d))).collect();
        running
            .into_iter()
            .zip(displays)
            .filter_map(|(t, d)| {
                t.join()
                    .inspect_err(|_| eprintln!("the request to {} failed unexpectedly", d.host))
                    .ok()
            })
            .collect()
    })
}

fn done(display: &Display, extra: Value) -> Value {
    let mut out = json!({ "id": display.id, "name": display.name, "ok": true });
    if let (Some(out), Value::Object(extra)) = (out.as_object_mut(), extra) {
        out.extend(extra);
    }
    out
}

fn failed(display: &Display, e: &Rejection) -> Value {
    json!({
        "id": display.id, "name": display.name, "ok": false,
        "status": e.status, "error": e.message,
    })
}

/// Applies `req.settings` to each target, leaving out what a display does
/// not have, and reports per display.
///
/// # Errors
/// Unknown targets, or settings that belong to one display.
pub fn settings(hub: &Hub, req: &Settings) -> Result<Vec<Value>, Rejection> {
    let targets = hub.targets(&req.targets)?;
    if req.settings.is_empty() {
        return Err(reject(400, "choose at least one setting"));
    }
    if let Some(key) = PER_DISPLAY.iter().find(|k| req.settings.contains_key(**k)) {
        return Err(reject(
            400,
            format!("{key} belongs to one display: change it on that display's page"),
        ));
    }
    Ok(each(&targets, |d| {
        apply_settings(hub, d, &req.settings).unwrap_or_else(|e| failed(d, &e))
    }))
}

fn apply_settings(
    hub: &Hub,
    display: &Display,
    wanted: &Map<String, Value>,
) -> Result<Value, Rejection> {
    let Value::Object(current) = hub.client.get_json(display, "/api/settings")? else {
        return Err(reject(502, "the display's settings are not an object"));
    };
    let plan = plan(&current, wanted);
    if !plan.send.is_empty() {
        let send = Value::Object(plan.send.clone());
        hub.client
            .send_json(display, "PUT", "/api/settings", &send)
            .map_err(|e| Rejection {
                message: format!("{} (nothing was changed)", e.message),
                ..e
            })?;
        if let Some(Value::String(token)) = plan.send.get("token") {
            hub.remember_token(&display.id, token);
        }
    }
    Ok(done(
        display,
        json!({
            "applied": plan.send.keys().collect::<Vec<_>>(),
            "unchanged": plan.unchanged,
            "unsupported": plan.unsupported,
        }),
    ))
}

/// Copies a screen, and the uploaded icons it uses, from one display to
/// the targets.
///
/// # Errors
/// Unknown displays, or a screen the source does not have.
pub fn copy_screen(hub: &Hub, req: &CopyScreen) -> Result<Vec<Value>, Rejection> {
    let targets = hub.targets(&req.targets)?;
    let source = hub.display(&req.source)?;
    let name = req.name.as_str();
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(reject(400, format!("{name:?} is not a screen name")));
    }
    let screens = hub.client.get_json(&source, "/api/screens")?;
    let screen = screens
        .get(name)
        .cloned()
        .ok_or_else(|| reject(404, format!("{} has no screen {name:?}", source.name)))?;
    let used = icons_used(&screen);
    let icons: Map<String, Value> = if used.is_empty() {
        Map::new()
    } else {
        let all = hub.client.get_json(&source, "/api/icons")?;
        all.as_object().map_or_else(Map::new, |all| {
            all.iter()
                .filter(|(n, _)| used.contains(*n))
                .map(|(n, icon)| (n.clone(), icon.clone()))
                .collect()
        })
    };
    let targets: Vec<Display> = targets.into_iter().filter(|d| d.id != source.id).collect();
    if targets.is_empty() {
        return Err(reject(
            400,
            "choose displays other than the one copied from",
        ));
    }
    Ok(each(&targets, |d| {
        copy_to(hub, d, name, &screen, &icons).unwrap_or_else(|e| failed(d, &e))
    }))
}

fn copy_to(
    hub: &Hub,
    display: &Display,
    name: &str,
    screen: &Value,
    icons: &Map<String, Value>,
) -> Result<Value, Rejection> {
    let (mut copied, mut kept) = (Vec::new(), Vec::new());
    if !icons.is_empty() {
        let theirs = hub.client.get_json(display, "/api/icons")?;
        for (icon, bits) in icons {
            match theirs.get(icon) {
                None => {
                    hub.client
                        .send_json(display, "PUT", &format!("/api/icons/{icon}"), bits)?;
                    copied.push(icon.clone());
                }
                // Its own icon of that name stays, and the screen shows that
                // one there: said in the result, not replaced.
                Some(own) if own != bits => kept.push(icon.clone()),
                Some(_) => {}
            }
        }
    }
    let saved = hub
        .client
        .send_json(display, "PUT", &format!("/api/screens/{name}"), screen)?;
    Ok(done(
        display,
        json!({ "icons": copied, "kept_icons": kept, "saved_bytes": saved["saved_bytes"] }),
    ))
}

/// Sends the same request to every target, e.g. `POST /api/view`.
///
/// # Errors
/// Unknown targets, or a request the hub does not pass on.
pub fn request(hub: &Hub, req: &Request) -> Result<Vec<Value>, Rejection> {
    let targets = hub.targets(&req.targets)?;
    let method = req.method.to_ascii_uppercase();
    check_device_path(&method, &req.path)?;
    // A display's settings hold its token and MQTT password, and replies are
    // passed on as they are: settings only go through bulk/settings.
    if req.path.split('?').next() == Some("/api/settings") {
        return Err(reject(400, "settings go through /api/bulk/settings"));
    }
    let body = req.body.as_ref().map(Value::to_string);
    let call = Call {
        method: &method,
        path: &req.path,
        body: body.as_deref().map(str::as_bytes),
        if_none_match: None,
    };
    Ok(each(&targets, |d| {
        match hub.client.send(&d.host, &d.token, &call) {
            Ok(reply) if reply.ok() => done(d, json!({ "reply": reply.json() })),
            Ok(reply) => failed(d, &reply.rejection()),
            Err(e) => failed(d, &reject(502, e)),
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(v: Value) -> Map<String, Value> {
        let Value::Object(m) = v else {
            panic!("not an object: {v}")
        };
        m
    }

    #[test]
    fn plans_leave_out_what_a_display_does_not_have() {
        let current = map(json!({"theme": "dark", "timezone": "UTC0", "mqtt_host": ""}));
        let wanted = map(json!({
            "theme": "light", "timezone": "UTC0", "mqtt_data_prefix": "home/data",
        }));
        let p = plan(&current, &wanted);
        assert_eq!(Value::Object(p.send), json!({"theme": "light"}));
        assert_eq!(p.unchanged, ["timezone"]);
        assert_eq!(p.unsupported, ["mqtt_data_prefix"], "an older firmware");
    }

    #[test]
    fn icons_are_found_in_widgets_and_rules() {
        let screen = json!({"title": "Garden", "widgets": [
            {"type": "icon", "icon": "plant", "label": "icon"},
            {"type": "value", "value": "{t}", "icon": [
                {"below": 0, "icon": "snow"}, {"icon": "plant"}]},
            {"type": "text", "text": "icon"},
        ]});
        let names: Vec<String> = icons_used(&screen).into_iter().collect();
        assert_eq!(names, ["plant", "snow"]);
        assert!(icons_used(&json!({"widgets": [{"type": "clock"}]})).is_empty());
    }

    #[test]
    fn each_keeps_the_order() {
        let displays: Vec<Display> = (0..5)
            .map(|i| Display {
                id: format!("d{i}"),
                name: String::new(),
                host: String::new(),
                token: String::new(),
            })
            .collect();
        let ids = each(&displays, |d| {
            thread::sleep(std::time::Duration::from_millis(
                50 - 10 * d.id[1..].parse::<u64>().unwrap_or(0),
            ));
            d.id.clone()
        });
        assert_eq!(ids, ["d0", "d1", "d2", "d3", "d4"]);
    }
}
