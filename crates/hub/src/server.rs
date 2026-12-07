//! The hub's HTTP API and web app, and the way through to the displays.
//!
//! The browser only ever talks to the hub: tokens stay here, and a
//! display's secrets (its token, the MQTT password) can be replaced from
//! the browser but never read.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    io::Read,
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};

use crate::{
    Rejection, bulk,
    device::{Call, Client, Reply},
    discover,
    mdns::Mdns,
    reject,
    store::{self, Change, Display, Store},
};

/// The hub's own token header, apart from the displays' `X-Herald-Token`.
pub const TOKEN_HEADER: &str = "X-Herald-Hub-Token";
/// Longer request bodies are refused.
pub const BODY_MAX: usize = 64 * 1024;
/// Requests handled at the same time.
const WORKERS: usize = 16;
/// How old a display's state may be when the list is asked for.
const FRESH: Duration = Duration::from_secs(3);
/// How long the list waits for displays; slower ones show their last state.
const LIST_WAIT: Duration = Duration::from_millis(1500);
/// Settings the browser may replace but never read.
const SECRETS: [&str; 2] = ["token", "mqtt_password"];
/// Content types passed on from a display; anything else is sent as bytes,
/// so a strange device cannot put a page on the hub's origin.
const PASSED_TYPES: [&str; 3] = ["application/json", "text/plain", "image/bmp"];

const PAGE: &str = include_str!("../web/index.html");
static PAGE_ETAG: LazyLock<String> = LazyLock::new(|| {
    let mut h = DefaultHasher::new();
    PAGE.hash(&mut h);
    crate::VERSION.hash(&mut h);
    format!("\"{:016x}\"", h.finish())
});

pub struct Request<'a> {
    pub method: &'a str,
    /// Path, optionally with a query string.
    pub path: &'a str,
    /// Value of the `X-Herald-Hub-Token` header.
    pub token: Option<&'a str>,
    pub content_type: Option<&'a str>,
    pub if_none_match: Option<&'a str>,
    pub body: &'a [u8],
}

#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub content_type: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Response {
    fn json(status: u16, value: &Value) -> Self {
        Self {
            status,
            content_type: "application/json".to_owned(),
            headers: vec![("Cache-Control", "no-store".to_owned())],
            body: value.to_string().into_bytes(),
        }
    }

    fn error(e: &Rejection) -> Self {
        Self::json(e.status, &json!({ "error": e.message }))
    }
}

/// What the hub last heard from a display.
#[derive(Clone, Default)]
struct Seen {
    state: Option<Value>,
    etag: Option<String>,
    /// Why the last attempt failed; `None` when it worked.
    error: Option<String>,
    at: Option<Instant>,
    /// Whether a request for the state is on its way.
    asking: bool,
}

pub struct Hub {
    store: Mutex<Store>,
    /// For requests made on the user's behalf.
    pub client: Client,
    /// Gives up quickly, for asking many addresses while searching.
    scanner: Client,
    mdns: Option<Arc<Mdns>>,
    seen: Arc<Mutex<HashMap<String, Seen>>>,
    /// The hub's own token; empty when it has none.
    token: String,
}

impl Hub {
    #[must_use]
    pub fn new(store: Store, mdns: Option<Mdns>, token: String) -> Self {
        let mdns = mdns.map(Arc::new);
        Self {
            store: Mutex::new(store),
            client: Client::new(Duration::from_secs(5), mdns.clone()),
            scanner: Client::new(Duration::from_millis(1500), None),
            mdns,
            seen: Arc::new(Mutex::new(HashMap::new())),
            token,
        }
    }

    fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn seen(&self) -> MutexGuard<'_, HashMap<String, Seen>> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// # Errors
    /// An unknown id (404).
    pub fn display(&self, id: &str) -> Result<Display, Rejection> {
        self.store()
            .get(id)
            .cloned()
            .ok_or_else(|| reject(404, format!("no display {id:?}")))
    }

    /// The displays a bulk request names: `"all"`, or a list of ids.
    ///
    /// # Errors
    /// Unknown ids, or none at all.
    pub fn targets(&self, spec: &Value) -> Result<Vec<Display>, Rejection> {
        let store = self.store();
        let targets: Vec<Display> = match spec {
            Value::String(all) if all == "all" => store.displays().to_vec(),
            Value::Array(ids) => ids
                .iter()
                .map(|id| {
                    id.as_str()
                        .and_then(|id| store.get(id))
                        .cloned()
                        .ok_or_else(|| reject(404, format!("no display {id}")))
                })
                .collect::<Result<_, _>>()?,
            Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Object(_) => {
                return Err(reject(400, r#"targets must be "all" or a list of ids"#));
            }
        };
        drop(store);
        if targets.is_empty() {
            return Err(reject(400, "choose at least one display"));
        }
        Ok(targets)
    }

    /// Keeps a display's new token after it was changed through the hub.
    pub fn remember_token(&self, id: &str, token: &str) {
        let change = Change {
            token: Some(token.to_owned()),
            ..Change::default()
        };
        let kept = self.store().update(id, change);
        if let Err(e) = kept {
            eprintln!("could not keep the new token of {id}: {}", e.message);
        }
    }

    fn authorized(&self, given: Option<&str>) -> bool {
        self.token.is_empty() || token_matches(&self.token, given)
    }

    /// Asks the displays whose state is older than `max_age` for it, all at
    /// once, and waits up to `wait` for the answers. Slower answers are kept
    /// when they come; until then the last state stands. A display is never
    /// asked twice at the same time.
    fn refresh(&self, displays: &[Display], max_age: Duration, wait: Duration) {
        let (done, answered) = mpsc::channel();
        let mut asked = 0;
        let mut seen = self.seen();
        for d in displays {
            let entry = seen.entry(d.id.clone()).or_default();
            if entry.asking || entry.at.is_some_and(|at| at.elapsed() < max_age) {
                continue;
            }
            entry.asking = true;
            asked += 1;
            let (client, all, done) = (self.client.clone(), Arc::clone(&self.seen), done.clone());
            let (d, etag) = (d.clone(), entry.etag.clone());
            thread::spawn(move || {
                let call = Call {
                    if_none_match: etag.as_deref(),
                    ..Call::get("/api/state")
                };
                note(&all, &d.id, client.send(&d.host, &d.token, &call));
                let _ = done.send(());
            });
        }
        drop(seen);
        let deadline = Instant::now() + wait;
        for _ in 0..asked {
            let left = deadline.saturating_duration_since(Instant::now());
            if answered.recv_timeout(left).is_err() {
                break;
            }
        }
    }

    /// A display as the web app sees it: no token, the last state.
    fn summary(&self, d: &Display) -> Value {
        let seen = self.seen().get(&d.id).cloned().unwrap_or_default();
        json!({
            "id": d.id,
            "name": d.name,
            "host": d.host,
            "url": format!("http://{}/", d.host),
            "token_set": !d.token.is_empty(),
            "online": seen.at.is_some() && seen.error.is_none(),
            "error": seen.error,
            "state": seen.state,
        })
    }

    fn list(&self) -> Value {
        let displays = self.store().displays().to_vec();
        self.refresh(&displays, FRESH, LIST_WAIT);
        let list: Vec<Value> = displays.iter().map(|d| self.summary(d)).collect();
        json!({ "displays": list })
    }

    /// Checks that `host` is a display and that `token` is right for it;
    /// returns its state.
    fn check(&self, host: &str, token: &str) -> Result<Value, Rejection> {
        let reply = self
            .client
            .send(host, token, &Call::get("/api/state"))
            .map_err(|e| reject(502, e))?;
        let state = reply
            .json()
            .filter(|s| reply.ok() && discover::is_display(s))
            .ok_or_else(|| reject(422, format!("{host} answers, but not as a Herald display")))?;
        if state["token_required"] == true {
            if token.is_empty() {
                return Err(reject(422, "this display needs its access token"));
            }
            let reply = self
                .client
                .send(host, token, &Call::get("/api/settings"))
                .map_err(|e| reject(502, e))?;
            if reply.status == 401 {
                return Err(reject(422, "the display does not accept this token"));
            }
        }
        Ok(state)
    }

    fn add(&self, body: &[u8]) -> Result<Response, Rejection> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct New {
            host: String,
            #[serde(default)]
            name: String,
            #[serde(default)]
            token: String,
            /// Add it even if it does not answer now.
            #[serde(default)]
            force: bool,
        }
        let new: New = parse(body)?;
        let host = store::normalize_host(&new.host).map_err(|e| reject(400, e))?;
        let token = new.token.trim();
        let mut name = new.name.trim().to_owned();
        let state = if new.force {
            None
        } else {
            let state = self.check(&host, token)?;
            if name.is_empty() {
                state["hostname"]
                    .as_str()
                    .unwrap_or_default()
                    .clone_into(&mut name);
            }
            Some(state)
        };
        let display = self.store().add(&name, &host, token)?;
        if let Some(state) = state {
            let seen = Seen {
                state: Some(state),
                at: Some(Instant::now()),
                ..Seen::default()
            };
            self.seen().insert(display.id.clone(), seen);
        }
        Ok(Response::json(201, &self.summary(&display)))
    }

    /// `GET`, `PUT` and `DELETE /api/displays/<id>`.
    fn one(&self, method: &str, id: &str, body: &[u8]) -> Result<Response, Rejection> {
        match method {
            "GET" => {
                let display = self.display(id)?;
                let one = std::slice::from_ref(&display);
                self.refresh(one, Duration::from_secs(1), Duration::from_secs(2));
                Ok(Response::json(200, &self.summary(&display)))
            }
            "PUT" => {
                let display = self.store().update(id, parse(body)?)?;
                self.seen().remove(id);
                Ok(Response::json(200, &self.summary(&display)))
            }
            "DELETE" => {
                self.store().remove(id)?;
                self.seen().remove(id);
                Ok(Response::json(200, &json!({ "ok": true })))
            }
            _ => Err(reject(405, "method not allowed")),
        }
    }

    /// Makes the next list ask the displays again, after something was
    /// changed on them; `None` for all of them. The last state stays until
    /// then.
    fn outdated(&self, id: Option<&str>) {
        for (key, seen) in self.seen().iter_mut() {
            if id.is_none_or(|id| id == key) {
                seen.at = None;
            }
        }
    }

    /// Passes a request on to a display, with its token.
    fn proxy(&self, id: &str, req: &Request<'_>, path: &str) -> Result<Response, Rejection> {
        let display = self.display(id)?;
        check_device_path(req.method, path)?;
        if req.method != "GET" {
            self.outdated(Some(id));
        }
        let call = Call {
            method: req.method,
            path,
            body: matches!(req.method, "POST" | "PUT").then_some(req.body),
            if_none_match: req.if_none_match,
        };
        let reply = self
            .client
            .send(&display.host, &display.token, &call)
            .map_err(|e| reject(502, e))?;
        if reply.status == 401 {
            return Err(reply.rejection());
        }
        let route = path.split('?').next().unwrap_or_default();
        let mut body = reply.body;
        if route == "/api/settings" && reply.status == 200 {
            if req.method != "GET"
                && let Some(Value::String(token)) = serde_json::from_slice::<Value>(req.body)
                    .ok()
                    .and_then(|v| v.get("token").cloned())
            {
                self.remember_token(id, &token);
            }
            if let Ok(Value::Object(mut settings)) = serde_json::from_slice(&body) {
                hide_secrets(&mut settings);
                body = Value::Object(settings).to_string().into_bytes();
            }
        }
        let base = reply
            .content_type
            .split(';')
            .next()
            .unwrap_or_default()
            .trim();
        let content_type = if PASSED_TYPES.contains(&base) {
            reply.content_type
        } else {
            "application/octet-stream".to_owned()
        };
        let mut headers = vec![
            ("Cache-Control", "no-store".to_owned()),
            (
                "Content-Security-Policy",
                "default-src 'none'; sandbox".to_owned(),
            ),
        ];
        if let Some(etag) = reply.etag {
            headers.push(("ETag", etag));
        }
        Ok(Response {
            status: reply.status,
            content_type,
            headers,
            body,
        })
    }

    fn discover(&self, body: &[u8]) -> Result<Response, Rejection> {
        let search: discover::Search = parse(body)?;
        let results = discover::search(&self.scanner, self.mdns.as_deref(), &search)?;
        let displays = self.store().displays().to_vec();
        let seen = self.seen().clone();
        let found: Vec<Value> = results
            .found
            .iter()
            .map(|f| {
                let (ip, port) = store::host_and_port(&f.address);
                // Known by its name, its address, or the address it reported.
                let known = displays.iter().find(|d| {
                    let reported = seen
                        .get(&d.id)
                        .and_then(|s| s.state.as_ref())
                        .and_then(|s| s["net"]["ip"].as_str());
                    [&f.host, &f.address].contains(&&d.host)
                        || (reported == Some(ip) && store::host_and_port(&d.host).1 == port)
                });
                json!({
                    "host": f.host,
                    "address": f.address,
                    "name": f.state["hostname"],
                    "version": f.state["version"],
                    "board": f.state["device"]["name"],
                    // Its screen's size and colour, for the outline the web app draws.
                    "device": f.state["device"],
                    "token_required": f.state["token_required"],
                    "known": known.map(|d| &d.id),
                })
            })
            .collect();
        Ok(Response::json(
            200,
            &json!({ "found": found, "asked": results.asked, "mdns": results.mdns_problem }),
        ))
    }
}

/// Keeps a display's answer to `/api/state`.
fn note(seen: &Mutex<HashMap<String, Seen>>, id: &str, answer: Result<Reply, String>) {
    let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
    let entry = seen.entry(id.to_owned()).or_default();
    entry.asking = false;
    entry.at = Some(Instant::now());
    entry.error = match answer {
        Ok(reply) if reply.status == 304 && entry.state.is_some() => None,
        Ok(reply) if reply.ok() => match reply.json().filter(discover::is_display) {
            Some(state) => {
                entry.state = Some(state);
                entry.etag = reply.etag;
                None
            }
            None => Some("this address answers, but not as a Herald display".to_owned()),
        },
        Ok(reply) => Some(reply.error()),
        Err(e) => Some(e),
    };
    drop(seen);
}

/// Removes the settings the browser must not read, and says which of
/// them are set: `"secrets": {"token": true, "mqtt_password": false}`.
fn hide_secrets(settings: &mut Map<String, Value>) {
    let mut set = Map::new();
    for key in SECRETS {
        if let Some(value) = settings.remove(key) {
            set.insert(
                key.to_owned(),
                json!(value.as_str().is_some_and(|s| !s.is_empty())),
            );
        }
    }
    settings.insert("secrets".to_owned(), Value::Object(set));
}

/// The parts of a display's API the hub passes on.
///
/// # Errors
/// Other methods, paths outside `/api/`, and firmware updates, which are
/// too large to pass through.
pub fn check_device_path(method: &str, path: &str) -> Result<(), Rejection> {
    if !matches!(method, "GET" | "PUT" | "POST" | "DELETE") {
        return Err(reject(405, "method not allowed"));
    }
    let route = path.split('?').next().unwrap_or_default();
    let clean = route.starts_with("/api/")
        && !route.contains("..")
        && !route.contains("//")
        && path.bytes().all(|b| b.is_ascii_graphic());
    if !clean {
        return Err(reject(
            400,
            format!("{path:?} is not a path of a display's API"),
        ));
    }
    if route == "/api/ota" {
        return Err(reject(
            400,
            "firmware updates go to the display itself: open its web app",
        ));
    }
    Ok(())
}

/// Compares without an early exit, as the displays do.
fn token_matches(expected: &str, given: Option<&str>) -> bool {
    let Some(given) = given else {
        return false;
    };
    let (a, b) = (expected.as_bytes(), given.as_bytes());
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0));
    }
    diff == 0
}

fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, Rejection> {
    serde_json::from_slice(body).map_err(|e| reject(400, format!("invalid JSON body: {e}")))
}

fn page(req: &Request<'_>) -> Response {
    let etag = PAGE_ETAG.as_str();
    let headers = vec![
        ("ETag", etag.to_owned()),
        ("Cache-Control", "no-cache".to_owned()),
    ];
    if req.if_none_match == Some(etag) {
        return Response {
            status: 304,
            content_type: "text/plain".to_owned(),
            headers,
            body: Vec::new(),
        };
    }
    Response {
        status: 200,
        content_type: "text/html; charset=utf-8".to_owned(),
        headers,
        body: PAGE.as_bytes().to_vec(),
    }
}

/// Handles one request.
pub fn handle(hub: &Hub, req: &Request<'_>) -> Response {
    let path = req.path.split('?').next().unwrap_or_default();
    if req.method == "GET" && (path == "/" || path == "/index.html") {
        return page(req);
    }
    if !path.starts_with("/api/") {
        return Response::error(&reject(404, "not found"));
    }
    if req.method == "GET" && path == "/api/hub" {
        // Free of secrets, so the page can always show it.
        let info = json!({ "version": crate::VERSION, "token_required": !hub.token.is_empty() });
        return Response::json(200, &info);
    }
    if !hub.authorized(req.token) {
        return Response::error(&reject(401, "missing or wrong X-Herald-Hub-Token header"));
    }
    // A page elsewhere can send a form here, but not JSON without asking
    // first, which the hub never allows.
    let json = req.content_type.is_some_and(|t| {
        t.trim()
            .to_ascii_lowercase()
            .starts_with("application/json")
    });
    if matches!(req.method, "POST" | "PUT") && !json {
        return Response::error(&reject(
            415,
            "send JSON, with Content-Type: application/json",
        ));
    }
    if req.body.len() > BODY_MAX {
        return Response::error(&reject(413, "request body too large"));
    }
    route(hub, req, path).unwrap_or_else(|e| Response::error(&e))
}

fn route(hub: &Hub, req: &Request<'_>, path: &str) -> Result<Response, Rejection> {
    const DISPLAYS: &str = "/api/displays/";
    if let Some(rest) = path.strip_prefix(DISPLAYS) {
        let (id, sub) = rest.find('/').map_or((rest, ""), |i| rest.split_at(i));
        if sub.is_empty() {
            return hub.one(req.method, id, req.body);
        }
        if sub.starts_with("/api/") {
            // The display's path, with the query string.
            let device_path = &req.path[DISPLAYS.len() + id.len()..];
            return hub.proxy(id, req, device_path);
        }
        return Err(reject(404, "not found"));
    }
    // Bulk changes: the displays are asked again on the next list.
    let results = |r: Vec<Value>| {
        hub.outdated(None);
        Response::json(200, &json!({ "results": r }))
    };
    match (req.method, path) {
        ("GET", "/api/displays") => Ok(Response::json(200, &hub.list())),
        ("POST", "/api/displays") => hub.add(req.body),
        ("GET", "/api/discover") => Ok(Response::json(
            200,
            &json!({ "mdns": hub.mdns.is_some(), "subnets": discover::local_subnets() }),
        )),
        ("POST", "/api/discover") => hub.discover(req.body),
        ("POST", "/api/bulk/settings") => bulk::settings(hub, &parse(req.body)?).map(results),
        ("POST", "/api/bulk/screen") => bulk::copy_screen(hub, &parse(req.body)?).map(results),
        ("POST", "/api/bulk/request") => bulk::request(hub, &parse(req.body)?).map(results),
        (
            _,
            "/api/displays" | "/api/discover" | "/api/bulk/settings" | "/api/bulk/screen"
            | "/api/bulk/request",
        ) => Err(reject(405, "method not allowed")),
        _ => Err(reject(404, "not found")),
    }
}

/// Serves the hub on `listen` until the process ends.
///
/// # Errors
/// When the address cannot be listened on.
pub fn serve(hub: &Arc<Hub>, listen: &str) -> Result<(), String> {
    let server =
        tiny_http::Server::http(listen).map_err(|e| format!("cannot listen on {listen}: {e}"))?;
    let server = Arc::new(server);
    let workers: Vec<_> = (0..WORKERS)
        .map(|_| {
            let (server, hub) = (Arc::clone(&server), Arc::clone(hub));
            thread::spawn(move || {
                while let Ok(request) = server.recv() {
                    answer(&hub, request);
                }
            })
        })
        .collect();
    for worker in workers {
        let _ = worker.join();
    }
    Ok(())
}

fn answer(hub: &Hub, mut request: tiny_http::Request) {
    let mut body = Vec::new();
    let limit = BODY_MAX as u64 + 1;
    if request
        .as_reader()
        .take(limit)
        .read_to_end(&mut body)
        .is_err()
    {
        return;
    }
    let header = |name: &'static str| {
        request
            .headers()
            .iter()
            .find(|h| h.field.equiv(name))
            .map(|h| h.value.as_str().to_owned())
    };
    let token = header(TOKEN_HEADER);
    let content_type = header("Content-Type");
    let if_none_match = header("If-None-Match");
    let method = request.method().as_str().to_owned();
    let path = request.url().to_owned();
    let response = handle(
        hub,
        &Request {
            method: &method,
            path: &path,
            token: token.as_deref(),
            content_type: content_type.as_deref(),
            if_none_match: if_none_match.as_deref(),
            body: &body,
        },
    );
    let mut reply = tiny_http::Response::from_data(response.body).with_status_code(response.status);
    let headers = [
        ("Content-Type", response.content_type),
        ("X-Content-Type-Options", "nosniff".to_owned()),
        ("Referrer-Policy", "no-referrer".to_owned()),
    ]
    .into_iter()
    .chain(response.headers);
    for (name, value) in headers {
        if let Ok(h) = tiny_http::Header::from_bytes(name, value) {
            reply.add_header(h);
        }
    }
    if let Err(e) = request.respond(reply) {
        eprintln!("could not answer {method} {path}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf};

    use super::*;

    /// A hub with an empty list in a fresh directory, without mDNS.
    struct TestHub {
        hub: Hub,
        dir: PathBuf,
    }

    impl Drop for TestHub {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    fn hub(name: &str, token: &str) -> TestHub {
        let dir = std::env::temp_dir().join(format!("herald-hub-{}-s-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        TestHub {
            hub: Hub::new(store, None, token.to_owned()),
            dir,
        }
    }

    fn send(hub: &Hub, req: &Request<'_>) -> (u16, Value) {
        let r = handle(hub, req);
        (
            r.status,
            serde_json::from_slice(&r.body).unwrap_or(Value::Null),
        )
    }

    fn call(hub: &Hub, method: &str, path: &str, body: &str) -> (u16, Value) {
        send(
            hub,
            &Request {
                method,
                path,
                token: None,
                content_type: Some("application/json"),
                if_none_match: None,
                body: body.as_bytes(),
            },
        )
    }

    /// Pixelated scaling drops whole pixel columns when it shrinks a
    /// picture, and the 1 px card borders with them: the preview only
    /// scales that way where it is enlarged, with the class `crisp`.
    #[test]
    fn the_preview_shrinks_smoothly() {
        let rest = PAGE.replace(".bezel img.crisp{image-rendering:pixelated}", "");
        assert!(
            !rest.contains("pixelated"),
            "pixelated scaling where the picture may shrink"
        );
        assert!(PAGE.contains(r#"classList.toggle("crisp","#));
    }

    /// Behind a proxy that serves the hub under a sub-path
    /// (`https://host/herald-hub/`), the page only reaches the hub when it
    /// asks with relative paths: `/api/displays` would go to the root of the
    /// host. A display's own paths (`/api/view`) stay absolute, as they go
    /// after `api/displays/<id>`.
    #[test]
    fn the_page_asks_the_hub_with_relative_paths() {
        for route in ["/api/hub", "/api/displays", "/api/discover", "/api/bulk/"] {
            for quote in ['"', '\'', '`'] {
                assert!(
                    !PAGE.contains(&format!("{quote}{route}")),
                    "{route} from the root of the host"
                );
            }
        }
        assert!(PAGE.contains(r#"api("GET","api/displays")"#));
    }

    #[test]
    fn the_page_is_cached_by_etag() {
        let t = hub("page", "");
        let get = |tag| {
            handle(
                &t.hub,
                &Request {
                    method: "GET",
                    path: "/",
                    token: None,
                    content_type: None,
                    if_none_match: tag,
                    body: b"",
                },
            )
        };
        let page = get(None);
        assert_eq!(page.status, 200);
        assert!(page.content_type.starts_with("text/html"));
        let etag = page
            .headers
            .iter()
            .find(|(n, _)| *n == "ETag")
            .unwrap()
            .1
            .clone();
        assert_eq!(get(Some(&etag)).status, 304);
        assert_eq!(call(&t.hub, "GET", "/nope", "").0, 404);
        assert_eq!(call(&t.hub, "GET", "/api/nope", "").0, 404);
        assert_eq!(call(&t.hub, "PATCH", "/api/displays", "").0, 405);
    }

    #[test]
    fn the_hub_token_guards_everything_but_the_page_and_its_info() {
        let t = hub("token", "hub-s3cret");
        let (status, info) = call(&t.hub, "GET", "/api/hub", "");
        assert_eq!((status, &info["token_required"]), (200, &json!(true)));
        assert!(!info.to_string().contains("hub-s3cret"));
        assert_eq!(call(&t.hub, "GET", "/api/displays", "").0, 401);
        let with = |token| {
            send(
                &t.hub,
                &Request {
                    method: "GET",
                    path: "/api/displays",
                    token: Some(token),
                    content_type: None,
                    if_none_match: None,
                    body: b"",
                },
            )
            .0
        };
        for wrong in ["", "hub-s3cre", "hub-s3cret!", "HUB-S3CRET"] {
            assert_eq!(with(wrong), 401, "{wrong:?}");
        }
        assert_eq!(with("hub-s3cret"), 200);
    }

    #[test]
    fn changes_must_be_json() {
        let t = hub("json", "");
        let body = r#"{"host":"127.0.0.1:9","force":true}"#;
        for content_type in [
            None,
            Some("text/plain"),
            Some("application/x-www-form-urlencoded"),
        ] {
            let req = Request {
                method: "POST",
                path: "/api/displays",
                token: None,
                content_type,
                if_none_match: None,
                body: body.as_bytes(),
            };
            assert_eq!(send(&t.hub, &req).0, 415, "{content_type:?}");
        }
        let req = Request {
            content_type: Some("Application/JSON; charset=utf-8"),
            method: "POST",
            path: "/api/displays",
            token: None,
            if_none_match: None,
            body: body.as_bytes(),
        };
        assert_eq!(send(&t.hub, &req).0, 201);
        let huge = format!(r#"{{"host":"{}"}}"#, "x".repeat(BODY_MAX));
        assert_eq!(call(&t.hub, "POST", "/api/displays", &huge).0, 413);
    }

    #[test]
    fn displays_are_kept_without_showing_their_tokens() {
        let t = hub("list", "");
        // Nothing listens on port 9: added anyway with force, shown offline.
        let body =
            r#"{"host":"http://127.0.0.1:9/","name":"Hall","token":"dev-s3cret","force":true}"#;
        let (status, added) = call(&t.hub, "POST", "/api/displays", body);
        assert_eq!(status, 201, "{added}");
        assert_eq!(
            (&added["id"], &added["host"], &added["token_set"]),
            (&json!("hall"), &json!("127.0.0.1:9"), &json!(true))
        );
        let (_, list) = call(&t.hub, "GET", "/api/displays", "");
        let hall = &list["displays"][0];
        assert_eq!(hall["online"], false);
        assert!(
            hall["error"].as_str().unwrap().contains("not reachable"),
            "{hall}"
        );
        assert!(
            !list.to_string().contains("dev-s3cret"),
            "no token in {list}"
        );

        let (status, err) = call(&t.hub, "POST", "/api/displays", body);
        assert_eq!(status, 409, "{err}");
        let (status, err) = call(&t.hub, "POST", "/api/displays", r#"{"host":"127.0.0.1:9"}"#);
        assert_eq!(status, 502, "checked first: {err}");

        let (status, renamed) = call(
            &t.hub,
            "PUT",
            "/api/displays/hall",
            r#"{"name":"Hallway","token":""}"#,
        );
        assert_eq!(status, 200);
        assert_eq!(
            (&renamed["name"], &renamed["token_set"]),
            (&json!("Hallway"), &json!(false))
        );
        assert_eq!(
            call(&t.hub, "PUT", "/api/displays/hall", r#"{"colour":1}"#).0,
            400
        );
        assert_eq!(
            call(&t.hub, "GET", "/api/displays/hall/api/state", "").0,
            502
        );
        assert_eq!(call(&t.hub, "GET", "/api/displays/hall/web", "").0, 404);
        assert_eq!(call(&t.hub, "DELETE", "/api/displays/hall", "").0, 200);
        assert_eq!(call(&t.hub, "GET", "/api/displays/hall", "").0, 404);
        assert_eq!(
            call(&t.hub, "GET", "/api/displays/hall/api/state", "").0,
            404
        );
    }

    #[test]
    fn only_a_display_api_is_passed_on() {
        for (method, path) in [
            ("GET", "/api/state"),
            ("PUT", "/api/screens/energy?x=1"),
            ("DELETE", "/api/items/window.kitchen"),
            ("POST", "/api/view"),
        ] {
            assert_eq!(check_device_path(method, path), Ok(()), "{method} {path}");
        }
        for (method, path) in [
            ("PATCH", "/api/settings"),
            ("GET", "/index.html"),
            ("GET", "/api/../index.html"),
            ("GET", "/api//state"),
            ("GET", "/api/items/a b"),
            ("POST", "/api/ota"),
        ] {
            assert!(check_device_path(method, path).is_err(), "{method} {path}");
        }
    }

    #[test]
    fn secrets_are_replaced_by_whether_they_are_set() {
        let mut settings = Map::new();
        settings.insert("theme".to_owned(), json!("dark"));
        settings.insert("token".to_owned(), json!("s3cret"));
        settings.insert("mqtt_password".to_owned(), json!(""));
        hide_secrets(&mut settings);
        assert_eq!(
            Value::Object(settings),
            json!({"theme": "dark", "secrets": {"token": true, "mqtt_password": false}})
        );
    }

    #[test]
    fn bulk_requests_are_checked_before_anything_is_sent() {
        let t = hub("bulk", "");
        let offline = r#"{"host":"127.0.0.1:9","force":true}"#;
        assert_eq!(call(&t.hub, "POST", "/api/displays", offline).0, 201);
        let light = r#""settings":{"theme":"light"}"#;
        for (path, body, status) in [
            (
                "/api/bulk/settings",
                r#"{"targets":"all","settings":{"hostname":"x"}}"#.to_owned(),
                400,
            ),
            (
                "/api/bulk/settings",
                r#"{"targets":"all","settings":{"mqtt_prefix":"x"}}"#.to_owned(),
                400,
            ),
            (
                "/api/bulk/settings",
                r#"{"targets":"all","settings":{}}"#.to_owned(),
                400,
            ),
            (
                "/api/bulk/settings",
                format!(r#"{{"targets":[],{light}}}"#),
                400,
            ),
            (
                "/api/bulk/settings",
                format!(r#"{{"targets":["nope"],{light}}}"#),
                404,
            ),
            (
                "/api/bulk/settings",
                format!(r#"{{"targets":"some",{light}}}"#),
                400,
            ),
            (
                "/api/bulk/request",
                r#"{"targets":"all","method":"PUT","path":"/api/settings","body":{}}"#.to_owned(),
                400,
            ),
            (
                "/api/bulk/request",
                r#"{"targets":"all","method":"GET","path":"/api/settings"}"#.to_owned(),
                400,
            ),
            (
                "/api/bulk/request",
                r#"{"targets":"all","method":"POST","path":"/api/ota"}"#.to_owned(),
                400,
            ),
            (
                "/api/bulk/screen",
                r#"{"targets":"all","source":"nope","name":"x"}"#.to_owned(),
                404,
            ),
        ] {
            let (got, err) = call(&t.hub, "POST", path, &body);
            assert_eq!(got, status, "{body}: {err}");
        }
        let (status, out) = call(
            &t.hub,
            "POST",
            "/api/bulk/settings",
            &format!(r#"{{"targets":"all",{light}}}"#),
        );
        assert_eq!(status, 200, "reported per display");
        assert_eq!(out["results"][0]["ok"], false);
        assert_eq!(out["results"][0]["status"], 502);
    }
}
