//! The info page: the device's own state as a screen. Its text comes from
//! system values (`sys.*`), which the app keeps up to date and which any
//! screen may use, e.g. `{sys.battery}` or `{sys.ip}`.

use serde_json::{Value, json};

use crate::{
    i18n::{Language, Text},
    model::{Env, NetState, Settings, ThemeKind},
    profile::Profile,
};

/// Keys starting with this are the device's own; senders cannot set them.
pub const PREFIX: &str = "sys.";

/// The info page in `lang`.
#[must_use]
pub fn template(lang: Language) -> Value {
    let say = |t| lang.text(t);
    let row = |t, key: &str| json!({ "label": say(t), "value": format!("{{{PREFIX}{key}}}") });
    json!({
        "title": format!("{{{PREFIX}hostname}}"),
        "widgets": [
            {"type": "list", "label": say(Text::Network), "rows": [
                row(Text::Address, "ip"),
                row(Text::Signal, "wifi"),
                row(Text::Mqtt, "mqtt"),
                row(Text::Topic, "topic"),
            ]},
            {"type": "list", "label": say(Text::Device), "rows": [
                row(Text::Battery, "battery"),
                row(Text::Firmware, "version"),
                row(Text::Board, "board"),
                row(Text::LanguageLabel, "language"),
                row(Text::Theme, "theme"),
            ]},
        ],
    })
}

/// The system values now: key without [`PREFIX`], and text; `None`
/// where there is nothing to show (shown as a dash).
#[must_use]
pub fn system_values(
    settings: &Settings,
    profile: &Profile,
    env: &Env,
) -> Vec<(&'static str, Option<String>)> {
    let lang = settings.language;
    let say = |t| Some(lang.text(t).to_owned());
    let ip = match &env.net {
        NetState::Connected { ip } | NetState::Setup { ip, .. } => Some(ip.clone()),
        NetState::Offline | NetState::Connecting { .. } => None,
    };
    // In steps, so the page does not change with every dBm.
    let wifi = env.rssi.and_then(|r| match r {
        -67.. => say(Text::Good),
        -75..=-68 => say(Text::Fair),
        _ => say(Text::Weak),
    });
    let mqtt = match env.mqtt {
        None => say(Text::Off),
        Some(true) => say(Text::Connected),
        Some(false) => say(Text::Disconnected),
    };
    let theme = match settings.theme {
        ThemeKind::Dark => say(Text::Dark),
        ThemeKind::Light => say(Text::Light),
    };
    let language = match lang {
        Language::En => "English",
        Language::De => "Deutsch",
    };
    vec![
        ("hostname", Some(settings.hostname.clone())),
        ("ip", ip),
        ("wifi", wifi),
        ("mqtt", mqtt),
        ("topic", Some(settings.mqtt_prefix.clone())),
        ("battery", env.battery.map(|b| format!("{}%", b.percent))),
        ("version", Some(crate::VERSION.to_owned())),
        ("board", Some(profile.name.to_owned())),
        ("language", Some(language.to_owned())),
        ("theme", theme),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        screen::{Entry, Widget},
        values::{Reading, Values},
    };

    #[test]
    fn the_info_page_shows_system_values() {
        let env = Env {
            net: NetState::Connected {
                ip: "192.168.1.42".into(),
            },
            rssi: Some(-60),
            mqtt: Some(true),
            battery: Some(crate::model::Battery::from_millivolts(4000)),
            ..Env::default()
        };
        let mut values = Values::default();
        for (key, text) in system_values(&Settings::default(), &Profile::RETERMINAL_E1001, &env) {
            let reading = text.map(|t| Reading {
                value: Value::from(t),
                unit: String::new(),
            });
            values.set(&format!("{PREFIX}{key}"), reading).unwrap();
        }
        let info = Entry::new("info", template(Language::En), &values).unwrap();
        assert_eq!(info.screen.title, "herald");
        let Widget::List { rows, .. } = &info.screen.widgets[0] else {
            panic!("a list");
        };
        let shown: Vec<_> = rows.iter().map(|r| r.value.as_str()).collect();
        assert_eq!(shown, ["192.168.1.42", "good", "connected", "herald"]);
        let Widget::List { rows, .. } = &info.screen.widgets[1] else {
            panic!("a list");
        };
        assert_eq!(rows[0].value, "80%");
        assert_eq!(rows[2].value, "reterminal-e1001");
    }
}
