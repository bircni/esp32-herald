//! MQTT, modelled on AWTRIX: topic prefixes, feed items as topics.
//!
//! What goes to the device and what comes from it never share a topic, so a
//! sender does not hear its own commands back as readings.
//!
//! The platforms own the MQTT client; this module maps topics to commands and
//! decides what to publish.
//!
//! Two prefixes: `<prefix>` belongs to one display, for its commands and
//! reports; `<data>` is where items, values and the weather come from. It is
//! `<prefix>/data` unless set, and may be shared by several displays.
//!
//! To the device:
//!
//! | Topic                  | Payload                              |
//! |------------------------|--------------------------------------|
//! | `<data>/item/<id>`     | item JSON as for HTTP; empty removes |
//! | `<data>/value/<key>`   | a value for screens' placeholders, see [`crate::values`]; empty removes |
//! | `<data>/weather`       | weather JSON, see [`crate::weather::Pushed`]; empty removes |
//! | `<prefix>/cmd/clear`   | anything: empties the feed           |
//! | `<prefix>/cmd/screen`  | `home` or `{"screen":"home"}`: what to show |
//! | `<prefix>/cmd/settings`| any subset of the settings           |
//! | any bound topic        | fills the values bound to it (setting `bindings`) |
//!
//! Screens are the display's own setup, saved on it over HTTP; they do not
//! come over MQTT.
//!
//! Whatever arrives is shown; the device does not care whether the broker
//! kept a message (retained) or it was just sent. An empty payload is how
//! a retained message is cleared, so it is never rejected: it removes what
//! the topic holds, or does nothing.
//!
//! From the device, under `<prefix>/state/`: `status` (`online`,
//! or `offline` as last will; the only retained one), `state`, `settings`
//! `screen` and `values` (each published when it changes; `values` names
//! every key the screens use and whether it has a value), `error` (why a message
//! was rejected, see [`error_payload`]) and `log` (warnings and errors).

use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    app::App,
    command::{Command, Rejection, Transport, check_item_id, parse_item, parse_json, reject},
    model::{Env, NetState, Settings},
};

/// Payloads larger than this are rejected.
pub const MAX_PAYLOAD: usize = 4096;
pub const ONLINE: &str = "online";
pub const OFFLINE: &str = "offline";

/// Connection settings; `None` from [`Config::from_settings`] means MQTT is off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    /// This display's commands and reports.
    pub prefix: String,
    /// Where items, values and the weather come from.
    pub data_prefix: String,
    /// Only for clearing the retained status of older versions, which
    /// published under `<prefix>/state/<hostname>/`.
    pub hostname: String,
    /// Other topics that feed values (see [`crate::values::Binding`]).
    pub bound: Vec<String>,
}

impl Config {
    #[must_use]
    pub fn from_settings(s: &Settings) -> Option<Self> {
        (!s.mqtt_host.is_empty()).then(|| Self {
            host: s.mqtt_host.clone(),
            port: s.mqtt_port,
            user: s.mqtt_user.clone(),
            password: s.mqtt_password.clone(),
            prefix: s.mqtt_prefix.clone(),
            data_prefix: s.data_prefix(),
            hostname: s.hostname.clone(),
            bound: s
                .bindings
                .values()
                .map(|b| b.topic.clone())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect(),
        })
    }

    #[must_use]
    pub fn url(&self) -> String {
        format!("mqtt://{}:{}", self.host, self.port)
    }

    #[must_use]
    pub fn subscriptions(&self) -> Vec<String> {
        let (p, d) = (&self.prefix, &self.data_prefix);
        [
            format!("{d}/item/+"),
            format!("{d}/value/+"),
            format!("{d}/weather"),
            format!("{p}/cmd/+"),
        ]
        .into_iter()
        .chain(self.bound.iter().cloned())
        .collect()
    }

    /// One of this device's own topics.
    fn own(&self, name: &str) -> String {
        format!("{}/state/{name}", self.prefix)
    }

    /// `online` / `offline`, retained; `offline` is the last will.
    #[must_use]
    pub fn status_topic(&self) -> String {
        self.own("status")
    }

    /// Rejected messages are reported here, not retained.
    #[must_use]
    pub fn error_topic(&self) -> String {
        self.own("error")
    }

    /// Warnings and errors from the device's log, not retained.
    #[must_use]
    pub fn log_topic(&self) -> String {
        self.own("log")
    }

    #[must_use]
    pub fn report_topic(&self, report: Report) -> String {
        self.own(report.name())
    }

    /// Retained topics of older versions, cleared on connecting so they
    /// do not linger on the broker.
    #[must_use]
    pub fn old_topics(&self) -> [String; 3] {
        let p = &self.prefix;
        [
            format!("{p}/state"),
            format!("{p}/status"),
            format!("{p}/state/{}/status", self.hostname),
        ]
    }

    #[must_use]
    pub fn transport(&self) -> Mqtt {
        Mqtt {
            prefix: self.prefix.clone(),
            data_prefix: self.data_prefix.clone(),
        }
    }
}

/// One received publish.
pub struct Message<'a> {
    pub topic: &'a str,
    pub payload: &'a [u8],
}

/// MQTT as a [`Transport`]. Access control is the broker's job, so the
/// HTTP token does not apply.
pub struct Mqtt {
    pub prefix: String,
    pub data_prefix: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScreenPayload {
    screen: String,
}

impl Transport for Mqtt {
    type Message<'a> = Message<'a>;

    fn decode(&self, app: &App, msg: &Message<'_>) -> Result<Command, Rejection> {
        if msg.payload.len() > MAX_PAYLOAD {
            return Err(reject(413, "payload too large"));
        }
        if app
            .settings()
            .bindings
            .values()
            .any(|b| b.topic == msg.topic)
        {
            return Ok(Command::Bound {
                topic: msg.topic.to_owned(),
                payload: msg.payload.to_vec(),
            });
        }
        let blank = is_blank(msg.payload);
        let under = |prefix: &str| {
            msg.topic
                .strip_prefix(prefix)
                .and_then(|t| t.strip_prefix('/'))
        };
        // The two prefixes may be the same: data first, then commands.
        let data = under(&self.data_prefix);
        if let Some(command) = data.and_then(|topic| data_command(app, topic, msg.payload, blank)) {
            return command;
        }
        let Some(topic) = under(&self.prefix) else {
            return if data.is_some() && blank {
                Ok(Command::Nothing)
            } else {
                Err(reject(404, format!("not our topic: {}", msg.topic)))
            };
        };
        match topic {
            "cmd/clear" => Ok(Command::ClearItems),
            // Clearing a retained command, or a topic this version does
            // not know, asks for nothing.
            _ if blank => Ok(Command::Nothing),
            "cmd/screen" => {
                let text = std::str::from_utf8(msg.payload)
                    .map_err(|_| reject(400, "screen must be text"))?
                    .trim();
                let name = if text.starts_with('{') {
                    parse_json::<ScreenPayload>(msg.payload)?.screen
                } else {
                    text.to_owned()
                };
                Ok(Command::ShowView(name))
            }
            "cmd/settings" => Ok(Command::PatchSettings(parse_json(msg.payload)?)),
            _ => Err(reject(404, format!("unknown topic: {}", msg.topic))),
        }
    }
}

/// An item, value or the weather, from a topic under the data prefix;
/// `None` for any other topic.
fn data_command(
    app: &App,
    topic: &str,
    payload: &[u8],
    blank: bool,
) -> Option<Result<Command, Rejection>> {
    if let Some(id) = topic.strip_prefix("item/") {
        if blank {
            // Senders clear items that were never set, and ids this
            // device would not take; neither is worth an error.
            let held = app.feed().iter().any(|item| item.id == id);
            return Some(Ok(if held {
                Command::DeleteItem(id.into())
            } else {
                Command::Nothing
            }));
        }
        return Some(check_item_id(id).and_then(|()| {
            Ok(Command::PutItem {
                id: id.into(),
                item: parse_item(payload)?,
            })
        }));
    }
    if let Some(key) = topic.strip_prefix("value/") {
        let reading = if blank {
            None
        } else {
            match crate::values::parse_reading(payload) {
                Ok(reading) => Some(reading),
                Err(e) => return Some(Err(reject(400, e))),
            }
        };
        return Some(Ok(Command::SetValue {
            key: key.into(),
            reading,
        }));
    }
    (topic == "weather").then(|| {
        if blank {
            Ok(Command::SetWeather(None))
        } else {
            parse_json(payload).map(|w| Command::SetWeather(Some(w)))
        }
    })
}

fn is_blank(payload: &[u8]) -> bool {
    payload.iter().all(u8::is_ascii_whitespace)
}

/// Longest part of a rejected payload repeated in the error report.
const ERROR_PAYLOAD_MAX: usize = 200;

/// What is published on `<prefix>/error` when a message is rejected: the
/// topic, the reason and the start of the payload, so the sender can fix it.
#[must_use]
pub fn error_payload(msg: &Message<'_>, rejection: &Rejection) -> String {
    let payload = String::from_utf8_lossy(msg.payload);
    let start: String = payload.chars().take(ERROR_PAYLOAD_MAX).collect();
    serde_json::json!({
        "topic": msg.topic,
        "status": rejection.status,
        "error": rejection.message,
        "payload": start,
    })
    .to_string()
}

/// What the device reports about itself, each on its own topic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Report {
    /// A short summary: version, view, network, how many items.
    State,
    /// The settings, without secrets.
    Settings,
    /// The name of the view or custom screen on the display.
    Screen,
    /// Every key the screens use, and whether it has a value.
    Values,
}

impl Report {
    pub const ALL: [Self; 4] = [Self::State, Self::Settings, Self::Screen, Self::Values];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::State => "state",
            Self::Settings => "settings",
            Self::Screen => "screen",
            Self::Values => "values",
        }
    }

    /// The payload. Leaves out what changes all the time (uptime, clock,
    /// signal strength), so a new payload means news.
    #[must_use]
    pub fn payload(self, app: &App, env: &Env) -> String {
        match self {
            Self::State => {
                let net = match &env.net {
                    NetState::Offline => json!({ "state": "offline" }),
                    NetState::Connecting { ssid } => json!({ "state": "connecting", "ssid": ssid }),
                    NetState::Connected { ip } => json!({ "state": "connected", "ip": ip }),
                    NetState::Setup { ssid, .. } => json!({ "state": "setup", "ssid": ssid }),
                };
                json!({
                    "version": crate::VERSION,
                    "device": app.screen().name,
                    "view": app.view_name(app.view()),
                    "asleep": app.is_asleep(),
                    "night": app.is_night(),
                    "net": net,
                    "items": app.feed().len(),
                    "weather": app.weather().is_some(),
                    "firmware_slot": env.firmware_slot,
                    // Percent, or null on boards without a battery.
                    "battery": env.battery.map(|b| b.percent),
                })
                .to_string()
            }
            Self::Settings => {
                let mut settings = json!(app.settings());
                if let Value::Object(fields) = &mut settings {
                    fields.remove("token");
                    fields.remove("mqtt_password");
                }
                settings.to_string()
            }
            Self::Screen => app.view_name(app.view()),
            Self::Values => {
                let values = app.values();
                app.screens()
                    .keys()
                    .into_iter()
                    .map(|k| {
                        let set = values.get(&k).is_some();
                        (k, Value::Bool(set))
                    })
                    .collect::<Value>()
                    .to_string()
            }
        }
    }
}

/// Decides when the reports go out: each when its payload changes, and all
/// of them after (re)connecting. Nothing is published on a timer.
#[derive(Default)]
pub struct Reporter {
    last: [Option<String>; Report::ALL.len()],
}

impl Reporter {
    /// Publish everything on the next call, e.g. after reconnecting.
    pub fn reset(&mut self) {
        self.last = Default::default();
    }

    /// The reports whose payload changed since they were last returned.
    pub fn due(&mut self, app: &App, env: &Env) -> Vec<(Report, String)> {
        Report::ALL
            .iter()
            .zip(&mut self.last)
            .filter_map(|(&report, last)| {
                let payload = report.payload(app, env);
                (last.as_deref() != Some(payload.as_str())).then(|| {
                    *last = Some(payload.clone());
                    (report, payload)
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        command::{Reply, handle},
        model::{Calibration, Env, ItemColor},
    };
    use serde_json::Value;

    fn app() -> App {
        App::new(
            crate::Profile::FREENOVE_35,
            Settings::default(),
            Some(Calibration::identity(480, 320)),
        )
    }

    fn send(app: &mut App, now_ms: u64, topic: &str, payload: &str) -> Result<Reply, Rejection> {
        let mqtt = Mqtt {
            prefix: "home/herald".into(),
            data_prefix: "home/herald/data".into(),
        };
        send_to(&mqtt, app, now_ms, topic, payload)
    }

    fn send_to(
        mqtt: &Mqtt,
        app: &mut App,
        now_ms: u64,
        topic: &str,
        payload: &str,
    ) -> Result<Reply, Rejection> {
        let env = Env {
            now_ms,
            ..Env::default()
        };
        handle(
            mqtt,
            app,
            &env,
            &Message {
                topic,
                payload: payload.as_bytes(),
            },
        )
    }

    #[test]
    fn items_are_set_and_removed_by_topic() {
        let mut a = app();
        let body = r#"{"text":"Kitchen window open","color":"red"}"#;
        send(&mut a, 0, "home/herald/data/item/window.kitchen", body).unwrap();
        assert_eq!(a.feed()[0].id, "window.kitchen");
        assert_eq!(a.feed()[0].color, ItemColor::Red);

        send(&mut a, 0, "home/herald/data/item/window.kitchen", "").unwrap();
        assert!(a.feed().is_empty(), "an empty payload removes the item");

        send(&mut a, 0, "home/herald/data/item/a", r#"{"text":"a"}"#).unwrap();
        send(&mut a, 0, "home/herald/data/item/b", r#"{"text":"b"}"#).unwrap();
        send(&mut a, 0, "home/herald/cmd/clear", "").unwrap();
        assert!(a.feed().is_empty());
    }

    #[test]
    fn weather_comes_by_topic() {
        let mut a = app();
        let body = r#"{"temp":4.2,"condition":"rainy"}"#;
        send(&mut a, 0, "home/herald/data/weather", body).unwrap();
        let w = a.weather().unwrap();
        assert_eq!(w.temp_c, 4.2);

        let bad = send(
            &mut a,
            0,
            "home/herald/data/weather",
            r#"{"temp":400,"condition":"sunny"}"#,
        );
        assert_eq!(bad.unwrap_err().status, 400);
        assert!(a.weather().is_some(), "a bad message keeps the weather");

        send(&mut a, 0, "home/herald/data/weather", "").unwrap();
        assert!(a.weather().is_none());
    }

    #[test]
    fn items_may_be_plain_text_with_any_colour() {
        let mut a = app();
        send(&mut a, 0, "home/herald/data/item/door", "Front door open").unwrap();
        assert_eq!(a.feed()[0].text, "Front door open");
        let body = r##"{"text":"Hot","color":"#FF2000","icon":"temperature"}"##;
        send(&mut a, 0, "home/herald/data/item/heat", body).unwrap();
        let heat = a.feed().iter().find(|i| i.id == "heat").unwrap();
        assert_eq!(
            heat.color,
            crate::model::ItemColor::Red,
            "nearest feed colour"
        );
        assert_eq!(heat.icon, Some(crate::views::icons::Symbol::Temperature));
    }

    #[test]
    fn screens_do_not_come_over_mqtt() {
        let mut a = app();
        let body = r#"{"widgets":[{"type":"gauge","label":"CO2","value":"812","max":2000}]}"#;
        let err = send(&mut a, 0, "home/herald/data/screen/air", body).unwrap_err();
        assert_eq!(err.status, 404);
        assert!(a.screens().named("air").is_none());
    }

    #[test]
    fn displays_share_a_data_prefix() {
        // Two displays, each with its own prefix, reading the same data.
        let hall = Mqtt {
            prefix: "home/hall".into(),
            data_prefix: "home/shared".into(),
        };
        let office = Mqtt {
            prefix: "home/office".into(),
            data_prefix: "home/shared".into(),
        };
        let (mut a, mut b) = (app(), app());
        for (mqtt, app) in [(&hall, &mut a), (&office, &mut b)] {
            send_to(mqtt, app, 0, "home/shared/item/door", "Front door open").unwrap();
            send_to(mqtt, app, 0, "home/shared/value/solar", "3.2").unwrap();
            let weather = r#"{"temp":4.2,"condition":"rainy"}"#;
            send_to(mqtt, app, 0, "home/shared/weather", weather).unwrap();
            assert_eq!(app.feed()[0].id, "door");
            assert!(app.values().get("solar").is_some());
            assert!(app.weather().is_some());
        }
        // Commands stay with each display.
        send_to(&hall, &mut a, 0, "home/hall/cmd/clear", "").unwrap();
        assert!(a.feed().is_empty());
        assert_eq!(b.feed().len(), 1, "the other display keeps its feed");
        for topic in ["home/office/cmd/clear", "home/hall/data/item/x"] {
            let err = send_to(&hall, &mut a, 0, topic, "x").unwrap_err();
            assert_eq!(err.status, 404, "{topic}");
        }

        // The same prefix for both works too.
        let same = Mqtt {
            prefix: "herald".into(),
            data_prefix: "herald".into(),
        };
        send_to(&same, &mut a, 0, "herald/item/door", "Front door open").unwrap();
        assert_eq!(a.feed().len(), 1);
        send_to(&same, &mut a, 0, "herald/cmd/clear", "").unwrap();
        assert!(a.feed().is_empty());
    }

    #[test]
    fn screen_accepts_plain_text_and_json() {
        let mut a = app();
        send(&mut a, 0, "home/herald/cmd/screen", "forecast").unwrap();
        assert_eq!(a.view(), crate::model::ViewId::Forecast);
        send(
            &mut a,
            0,
            "home/herald/cmd/screen",
            r#"{"screen":"calendar"}"#,
        )
        .unwrap();
        assert_eq!(a.view(), crate::model::ViewId::Calendar);
        assert_eq!(
            send(&mut a, 0, "home/herald/cmd/screen", "tv")
                .unwrap_err()
                .status,
            404
        );
    }

    #[test]
    fn bound_topics_fill_values() {
        let mut a = app();
        let patch = r#"{"mqtt_host":"broker","bindings":{
            "power":{"topic":"zigbee2mqtt/plug","field":"power"},
            "plug":{"topic":"zigbee2mqtt/plug","field":"state"},
            "outside":{"topic":"ha/sensor/outside/state"}}}"#;
        send(&mut a, 0, "home/herald/cmd/settings", patch).unwrap();
        let config = Config::from_settings(a.settings()).unwrap();
        let subs = config.subscriptions();
        assert!(subs.contains(&"zigbee2mqtt/plug".to_owned()));
        assert_eq!(
            subs.len(),
            6,
            "the usual four and two bound topics, once each"
        );

        send(
            &mut a,
            0,
            "zigbee2mqtt/plug",
            r#"{"power":41.5,"state":"ON"}"#,
        )
        .unwrap();
        send(&mut a, 0, "ha/sensor/outside/state", "6.5").unwrap();
        let value = |a: &App, k: &str| a.values().get(k).map(|r| r.value.clone());
        assert_eq!(value(&a, "power"), Some(serde_json::json!(41.5)));
        assert_eq!(value(&a, "plug"), Some(serde_json::json!("ON")));
        assert_eq!(value(&a, "outside"), Some(serde_json::json!(6.5)));
        let err = send(&mut a, 0, "zigbee2mqtt/plug", r#"{"other":1}"#).unwrap_err();
        assert!(err.message.contains("no field"), "{}", err.message);
        send(&mut a, 0, "ha/sensor/outside/state", "").unwrap();
        assert_eq!(value(&a, "outside"), None, "empty removes");

        let bad = r#"{"bindings":{"x":{"topic":"a/#"}}}"#;
        send(&mut a, 0, "home/herald/cmd/settings", bad).unwrap_err();
        let bad = r#"{"bindings":{"sys.ip":{"topic":"a/b"}}}"#;
        send(&mut a, 0, "home/herald/cmd/settings", bad).unwrap_err();
    }

    #[test]
    fn values_fill_screens_and_are_reported() {
        let mut a = app();
        let screen = r#"{"widgets":[{"type":"value","label":"Solar","value":"{solar}"}]}"#;
        a.save_screen("power", serde_json::from_str(screen).unwrap())
            .unwrap();
        let env = Env::default();
        assert_eq!(Report::Values.payload(&a, &env), r#"{"solar":false}"#);
        send(&mut a, 0, "home/herald/data/value/solar", "3.2").unwrap();
        assert_eq!(Report::Values.payload(&a, &env), r#"{"solar":true}"#);
        let slot = a.screens().slot("power").unwrap();
        let shown = &a.screens().get(slot).unwrap().screen.widgets[0];
        assert!(matches!(shown, crate::screen::Widget::Value { value, .. } if value == "3.2"));
        send(&mut a, 0, "home/herald/data/value/solar", "").unwrap();
        assert_eq!(Report::Values.payload(&a, &env), r#"{"solar":false}"#);
        let err = send(&mut a, 0, "home/herald/data/value/Bad", "1").unwrap_err();
        assert_eq!(err.status, 400);
    }

    #[test]
    fn settings_by_topic_ignore_the_http_token() {
        let mut a = app();
        send(
            &mut a,
            0,
            "home/herald/cmd/settings",
            r#"{"token":"s3cret"}"#,
        )
        .unwrap();
        send(&mut a, 0, "home/herald/cmd/settings", r#"{"rotate":true}"#).unwrap();
        assert!(a.settings().rotate);
    }

    #[test]
    fn bad_messages_are_rejected() {
        let mut a = app();
        for (topic, payload, status) in [
            ("other/item/x", r#"{"text":"x"}"#, 404),
            ("home/heraldx/item/x", r#"{"text":"x"}"#, 404),
            ("home/herald/data/item/a b", r#"{"text":"x"}"#, 400),
            ("home/herald/data/item/x", r#"{"text": broken"#, 400),
            // Screens are saved on the device, not sent.
            ("home/herald/data/screen/x", r#"{"widgets":[]}"#, 404),
            ("home/herald/nope", "x", 404),
            ("home/herald/cmd/nope", "x", 404),
            ("home/herald/cmd/settings", r#"{"nope":1}"#, 400),
            // Topics of older versions, and the device's own.
            ("home/herald/item/x", r#"{"text":"x"}"#, 404),
            ("home/herald/view", "home", 404),
            ("home/herald/state/screen", "home", 404),
        ] {
            let got = send(&mut a, 0, topic, payload).unwrap_err();
            assert_eq!(got.status, status, "{topic} {payload}: {got:?}");
        }
        let huge = format!(r#"{{"text":"{}"}}"#, "x".repeat(MAX_PAYLOAD));
        assert_eq!(
            send(&mut a, 0, "home/herald/data/item/x", &huge)
                .unwrap_err()
                .status,
            413
        );
        assert!(a.feed().is_empty());
    }

    #[test]
    fn empty_payloads_are_never_rejected() {
        let mut a = app();
        send(&mut a, 0, "home/herald/data/item/door", "Front door open").unwrap();
        send(&mut a, 0, "home/herald/cmd/screen", "forecast").unwrap();
        for topic in [
            // Items that were never set, as senders clear them all.
            "home/herald/data/item/never",
            "home/herald/data/item/a b",
            "home/herald/data/item/",
            "home/herald/data/screen/never",
            "home/herald/data/weather",
            "home/herald/cmd/screen",
            "home/herald/cmd/settings",
            "home/herald/cmd/nope",
            "home/herald/nope",
        ] {
            for payload in ["", " \n"] {
                let got = send(&mut a, 0, topic, payload);
                assert!(got.is_ok(), "{topic} {payload:?}: {got:?}");
            }
        }
        assert_eq!(a.feed()[0].id, "door", "other items stay");
        assert_eq!(a.view(), crate::model::ViewId::Forecast, "view stays");
        assert_eq!(*a.settings(), Settings::default(), "settings stay");
    }

    #[test]
    fn rejections_are_reported_with_the_payload() {
        let mut a = app();
        let topic = "home/herald/data/item/window";
        let payload = r#"{"text":""Küche", "color":"zu""}"#;
        let err = send(&mut a, 0, topic, payload).unwrap_err();
        let report: Value = serde_json::from_str(&error_payload(
            &Message {
                topic,
                payload: payload.as_bytes(),
            },
            &err,
        ))
        .unwrap();
        assert_eq!(report["topic"], topic);
        assert_eq!(report["status"], 400);
        assert!(report["error"].as_str().unwrap().contains("invalid JSON"));
        assert_eq!(report["payload"], payload);

        let long = "x".repeat(1000);
        let report = error_payload(
            &Message {
                topic,
                payload: long.as_bytes(),
            },
            &err,
        );
        assert!(report.len() < 400, "the payload is cut");
    }

    #[test]
    fn config_follows_the_settings() {
        let mut s = Settings::default();
        assert_eq!(Config::from_settings(&s), None, "off without a host");
        s.mqtt_host = "broker.lan".into();
        s.hostname = "hall".into();
        let c = Config::from_settings(&s).unwrap();
        assert_eq!(c.url(), "mqtt://broker.lan:1883");
        assert_eq!(
            c.subscriptions(),
            [
                "herald/data/item/+",
                "herald/data/value/+",
                "herald/data/weather",
                "herald/cmd/+",
            ]
        );
        assert_eq!(c.status_topic(), "herald/state/status");
        assert_eq!(c.error_topic(), "herald/state/error");
        assert_eq!(c.log_topic(), "herald/state/log");
        assert_eq!(c.report_topic(Report::Screen), "herald/state/screen");
        assert_eq!(
            c.old_topics(),
            ["herald/state", "herald/status", "herald/state/hall/status"]
        );

        s.mqtt_prefix = "hall".into();
        s.mqtt_data_prefix = "home/shared".into();
        let c = Config::from_settings(&s).unwrap();
        assert_eq!(
            c.subscriptions(),
            [
                "home/shared/item/+",
                "home/shared/value/+",
                "home/shared/weather",
                "hall/cmd/+",
            ]
        );
        assert_eq!(c.status_topic(), "hall/state/status");
    }

    #[test]
    fn reports_go_out_when_they_change() {
        let mut a = app();
        let env = Env::default();
        let mut reporter = Reporter::default();
        let first: Vec<Report> = reporter.due(&a, &env).into_iter().map(|r| r.0).collect();
        assert_eq!(first, Report::ALL, "everything once");
        assert!(reporter.due(&a, &env).is_empty(), "nothing without news");

        let later = Env {
            now_ms: 3_600_000,
            rssi: Some(-80),
            ..Env::default()
        };
        assert!(
            reporter.due(&a, &later).is_empty(),
            "uptime and signal are no news"
        );

        send(&mut a, 0, "home/herald/cmd/screen", "forecast").unwrap();
        let due = reporter.due(&a, &env);
        assert_eq!(
            due.iter().map(|r| r.0).collect::<Vec<_>>(),
            [Report::State, Report::Screen]
        );
        assert_eq!(due[1].1, "forecast");

        reporter.reset();
        assert_eq!(
            reporter.due(&a, &env).len(),
            Report::ALL.len(),
            "again after reconnecting"
        );
    }

    #[test]
    fn settings_reports_hold_no_secrets() {
        let s = Settings {
            token: "s3cret".into(),
            mqtt_password: "hunter2".into(),
            ..Settings::default()
        };
        let a = App::new(crate::Profile::FREENOVE_35, s, None);
        let payload = Report::Settings.payload(&a, &Env::default());
        assert!(!payload.contains("s3cret") && !payload.contains("hunter2"));
        assert!(payload.contains("mqtt_prefix"));
    }
}
