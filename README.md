# Herald

[![CI](https://github.com/bircni/esp32-herald/actions/workflows/ci.yml/badge.svg)](https://github.com/bircni/esp32-herald/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A small status display for your desk. Herald is Rust firmware for ESP32
display boards that shows a clock, the weather and a feed of what your other
systems tell it: an open window, Claude Code waiting for input, a failed
build. It fetches nothing on its own; Home Assistant or any other MQTT
client sends it what to show.

<p align="center">
  <img src="docs/images/home.png" width="480" alt="The home view: a large clock, the weather, and a feed of open windows and build results">
</p>

| Forecast | Calendar | A custom screen |
|---|---|---|
| ![Hourly curve with rain chances and four day cards](docs/images/forecast.png) | ![Today, the month grid, sunrise and sunset](docs/images/calendar.png) | ![Energy screen with value, gauge, chart, list, progress bar and countdown widgets](docs/images/screen-energy.png) |

![The web app: a live mirror of the device's screen with view buttons, brightness and status](docs/images/web-overview.png)

On the e-paper board, used upright, everything is on one tall page; in
landscape (chosen on the web app's Display page) it is three columns:

<p align="center">
  <img src="docs/images/epaper.png" width="160" alt="The e-paper dashboard: clock, weather, the next hours, the feed and the next days">
</p>

## Features

- **Feed** of short items over MQTT or HTTP, most urgent first, with colours,
  icons and how long each state has lasted.
- **Weather and forecast** pushed from Home Assistant, plus a calendar view.
- **Screens you design** in the web app from 17 widget types (values,
  gauges, charts, lists, countdowns, the forecast, the feed, a month, …),
  in a grid, saved on the device. Placeholders like `{solar}` take values
  sent over MQTT or bound to any topic (zigbee2mqtt, Home Assistant
  statestream). The built-in pages can be edited too, and icons can be
  your own.
- **Info page** with the address, MQTT, battery and firmware, one button
  press away.
- **Web app** with a live mirror you can tap, a screen builder, settings,
  logs and firmware updates over WiFi.
- **Night mode**, auto-rotation, a setup page that opens by itself on your
  phone, and Home Assistant-friendly messages (numbers may be strings,
  errors are reported on MQTT).

## Boards

| Board | Name | Screen | Input |
|---|---|---|---|
| Freenove ESP32 Display 3.5" (FNK0103) | `freenove-35` | 480x320 colour TFT | touch |
| Elecrow CrowPanel ESP32 5.79" E-Paper | `crowpanel-579` | 272x792 e-paper, upright or landscape | rotary switch, buttons |
| Seeed reTerminal E1001 | `reterminal-e1001` | 800x480 7.5" e-paper, landscape | buttons |

Another board is one small crate with its pins and drivers; see
[Adding a board](docs/adding-a-board.md).

## Quick start

Try it on your computer first (needs Rust and SDL2, e.g. `brew install sdl2`):

```sh
LIBRARY_PATH=/opt/homebrew/lib cargo run -p simulator -- --demo
```

A 480x320 window opens (the mouse is your finger) and the web app runs at
<http://127.0.0.1:8080>. `--board crowpanel-579` shows the e-paper board
instead (arrow keys and Enter are its rotary switch).

To install a release, download `herald-<board>-<version>-full.bin` from
[Releases](https://github.com/bircni/esp32-herald/releases) and write it over
USB (`cargo install espflash` first):

```sh
espflash write-bin 0x0 herald-crowpanel-579-0.1.0-full.bin
```

To build and flash it yourself instead (by its name from the table above):

```sh
cargo install espup espflash ldproxy && espup install --targets esp32,esp32s3
. ~/export-esp.sh && cd firmware && make flash-freenove-35
```

On first boot (TFT board), tap the four calibration crosses, then join the `Herald-XXXX`
network with your phone and enter your WiFi. Later updates go over WiFi from
the web app, with the release's `-update.bin`.

## Sending things

Set your MQTT broker in the web app, then publish data under the data
prefix and commands under the device prefix (by default `herald/data` and
`herald`):

| Topic | Payload |
|---|---|
| `herald/data/item/<id>` | `Front door open`, or JSON with `text`, `color`, `icon`, `since`, `ttl`, …; empty removes it |
| `herald/data/value/<key>` | a value that custom screens show where they say `{key}` |
| `herald/data/weather` | current weather and forecast, e.g. from a Home Assistant weather entity |
| `herald/cmd/screen` | `home`, `forecast`, `calendar` or a screen name |

```sh
mosquitto_pub -h broker.lan -r -t herald/data/item/window.kitchen \
  -m '{"text":"Kitchen window open","color":"red","icon":"window"}'
```

Each display needs its own device prefix. It reports its status, state,
settings and current screen under `herald/state/`. Displays that should show
the same items and weather can share one data prefix. Custom screens are each
display's own setup, made in its web app. The web app's Connections page
lists every topic with your prefixes filled in.

## Several displays

The hub is one web app for all your displays: it finds them on the network,
shows how each one is doing, and changes settings, views and screens on many
at once. Run it on any machine on the same network, with Docker:

```sh
docker compose up -d --build
```

or from source with `cargo run --release -p hub`, then open
`http://<that machine>:8090/`. See [Hub](docs/hub.md).

## Documentation

- [Using Herald](docs/guide.md): first boot, the web app, views, night mode,
  custom screens and all widgets.
- [MQTT and HTTP](docs/mqtt-and-http.md): every topic and field, weather,
  Home Assistant automations, the HTTP API and the Claude Code hook.
- [Hub](docs/hub.md): one web app for several displays, with Docker.
- [Development](docs/development.md): hardware, project layout, building,
  testing, releasing and design notes.
- [Adding a board](docs/adding-a-board.md): what a new board needs.

## License

[MIT](LICENSE)
