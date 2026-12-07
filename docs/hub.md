# Hub

One web app for several displays. Every display serves its own web app; the
hub keeps a list of them, finds new ones on the network, and changes
settings, views and screens on many at once. It runs on any machine on the
same network as the displays (a home server, a Raspberry Pi, a NAS), as a
program or as a Docker image.

The hub only uses each display's [HTTP API](mqtt-and-http.md#http-api). The
browser talks to the hub alone: the displays' access tokens stay on the
hub, and the web app can replace a token but never read it.

## What it does

- **Displays**: the displays in the hub, each with whether it answers, its
  board, firmware and view; below them the displays found on the network,
  which the hub looks for over mDNS when the page opens. Each one found is
  added with one click. A display the search misses is added by host name
  (`herald-office.local`) or address, with its access token if it has one:
  the hub asks it first, so a typo or a wrong token shows at once. Where
  mDNS does not get through, the hub can scan a subnet instead.
- **A display's page**: its state and feed, view buttons, the display on or
  off, the e-paper picture, its settings (only the ones its firmware has),
  its screens, its log, and how the hub reaches it. A link opens its own web
  app, which has the screen builder, values and firmware updates.
- **All displays**: pick displays, then apply settings to all of them (theme,
  language, brightness, time zone, night mode, rotation, MQTT broker, shared
  data prefix, …), copy a screen with the icons it uses from one display to
  the others, switch them to a view, turn them on or off, remove a screen, or
  restart them. Each display's result is listed: changed, already set, not on
  its firmware, or why it failed.

## Running it

### Docker Compose

`docker-compose.yml` in the repository builds and starts the hub:

```sh
docker compose up -d --build
```

Then open `http://<that machine>:8090/`. The list is kept in the volume
`hub-data`.

The compose file uses `network_mode: host`, because mDNS (finding displays
and reaching `<name>.local`) is multicast on the local network and only the
host's own network passes it. This works on Linux. Docker Desktop (macOS,
Windows) runs containers in a virtual machine, where multicast does not
reach the network: there, add displays by address and use the subnet scan,
or run the hub without Docker.

Without host networking, publish the port instead:

```yaml
    ports: ["8090:8090"]
```

### Docker

Every release publishes the image for `linux/amd64` and `linux/arm64`:

```sh
docker run -d --init --network host -v herald-hub:/data --name herald-hub ghcr.io/bircni/herald-hub
```

`ghcr.io/bircni/herald-hub:nightly` follows `main`: it is rebuilt on every
push there once the tests pass, and is not a release. It reports its
version as `0.2.0-dev+g<commit>`, at the foot of the web app.

Or build it from the repository:

```sh
docker build -t herald-hub .
docker run -d --init --network host -v herald-hub:/data --name herald-hub herald-hub
```

An image built this way reports its version as `0.2.0-dev`: the build has
no git to ask which commit it is. `--build-arg HERALD_VERSION=…` sets it.

`--init` lets the hub stop at once on `docker stop`. The image runs as the
user `nonroot` (UID 65532); a named volume takes care of the permissions,
a directory mounted from the host must be writable by that user
(`sudo chown 65532 ./hub-data`).

The Dockerfile builds for `linux/amd64` and `linux/arm64`, cross-compiling
on the build machine:

```sh
docker buildx build --platform linux/amd64,linux/arm64 -t herald-hub .
```

### From source

```sh
cargo run --release -p hub -- --data ./hub-data
```

and open `http://localhost:8090/`.

### Options

| Flag | Variable | Default | |
|---|---|---|---|
| `--listen ADDR:PORT` | `HERALD_HUB_LISTEN` | `0.0.0.0:8090` | Where the web app listens |
| `--data DIR` | `HERALD_HUB_DATA` | `data` (`/data` in the image) | Where the list of displays is kept |
| `--no-mdns` | `HERALD_HUB_MDNS=off` | on | Do not use mDNS: no search over mDNS, and `.local` names are left to the system |
| | `HERALD_HUB_TOKEN` | none | Ask for this token before anything else, see [Security](#security) |

A flag wins over its variable.

### Behind a reverse proxy

The web app asks the hub with relative paths, so a reverse proxy can serve
it under a sub-path, as long as it strips the prefix before passing requests
on. With Caddy:

```caddyfile
redir /herald-hub /herald-hub/
handle_path /herald-hub/* {
	reverse_proxy hub:8090
}
```

The redirect matters: at `/herald-hub` without the trailing slash, the
browser would resolve the web app's paths against the root of the host.

## Finding displays

Displays announce themselves over mDNS as `<host name>.local` with an
`_http._tcp` service. The hub looks for those services for three seconds
and asks each one for `/api/state`; only Herald displays answer that the
way it expects, so printers and routers with a web page are left out.

Where multicast does not get through (another subnet, a VLAN, Docker
without host networking), tick **Scan a subnet**: the hub asks every
address of it, 64 at a time, at most a /22 (1022 addresses) per search.
It suggests its own networks; for a display on another port (the
simulator), give the port.

A display added by its `.local` name is found again after its address
changes: the hub resolves the name itself over mDNS (within a container
too), and asks again every two minutes. One added by address keeps that
address; give it a fixed one in the router, or change it on the display's
page under **Connection**.

## Security

The hub keeps every display's access token in `displays.json` in its data
directory, readable only by the hub's user. Whoever can use the hub can
change every display on the list, so:

- On a network others share, start the hub with `HERALD_HUB_TOKEN`. The web
  app then asks for it once and keeps it in the browser. Requests to the API
  need it in the header `X-Herald-Hub-Token`; only the page itself and
  `GET /api/hub` do not.
- The hub speaks plain HTTP, as the displays do. To reach it from outside
  the home network, put it behind a reverse proxy with TLS and a login, or
  use a VPN.

What the hub does to keep tokens and displays safe:

- The web app never sees a token. The list says only whether the hub has
  one; a display's settings come with `token` and `mqtt_password` replaced
  by `"secrets": {"token": true, "mqtt_password": false}`, which says which
  are set. A new token or password can still be sent; when a display's token
  is changed through the hub, the hub keeps the new one.
- `POST` and `PUT` must be `Content-Type: application/json`, which a page on
  another site cannot send without the browser asking first, and the hub
  never says yes. So another site open in the same browser cannot use the
  hub directly. A site that points its own name at the hub's address (DNS
  rebinding) still can when the hub has no token: set `HERALD_HUB_TOKEN`
  where that matters.
- Only a display's `/api/...` is passed on, never firmware updates
  (`/api/ota`), and its replies only as JSON, text or BMP pictures, with
  `X-Content-Type-Options: nosniff`.
- A display that refuses the hub's token is reported as `403`, apart from
  the hub's own `401`.

## Changing many displays

Settings are read from each display first; only the ones that differ are
sent, and only those its firmware has. A newer setting (such as
`mqtt_data_prefix`) goes to the displays that know it, and the others say
"not on this firmware" instead of failing. A display that refuses a value
keeps all its settings unchanged.

The host name and the MQTT topic prefix belong to one display each and are
refused for several at once; change them on the display's page. The shared
**data prefix** is made for the opposite: displays with the same data prefix
show the same items, values and weather.

Copying a screen sends the screen and the uploaded icons it uses that the
target does not have yet; a screen of the same name is replaced. A target
with a different icon of the same name keeps its own, and the screen shows
that one there; the result lists it.

The hub asks the displays for their state only while its web app is open,
every four seconds, and waits at most 1.5 seconds; a slower display shows
its last state until it answers.

## HTTP API

Everything the web app does goes through this API, so scripts can use it
too. Bodies are JSON; errors are `{"error": "..."}`.

| Method and path | |
|---|---|
| `GET /api/hub` | `{"version", "token_required"}`; needs no token |
| `GET /api/displays` | `{"displays": [...]}`: each with `id`, `name`, `host`, `url`, `token_set`, `online`, `error` and the last `state` |
| `POST /api/displays` | Add `{"host", "name"?, "token"?, "force"?}`. Asks the display first: `422` if it is no display or the token is wrong, `502` if it does not answer; `force: true` adds it anyway |
| `GET /api/displays/<id>` | One display, asked again |
| `PUT /api/displays/<id>` | Change `{"name"?, "host"?, "token"?}`; `"token": ""` forgets it |
| `DELETE /api/displays/<id>` | Remove it from the hub; the display keeps everything |
| `GET`, `POST`, `PUT`, `DELETE /api/displays/<id>/api/...` | Passed on to the display with its token, e.g. `/api/displays/office/api/view` |
| `GET /api/discover` | `{"mdns", "subnets"}`: whether mDNS is on, and the hub's own networks |
| `POST /api/discover` | Search `{"mdns"?, "scan"?, "subnet"?, "port"?}`; returns `found` (`host`, `address`, `name`, `board`, `device`, `version`, `token_required`, `known`), `asked` and why mDNS was not used |
| `POST /api/bulk/settings` | `{"targets", "settings": {...}}` |
| `POST /api/bulk/screen` | `{"targets", "source": "<id>", "name": "<screen>"}` |
| `POST /api/bulk/request` | `{"targets", "method", "path", "body"?}`: the same request to each display, e.g. `POST /api/view`. Not for `/api/settings`; use `bulk/settings` |

`targets` is `"all"` or a list of ids. Bulk requests answer
`{"results": [...]}`, one entry per display, with `ok` and either what
happened or `status` and `error`.

```sh
curl -X POST http://hub.lan:8090/api/bulk/settings \
  -H 'Content-Type: application/json' -H 'X-Herald-Hub-Token: ...' \
  -d '{"targets":"all","settings":{"theme":"light","timezone":"CET-1CEST,M3.5.0,M10.5.0/3"}}'
```

## Development

The hub is the crate `crates/hub`: `server.rs` (API and the way through to
the displays), `bulk.rs` (many displays at once), `discover.rs` and
`mdns.rs` (finding and reaching displays), `store.rs` (the list),
`device.rs` (the HTTP client). The web app is one file,
`crates/hub/web/index.html`, built into the binary.

`cargo test -p hub` runs the unit tests and `tests/e2e.rs`, which starts
simulators and a hub and goes through adding, bulk settings, copying a
screen with its icons, tokens and the subnet scan. To try the web app with a
few displays:

```sh
cargo run -p simulator -- --headless --demo --port 8081 &
cargo run -p simulator -- --headless --demo --board reterminal-e1001 --port 8082 &
cargo run -p hub -- --data /tmp/hub --no-mdns
```

and add `127.0.0.1:8081` and `127.0.0.1:8082`.
