# Plan: screens on the device, values from MQTT, editable built-ins

**Status: done** (see Steps).

Goal: every page the device shows, the built-in ones included, is a
screen you can edit in the web app. Screens are saved on the device and
survive a restart without a broker. What changes (a temperature, a
power reading, a chart) arrives as **values** over MQTT or HTTP and fills
**placeholders** in the screens, so a sender publishes numbers, not
layouts.

## Today

- Custom screens live in RAM. They arrive whole as
  `<prefix>/data/screen/<name>` or over HTTP; the web app's Publish sends
  them to the broker retained, which is the only reason they come back
  after a restart. Without MQTT, a screen made in the web app is gone on
  the next boot.
- To change one number, a sender republishes the whole screen JSON (up to
  4 KB), layout and all.
- Home, forecast and calendar are drawn by fixed code per layout and
  cannot be changed. On e-paper, forecast and calendar are part of one
  dashboard.
- Widgets are laid out automatically by count (1 full, 2 side by side,
  3 in a row, 4 as 2x2, 5-6 as 3x2), at most 6 per screen.
- The designer previews the colour 480x320 look on every board.

## The model

Three kinds of data, each with one job:

| | What | Where it lives | Who writes it |
|---|---|---|---|
| **Screen** | A layout: grid, widgets, labels, placeholders | Flash (NVS), written only when you save | The web app; HTTP |
| **Value** | One live reading: number, text or list of numbers | RAM | MQTT, HTTP, or a binding |
| **Item** | A feed entry (unchanged) | RAM | MQTT, HTTP |

Values are what you asked for with "set on your own topic": a value is
like an item, named by its topic.

### Values

```
<prefix>/data/value/<key>     payload: 21.5 | "open" | [0, 0.4, 1.8] | {"value": 21.5, "unit": "°C"}
                              empty payload removes the value
PUT /api/values/<key>         same payload
GET /api/values               all current values
```

Keys are `[a-z0-9_.-]`, up to 24 characters, like item ids. Senders
publish retained so values come back after a restart from the broker;
the device never writes values to flash, so a reading every second
costs nothing.

**Bindings** (optional, saved on the device): a key can also be fed from
any other topic, with an optional JSON field, so Home Assistant
statestream, zigbee2mqtt or Tasmota work without an automation:

```json
{"solar": {"topic": "zigbee2mqtt/inverter", "field": "power"},
 "outside": {"topic": "homeassistant/sensor/outside_temperature/state"}}
```

The device subscribes to exactly the bound topics. A binding is set in
the designer where the placeholder is used ("where does `{solar}` come
from?": Herald topic, or another topic and field).

### Placeholders

Any text field of a widget may contain `{key}`; a number field may be
`"{key}"` as a whole. An optional format follows a colon:

| In the screen | Value | Shown |
|---|---|---|
| `"{solar}"` with unit `kW` | `3.247` | `3.247 kW` |
| `"{solar:.1}"` | `3.247` | `3.2` |
| `"Window {kitchen}"` | `"open"` | `Window open` |
| chart `"values": "{solar_today}"` | `[0, 0.4, 1.8]` | the chart |
| `"{missing}"` | none yet | `–` |

`{{` and `}}` stand for literal braces.

### Screens on the device

- Saving in the web app (or `PUT /api/screens/<name>`) stores the screen
  in NVS. The web app no longer publishes screens to the broker.
- `<prefix>/data/screen/<name>` keeps working for senders that push whole
  screens (RAM, as today). A name that is saved on the device is not
  replaced by such a message; it is rejected on `state/error` ("saved on
  the device; send values instead"). Saving an MQTT screen in the web app
  takes it over: the device clears its retained message.
- `lifetime` stays for pushed screens.
- Budget: the NVS partition is 20 KB on every board (settings and WiFi
  use about 2 KB). Screens are stored compactly and limited to 10 KB in
  all, reported on save ("3.1 KB of 10 KB used"). Changing the partition
  table would need a USB flash on existing devices, so it stays.

### Built-in screens as defaults

Home, forecast and calendar become ordinary screens made of widgets,
with a default per layout (colour 480x320, upright 272x792, wide 792x272
and 800x480) compiled into the firmware. Editing one saves your version;
**Reset to default** deletes it. They can be hidden or reordered like any
screen. Setup, calibration and the menu stay fixed code.

That needs widgets for what the built-ins draw:

| Widget | Shows |
|---|---|
| `clock` (exists) | time; option: seconds, size |
| `date` | weekday and date |
| `weather` (exists) | current weather: icon, temperature, min/max, condition |
| `hours` | the next hours: time, icon, temperature, rain |
| `days` | the next days: weekday, icon, high, low |
| `feed` | the feed, as many items as fit, "+N more" |
| `month` | the month grid with today marked |
| `sun` | sunrise and sunset |

And a layout that can express the dashboards: a grid of columns and rows,
each widget with an optional span, placed in order (row by row, skipping
taken cells). The wide dashboard becomes 3x2 with the feed spanning both
rows; without a grid the current automatic layout stays. Each widget can
drop its frame (built-ins have none). `MAX_WIDGETS` goes from 6 to 12.

### MQTT layout after the change

To the device (new: `value`):

| Topic | Payload |
|---|---|
| `<prefix>/data/item/<id>` | item JSON; empty removes (unchanged) |
| `<prefix>/data/value/<key>` | number, text, list or `{"value":…}`; empty removes |
| `<prefix>/data/weather` | weather JSON (unchanged) |
| `<prefix>/data/screen/<name>` | a whole screen, for senders that push layouts (unchanged, see above) |
| `<prefix>/cmd/clear`, `cmd/screen`, `cmd/settings` | unchanged |
| any bound topic | as configured |

From the device (new: `values`): `state/values` lists every key the
screens use and whether it has a value, published when that changes, so
Home Assistant and the designer can see what is still missing.

### System values and the info page

The device keeps its own state as values under `sys.`: `sys.hostname`,
`sys.ip`, `sys.wifi` (good, fair, weak), `sys.mqtt`, `sys.topic`,
`sys.battery`, `sys.version`, `sys.board`, `sys.language`, `sys.theme`.
Senders cannot set them; any screen may use them. The **info page** is a
built-in screen made of them, last in the page order, reached with the
buttons or the web app and never by rotation. Boards that can measure
their battery report it in `/api/state` and in `state` on MQTT
(`"battery"`, percent or null).

## The designer

- Two columns that both stay in view: the preview (sticky) and the
  editor. The preview is drawn in the browser for the board's own screen:
  its size and orientation, black and white for e-paper, the board's
  fonts as far as the browser has them.
- Click a widget in the preview to edit it; drag to reorder or to move it
  in the grid; span handles on the selected widget.
- Real controls: colour swatches (only on boards with a colour screen),
  style as a toggle, numbers as numbers, chart values as a list, and for
  every field a placeholder picker that lists known keys with their
  current values (`{solar}` = 3.2).
- **Sample values**: each placeholder can get a sample in the designer,
  used by the preview while the real value is missing, to try a screen
  before anything publishes to it. Samples stay in the browser.
- **Icon picker**: the icons as a grid to choose from, with search.
- A Values panel: all keys, current value, where it comes from (Herald
  topic or binding), and the topic to publish to, ready to copy.
- Built-in screens in the same list with "default" or "edited" and
  Reset to default. The JSON stays available under "Advanced".

## Icons

- Icons you add yourself, AWTRIX style: `PUT /api/icons/<name>` (or
  upload in the web app) with a small monochrome image (PNG or a pixel
  list), saved on the device within the budget, usable like built-in
  icons by name. No icon sets are bundled from other projects.
- Icons and colours that follow a value: an `icon` or `color` field may
  list rules, the first that matches wins, like a gauge's zones:
  `"icon": [{"below": 0, "icon": "snow"}, {"above": 25, "icon": "sun"},
  {"icon": "cloud"}]` with the widget's value (or `"of": "{key}"`).

## Steps

Each step ends green (tests, clippy on host and firmware) and checked on
the reTerminal and in the simulator. Commit per step.

1. **Values and placeholders.** (done) `data/value/<key>`, `/api/values`,
   placeholder substitution with formats, `state/values`. Screens keep
   their current storage.
2. **Screens on the device.** (done) NVS storage with the budget, save instead
   of publish, takeover and rejection rules for MQTT screens.
2b. **Info page and battery.** System values, the info page, battery on
   the reTerminal. (done)
3. **Bindings.** (done) Saved on the device; subscribe to bound topics; JSON
   field extraction.
4. **Grid and data widgets.** (done) Grid with spans, frameless widgets,
   `date`, `hours`, `days`, `feed`, `month`, `sun`; 12 widgets; icon and
   colour rules that follow a value.
5. **Built-ins as default screens.** (done) Each layout has a default
   screen for home, forecast and calendar (`GET /api/defaults`); saving
   a screen under one of those names replaces the page, deleting it
   brings the page back. Changed from the first plan: a page nobody
   edited is still drawn by its own code, so nothing looks different
   until it is edited, and the hand-made views stay. On e-paper an
   edited forecast or calendar becomes a page of its own.
6. **Designer.** (done) The new editor described above, with the per-board
   preview, sample values and the icon picker.
6b. **Own icons.** (done) Upload and store icons on the device.
7. **Docs.** (done) `docs/mqtt-and-http.md`, the guide, README.

## Open questions

- Step 5 changes how the colour board's views are drawn (region redraw
  per widget instead of hand-made regions). The swipe animations between
  views stay; the home view's own small animations, if any, need checking.
- Should values have a lifetime like items (shown as `–` after N minutes
  without an update)? Proposed: optional `"lifetime"` in the JSON form.
