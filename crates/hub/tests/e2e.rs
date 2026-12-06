//! End-to-end: starts simulators as displays, and the hub, and uses the
//! hub over HTTP the way its web app does.
#![expect(
    clippy::expect_used,
    reason = "test helpers: a failed request should stop the test with a message"
)]

use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use ureq::Agent;

const HUB_TOKEN_HEADER: &str = "X-Herald-Hub-Token";

/// The simulator, built with the same cargo and profile as this test
/// (`HERALD_SIMULATOR` names another binary).
fn simulator_binary() -> &'static Path {
    static BINARY: OnceLock<PathBuf> = OnceLock::new();
    BINARY.get_or_init(|| {
        if let Some(path) = std::env::var_os("HERALD_SIMULATOR") {
            return path.into();
        }
        // Next to the hub: target/<profile>/.
        let dir = Path::new(env!("CARGO_BIN_EXE_herald-hub"))
            .parent()
            .expect("the hub's directory");
        let profile = dir.file_name().and_then(|n| n.to_str()).unwrap_or("debug");
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let mut build = Command::new(cargo);
        build.args(["build", "--quiet", "-p", "simulator", "--target-dir"]);
        build.arg(dir.parent().expect("target"));
        if profile != "debug" {
            build.args(["--profile", profile]);
        }
        let status = build.status().expect("cargo runs");
        assert!(status.success(), "building the simulator failed");
        dir.join(format!("simulator{}", std::env::consts::EXE_SUFFIX))
    })
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .expect("a free port")
        .port()
}

fn agent() -> Agent {
    Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .proxy(None)
        .build()
        .into()
}

/// A simulator or hub process; killed when the test ends, also on failure.
struct Proc {
    child: Child,
    port: u16,
    base: String,
    agent: Agent,
    /// The hub's token, sent with every request to it.
    token: Option<String>,
}

impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Proc {
    fn start(mut command: Command, port: u16, ready: &str) -> Self {
        let child = command
            .stdout(Stdio::null())
            .spawn()
            .expect("the process starts");
        let proc = Self {
            child,
            port,
            base: format!("http://127.0.0.1:{port}"),
            agent: agent(),
            token: None,
        };
        let deadline = Instant::now() + Duration::from_secs(20);
        while proc.agent.get(proc.url(ready)).call().is_err() {
            assert!(Instant::now() < deadline, "{ready} did not come up");
            thread::sleep(Duration::from_millis(50));
        }
        proc
    }

    /// A display.
    fn simulator() -> Self {
        let port = free_port();
        let mut command = Command::new(simulator_binary());
        command.args(["--headless", "--port", &port.to_string()]);
        Self::start(command, port, "/api/state")
    }

    /// The hub, keeping its list in `data`.
    fn hub(data: &Path, token: Option<&str>) -> Self {
        let port = free_port();
        let mut command = Command::new(env!("CARGO_BIN_EXE_herald-hub"));
        command
            .args([
                "--no-mdns",
                "--listen",
                &format!("127.0.0.1:{port}"),
                "--data",
            ])
            .arg(data);
        if let Some(token) = token {
            command.env("HERALD_HUB_TOKEN", token);
        }
        let mut hub = Self::start(command, port, "/api/hub");
        hub.token = token.map(str::to_owned);
        hub
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    /// The display's address as the hub knows it.
    fn host(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    fn get(&self, path: &str) -> (u16, Value) {
        self.request("GET", path, None)
    }

    fn send(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        self.request(method, path, Some(body))
    }

    fn request(&self, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
        let mut request = ureq::http::Request::builder()
            .method(method)
            .uri(self.url(path))
            .header("Content-Type", "application/json");
        if let Some(token) = &self.token {
            request = request.header(HUB_TOKEN_HEADER, token);
        }
        let sent = match body {
            Some(body) => self
                .agent
                .run(request.body(body.to_string()).expect("request")),
            None => self.agent.run(request.body(()).expect("request")),
        };
        let mut r = sent.expect("request answered");
        let text = r.body_mut().read_to_string().unwrap_or_default();
        (
            r.status().as_u16(),
            serde_json::from_str(&text).unwrap_or(Value::Null),
        )
    }
}

/// A data directory for one hub; removed at the end.
struct Data(PathBuf);

impl Data {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("herald-hub-e2e-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Adds `display` to `hub` and returns its id.
fn add(hub: &Proc, display: &Proc, name: &str) -> String {
    let (status, added) = hub.send(
        "POST",
        "/api/displays",
        &json!({ "host": display.host(), "name": name }),
    );
    assert_eq!(status, 201, "{added}");
    added["id"].as_str().expect("an id").to_owned()
}

fn result_for<'a>(results: &'a Value, id: &str) -> &'a Value {
    results["results"]
        .as_array()
        .and_then(|r| r.iter().find(|r| r["id"] == id))
        .unwrap_or_else(|| panic!("no result for {id} in {results}"))
}

#[test]
fn settings_and_views_reach_every_display() {
    let (office, hall) = (Proc::simulator(), Proc::simulator());
    let data = Data::new("settings");
    let hub = Proc::hub(&data.0, None);
    let office_id = add(&hub, &office, "Office");
    let hall_id = add(&hub, &hall, "");
    assert_eq!(office_id, "office");
    assert_eq!(hall_id, "herald", "named after the display's host name");

    let (status, list) = hub.get("/api/displays");
    assert_eq!(status, 200);
    let displays = list["displays"].as_array().expect("a list");
    assert_eq!(displays.len(), 2);
    let version = office.get("/api/state").1["version"].clone();
    for d in displays {
        assert_eq!(d["online"], true, "{d}");
        assert_eq!(d["state"]["version"], version);
    }

    let (status, settings) = hub.get(&format!("/api/displays/{office_id}/api/settings"));
    assert_eq!(status, 200);
    assert_eq!(settings["theme"], "dark");
    assert!(settings.get("token").is_none() && settings.get("mqtt_password").is_none());
    assert_eq!(
        settings["secrets"],
        json!({"token": false, "mqtt_password": false})
    );

    // A setting no firmware has stands for one that only newer (or older)
    // displays know: the others leave it out instead of failing.
    let change = json!({"targets": "all", "settings": {
        "theme": "light", "timezone": "UTC0", "from_the_future": 1,
    }});
    let (status, results) = hub.send("POST", "/api/bulk/settings", &change);
    assert_eq!(status, 200, "{results}");
    for id in [&office_id, &hall_id] {
        let r = result_for(&results, id);
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["applied"], json!(["theme", "timezone"]));
        assert_eq!(r["unsupported"], json!(["from_the_future"]));
    }
    for display in [&office, &hall] {
        let (_, s) = display.get("/api/settings");
        assert_eq!(
            (&s["theme"], &s["timezone"]),
            (&json!("light"), &json!("UTC0"))
        );
    }
    let (_, again) = hub.send("POST", "/api/bulk/settings", &change);
    assert_eq!(
        result_for(&again, &office_id)["unchanged"],
        json!(["theme", "timezone"])
    );

    let bad = json!({"targets": [office_id], "settings": {"brightness": 1}});
    let (status, results) = hub.send("POST", "/api/bulk/settings", &bad);
    assert_eq!(status, 200);
    let r = result_for(&results, &office_id);
    assert_eq!((&r["ok"], &r["status"]), (&json!(false), &json!(400)));
    assert!(
        r["error"].as_str().expect("why").contains("brightness"),
        "{r}"
    );

    // The list shows what changed at once, though it was asked just before.
    let views = |hub: &Proc| {
        let (_, list) = hub.get("/api/displays");
        list["displays"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|d| d["state"]["view"].as_str().unwrap_or_default().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(views(&hub), ["home", "home"]);

    let show = json!({"targets": "all", "method": "POST", "path": "/api/view",
        "body": {"view": "forecast"}});
    let (status, results) = hub.send("POST", "/api/bulk/request", &show);
    assert_eq!(status, 200, "{results}");
    assert_eq!(office.get("/api/state").1["view"], "forecast");
    assert_eq!(hall.get("/api/state").1["view"], "forecast");
    assert_eq!(views(&hub), ["forecast", "forecast"]);

    let path = format!("/api/displays/{hall_id}/api/view");
    let (status, shown) = hub.send("POST", &path, &json!({"view": "calendar"}));
    assert_eq!((status, &shown["view"]), (200, &json!("calendar")));
    assert_eq!(hall.get("/api/state").1["view"], "calendar");
    assert_eq!(office.get("/api/state").1["view"], "forecast");
    assert_eq!(views(&hub), ["forecast", "calendar"]);

    // State polls through the hub keep the display's ETag.
    let path = format!("/api/displays/{hall_id}/api/state");
    let first = hub.agent.get(hub.url(&path)).call().expect("answered");
    let etag = first.headers().get("etag").expect("an ETag").clone();
    let again = hub
        .agent
        .get(hub.url(&path))
        .header("If-None-Match", etag)
        .call()
        .expect("answered");
    assert_eq!(again.status(), 304);
}

#[test]
fn screens_are_copied_with_their_icons() {
    let (from, to, has_icon) = (Proc::simulator(), Proc::simulator(), Proc::simulator());
    let smile = json!({"w": 8, "h": 8, "bits": "3C42A581A599423C"});
    assert_eq!(from.send("PUT", "/api/icons/smile", &smile).0, 200);
    let other = json!({"w": 8, "h": 8, "bits": "FF818181818181FF"});
    assert_eq!(has_icon.send("PUT", "/api/icons/smile", &other).0, 200);
    let mood = json!({"title": "Mood", "widgets": [
        {"type": "icon", "icon": "smile", "label": "Mood"},
        {"type": "value", "label": "Outside", "value": "{outside}"},
    ]});
    assert_eq!(from.send("PUT", "/api/screens/mood", &mood).0, 200);

    let data = Data::new("screens");
    let hub = Proc::hub(&data.0, None);
    let (from_id, to_id, has_id) = (
        add(&hub, &from, "From"),
        add(&hub, &to, "To"),
        add(&hub, &has_icon, "Has"),
    );
    let copy = json!({"targets": "all", "source": from_id, "name": "mood"});
    let (status, results) = hub.send("POST", "/api/bulk/screen", &copy);
    assert_eq!(status, 200, "{results}");
    assert_eq!(
        results["results"].as_array().map(Vec::len),
        Some(2),
        "not copied onto itself"
    );
    let r = result_for(&results, &to_id);
    assert_eq!(
        (&r["ok"], &r["icons"], &r["kept_icons"]),
        (&json!(true), &json!(["smile"]), &json!([])),
        "{r}"
    );
    let r = result_for(&results, &has_id);
    assert_eq!(
        (&r["icons"], &r["kept_icons"]),
        (&json!([]), &json!(["smile"])),
        "its own icon of the same name stays, and the result says so: {r}"
    );

    let (_, screens) = to.get("/api/screens");
    assert_eq!(screens["mood"], mood, "the screen as it was sent");
    assert_eq!(to.get("/api/icons").1["smile"]["bits"], smile["bits"]);
    assert_eq!(has_icon.get("/api/icons").1["smile"]["bits"], other["bits"]);
    assert!(
        to.get("/api/state").1["views"]
            .as_array()
            .expect("views")
            .iter()
            .any(|v| v["name"] == "mood"),
        "shown on the display"
    );

    let missing = json!({"targets": "all", "source": from_id, "name": "nope"});
    assert_eq!(hub.send("POST", "/api/bulk/screen", &missing).0, 404);
    let remove = json!({"targets": [to_id], "method": "DELETE", "path": "/api/screens/mood"});
    assert_eq!(hub.send("POST", "/api/bulk/request", &remove).0, 200);
    assert!(to.get("/api/screens").1.get("mood").is_none());
}

#[test]
fn tokens_stay_on_the_server() {
    let display = Proc::simulator();
    let data = Data::new("tokens");
    let hub = Proc::hub(&data.0, None);
    let id = add(&hub, &display, "Desk");

    // Setting the display's token through the hub: the hub keeps it.
    let path = format!("/api/displays/{id}/api/settings");
    let (status, saved) = hub.send("PUT", &path, &json!({"token": "dev-s3cret"}));
    assert_eq!(status, 200, "{saved}");
    assert!(!saved.to_string().contains("dev-s3cret"), "{saved}");
    assert_eq!(saved["secrets"]["token"], true);
    assert_eq!(
        display.get("/api/settings").0,
        401,
        "the display wants it now"
    );
    assert_eq!(hub.get(&path).0, 200, "and the hub has it");
    // Nor through a request to many displays, whose replies are passed on as
    // they are.
    for settings in ["/api/settings", "/api/settings?all=1"] {
        let read = json!({"targets": "all", "method": "GET", "path": settings});
        let (status, answer) = hub.send("POST", "/api/bulk/request", &read);
        assert!(!answer.to_string().contains("dev-s3cret"), "{answer}");
        assert_eq!(status, 400, "{settings}: {answer}");
    }
    let (_, list) = hub.get("/api/displays");
    assert!(!list.to_string().contains("dev-s3cret"), "{list}");
    assert_eq!(list["displays"][0]["token_set"], true);
    let file = fs::read_to_string(data.0.join("displays.json")).expect("the list file");
    assert!(file.contains("dev-s3cret"), "kept on the server");

    // A restarted hub still knows the display and its token.
    drop(hub);
    let hub = Proc::hub(&data.0, None);
    assert_eq!(hub.get(&path).0, 200);

    // A wrong token is the display saying no, not the hub asking for its own.
    let wrong = json!({"token": "wrong"});
    assert_eq!(
        hub.send("PUT", &format!("/api/displays/{id}"), &wrong).0,
        200
    );
    assert_eq!(hub.get(&path).0, 403);

    assert_eq!(
        hub.send("DELETE", &format!("/api/displays/{id}"), &json!({}))
            .0,
        200
    );
    let host = display.host();
    for (token, status) in [("", 422), ("wrong", 422), ("dev-s3cret", 201)] {
        let body = json!({"host": host, "token": token});
        let (got, answer) = hub.send("POST", "/api/displays", &body);
        assert_eq!(got, status, "token {token:?}: {answer}");
    }
}

#[test]
fn displays_are_found_by_scanning() {
    let display = Proc::simulator();
    let data = Data::new("scan");
    let hub = Proc::hub(&data.0, None);
    let (status, info) = hub.get("/api/discover");
    assert_eq!((status, &info["mdns"]), (200, &json!(false)));
    assert!(info["subnets"].is_array());

    let search =
        json!({"mdns": false, "scan": true, "subnet": "127.0.0.1/32", "port": display.port});
    let (status, results) = hub.send("POST", "/api/discover", &search);
    assert_eq!(status, 200, "{results}");
    assert_eq!(results["asked"], 1);
    let found = &results["found"][0];
    assert_eq!(found["host"], display.host());
    assert_eq!(found["name"], "herald");
    assert_eq!(found["board"], "freenove-35");
    assert_eq!(found["known"], Value::Null);

    let id = add(&hub, &display, "");
    let (_, results) = hub.send("POST", "/api/discover", &search);
    assert_eq!(results["found"][0]["known"], id);

    let too_big = json!({"mdns": false, "scan": true, "subnet": "10.0.0.0/8"});
    assert_eq!(hub.send("POST", "/api/discover", &too_big).0, 400);
}

#[test]
fn the_hub_token_guards_the_api() {
    let data = Data::new("hub-token");
    let mut hub = Proc::hub(&data.0, Some("hub-s3cret"));
    let mut page = hub.agent.get(hub.url("/")).call().expect("answered");
    assert_eq!(page.status(), 200);
    let html = page.body_mut().read_to_string().expect("the page");
    assert!(html.contains("<title>"), "the page needs no token");
    assert_eq!(hub.get("/api/hub").1["token_required"], true);
    assert_eq!(hub.get("/api/displays").0, 200);

    // A form on another page cannot send JSON, so it gets nowhere.
    let form = hub
        .agent
        .post(hub.url("/api/displays"))
        .header(HUB_TOKEN_HEADER, "hub-s3cret")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send("host=127.0.0.1")
        .expect("answered");
    assert_eq!(form.status(), 415);

    hub.token = None;
    assert_eq!(hub.get("/api/displays").0, 401);
    hub.token = Some("wrong".to_owned());
    assert_eq!(hub.get("/api/displays").0, 401);
}
