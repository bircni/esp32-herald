# MQTT and HTTP

How other systems talk to Herald: MQTT topics, feed items, values for screens, weather, the HTTP API and the Claude Code hook.

## MQTT

Set a broker on the web app (host, port, user, password, prefixes) and
the device connects; changes take effect within a second. HTTP keeps working
alongside; both go through the same `Transport` trait
(`crates/ui/src/command.rs`), so a message means the same thing either way.

Topics come in three groups, so whatever goes to the device never shares a
topic with what comes from it, and a sender does not get its own commands
back as readings. There are two prefixes:

- The device prefix (`mqtt_prefix`, default `herald`) belongs to one
  display: its commands and reports. Give each display its own, e.g.
  `b19/hall` and `b19/office`.
- The data prefix (`mqtt_data_prefix`) is where items, values and the
  weather come from. Empty means `<prefix>/data`. Displays that should show
  the same data share one, e.g. `b19/data` for both.

Custom screens do not come over MQTT: they are each display's own setup,
saved on it from the web app or over HTTP (`PUT /api/screens/<name>`).

Data, usually sent retained so the broker hands it over again after a restart:

| Topic | Payload | Effect |
|---|---|---|
| `<data>/item/<id>` | item JSON, or plain text | Adds or replaces the item |
| `<data>/item/<id>` | empty | Removes the item, if there is one |
| `<data>/value/<key>` | a number, text, a list of numbers, or `{"value":…,"unit":…}` | Sets a value that screens show through placeholders; empty removes it. See [Values](#values-and-placeholders) |
| `<data>/weather` | weather JSON, see [Weather](#weather) | Replaces the weather; empty removes it |

Commands, sent without retain:

| Topic | Payload | Effect |
|---|---|---|
| `<prefix>/cmd/screen` | `home`, a screen name, or `{"screen":"home"}` | Switches what the display shows and wakes it |
| `<prefix>/cmd/clear` | anything | Empties the feed |
| `<prefix>/cmd/settings` | any subset of the settings | Validates and saves |

The device shows whatever arrives; it does not look at whether the broker
kept a message. To remove an item for good, send the empty payload retained
too, or the broker keeps handing out the old one.

An empty payload is how a retained message is cleared, so it is never
rejected: on any topic it removes what the topic holds, or does nothing
(an item that is not in the feed, `cmd/screen`, `cmd/settings`, a topic the
device does not know). `cmd/clear` empties the feed with any payload.

The display publishes under `<prefix>/state/`:

- `status`: `online`, retained; `offline` as last will. The only retained one.
- `state`: version, view, network, number of items; when it changes.
- `settings`: the settings without the token and MQTT password; when they
  change.
- `screen`: the name of the view or screen on the display; when it switches.
- `values`: every key the screens use and whether it has a value, e.g.
  `{"solar":true,"outside":false}`; when that changes.
- `state` also carries `"battery"`: the charge in percent on boards that
  measure it (the reTerminal E1001), else `null`.
- `error`: when a message is rejected, `{topic, status, error, payload}`, so
  the sender can see why (`mosquitto_sub -t '<prefix>/state/error'`).
- `log`: the device's warnings and errors.

Nothing is published on a timer. After connecting, `state`, `settings`,
`screen` and `values` go out once. Older versions used `<prefix>/state`,
`<prefix>/status` and `<prefix>/state/<hostname>/status`; the device clears
them on connecting.

The HTTP token does not apply to MQTT; the broker's login does.

### Values and placeholders

A screen says where a reading goes; a sender publishes only the reading.
Any text in a screen may hold `{key}` or `{key:.N}` (N decimals); a field
that is one placeholder may also stand for a number or a chart's list.
Until a value arrives the screen shows `-`.

```sh
mosquitto_pub -h broker.lan -r -t herald/data/value/solar -m 3.247
mosquitto_pub -h broker.lan -r -t herald/data/value/outside -m '{"value": 6.5, "unit": "°C"}'
mosquitto_pub -h broker.lan -r -t herald/data/value/today -m '[0, 0.4, 1.8, 3.2]'
```

Keys are up to 24 of `a-z 0-9 _ - .`. Values live in RAM, so publish them
retained; the device never writes them to flash. Keys starting `sys.` are
the device's own and can be used in any screen: `sys.hostname`, `sys.ip`,
`sys.wifi` (good, fair, weak), `sys.mqtt`, `sys.topic`, `sys.battery`,
`sys.version`, `sys.board`, `sys.language`, `sys.theme`.

**Bindings** feed a value from any other topic, optionally from one field
of the JSON published there (`.` steps into objects and lists), so Home
Assistant's statestream, zigbee2mqtt or Tasmota need no automation. They
are part of the settings (web app: Screens, Values):

```json
{"bindings": {
  "power": {"topic": "zigbee2mqtt/plug", "field": "power"},
  "outside": {"topic": "homeassistant/sensor/outside_temperature/state"}}}
```

Up to 32 bindings, without `+` or `#`; the device subscribes to each topic
once and resubscribes when they change.

### Feed items

- `id`: up to 32 of `a-z A-Z 0-9 - _ .`, e.g. `window.kitchen`.
- `text`: required (or send plain text as the whole payload), up to 64
  characters. Long texts are drawn smaller on the TFT and wrap onto a
  second line on the e-paper.
- `color`: `red`, `yellow` (or `orange`), `blue` (default), `green`, `grey`
  (or `off`), or any `#RRGGBB` / `[r,g,b]`, mapped to the nearest of these. Items are listed in
  that order; a red or yellow item at the top lights the LED.
- `icon`: one of the icons above, drawn instead of the colour dot.
- `detail`: up to 12 characters on the right; without it, how long the item
  has been in its state (`now`, `12m`, `1h 05m`, `2d 3h`).
- `since` (Unix time the state began) or `age` (seconds): sets that age.
  Fractions (`1795440418.34`, as Home Assistant sends them) are dropped.
  Prefer `since` for retained messages, which may arrive much later; a
  `since` before 2001 is rejected as a mistake.
- `ttl`: seconds until the item removes itself (at most a week).
- `wake`: switch the display on and show the home view. `beep`: also beep.

The feed holds up to 16 items in RAM; retained messages refill it after a
restart.

```sh
mosquitto_pub -h broker.lan -r -t herald/data/item/door -m 'Front door open'
mosquitto_pub -h broker.lan -r -t herald/data/item/window.kitchen \
  -m '{"text":"Kitchen window open","color":"#FF3B30","icon":"window","since":1795000000}'
mosquitto_pub -h broker.lan -r -t herald/data/item/window.kitchen -n   # closed
```

A Home Assistant automation for a window sensor:

```yaml
triggers:
  - trigger: state
    entity_id: binary_sensor.kitchen_window
actions:
  - action: mqtt.publish
    data:
      topic: herald/data/item/window.kitchen
      retain: true
      payload: >-
        {% if trigger.to_state.state == 'on' %}
        {"text":"Kitchen window open","color":"red","icon":"window",
         "since":{{ as_timestamp(trigger.to_state.last_changed) | int }}}
        {% endif %}
```

### Weather

The device fetches no weather itself; it shows what arrives on
`<data>/weather` (or `PUT /api/weather`). Only `temp` and `condition` are
required; conditions are Home Assistant's weather states (`sunny`,
`clear-night`, `partlycloudy`, `rainy`, `lightning-rainy`, …). Fields the
device does not use are ignored. Weather that is not refreshed for three hours
disappears instead of going stale.

```json
{
  "temp": 4.2, "condition": "rainy", "min": 1, "max": 6, "is_day": true,
  "sunrise": "07:38", "sunset": "16:05",
  "hourly": [{"hour": 17, "temp": 3.9, "rain": 40, "condition": "rainy", "is_day": false}],
  "daily": [{"date": "2026-11-22", "min": 1, "max": 6, "condition": "cloudy"}]
}
```

`hourly` (up to 12, local hours) feeds the forecast curve, `daily` (up to 4,
starting today) the day cards, `sunrise`/`sunset` the calendar view. A Home
Assistant automation that sends a weather entity every 15 minutes:

```yaml
triggers:
  - trigger: time_pattern
    minutes: "/15"
actions:
  - action: weather.get_forecasts
    target: { entity_id: weather.home }
    data: { type: hourly }
    response_variable: hourly
  - action: weather.get_forecasts
    target: { entity_id: weather.home }
    data: { type: daily }
    response_variable: daily
  - action: mqtt.publish
    data:
      topic: herald/data/weather
      retain: true
      payload: >-
        {% set w = 'weather.home' %}
        {% set ns = namespace(h=[], d=[]) %}
        {% for f in hourly[w].forecast[:12] %}
          {% set ns.h = ns.h + [{"hour": (f.datetime | as_datetime | as_local).hour,
            "temp": f.temperature, "rain": f.precipitation_probability or 0,
            "condition": f.condition}] %}
        {% endfor %}
        {% for f in daily[w].forecast[:4] %}
          {% set ns.d = ns.d + [{"date": (f.datetime | as_datetime | as_local).date() | string,
            "min": f.get('templow', f.temperature), "max": f.temperature,
            "condition": f.condition}] %}
        {% endfor %}
        {{ {"temp": state_attr(w, 'temperature'), "condition": states(w),
            "is_day": is_state('sun.sun', 'above_horizon'),
            "sunrise": as_timestamp(state_attr('sun.sun', 'next_rising')) | timestamp_custom('%H:%M'),
            "sunset": as_timestamp(state_attr('sun.sun', 'next_setting')) | timestamp_custom('%H:%M'),
            "hourly": ns.h, "daily": ns.d} | to_json }}
```

## HTTP API

Plain HTTP on the local network. If an access token is set, every request
except `GET /` and `GET /api/state` needs the header `X-Herald-Token`. The
token guards against accidents on a shared network; it is not encryption.
Errors come back as `{"error": "..."}`.

| Request | Body | Effect |
|---|---|---|
| `GET /api/state` | | Everything the device is doing right now (with `ETag`; unchanged polls get `304`) |
| `GET`, `PUT /api/settings` | any subset of the settings | Reads, or validates and saves |
| `PUT`, `DELETE /api/items/<id>` | item JSON or plain text | Adds/replaces, or removes an item |
| `GET`, `DELETE /api/items` | | The feed, or empties it |
| `GET /api/screens` | | All screens by name, as sent (placeholders included), and edited built-in pages |
| `PUT`, `DELETE /api/screens/<name>` | screen JSON | Saves a screen on the device (reply: bytes used of 10 KB), or removes it. `home`, `forecast`, `calendar` edit those pages; deleting them restores the page |
| `GET /api/defaults` | | Each built-in page as a screen for this display, and whether it was edited |
| `GET /api/values` | | All values, and keys screens use without a value (`null`) |
| `PUT`, `DELETE /api/values/<key>` | as on MQTT | Sets or removes a value |
| `GET /api/icons` | | Uploaded icons |
| `PUT`, `DELETE /api/icons/<name>` | `{"w","h","bits"}` | Saves or removes an icon of your own |
| `PUT`, `DELETE /api/weather` | weather JSON | Replaces or removes the weather |
| `POST /api/view` | `{"view":"home"}` | Shows a view or screen and wakes the display |
| `POST /api/tap`, `/api/swipe` | `{"x","y","long"}`, `{"dir"}` | A gesture as if made on the screen |
| `POST /api/display` | `{"on":false}` | Sends the display to sleep, or wakes it |
| `GET /api/log` | | The last 80 log lines |
| `POST /api/ota` | the firmware `.bin` | Updates and restarts (device only) |
| `POST /api/restart` | | Restarts |
| `POST /api/wifi` | `{"ssid","password"}` | Saves credentials and restarts |

## Claude Code hook

`tools/claude-hook.sh working|waiting|done|clear` keeps a `claude` item in the
feed up to date (`HERALD_ITEM` changes the id, e.g. one per machine). To wire
it up, add hooks to `~/.claude/settings.json` (adjust the path and URL):

```json
{
  "hooks": {
    "UserPromptSubmit": [{ "hooks": [{ "type": "command", "command": "HERALD_URL=http://herald /path/to/tools/claude-hook.sh working" }] }],
    "Notification":     [{ "hooks": [{ "type": "command", "command": "HERALD_URL=http://herald /path/to/tools/claude-hook.sh waiting" }] }],
    "Stop":             [{ "hooks": [{ "type": "command", "command": "HERALD_URL=http://herald /path/to/tools/claude-hook.sh done" }] }]
  }
}
```

The script gives up after three seconds and always exits successfully, so a
switched-off display does not slow Claude Code down.
