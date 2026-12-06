//! The displays the hub knows, kept in `displays.json` in the data
//! directory.

use std::{
    fs,
    io::{self, Write},
    net::Ipv6Addr,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{Rejection, reject};

const FILE: &str = "displays.json";
const NAME_MAX: usize = 48;
const ID_MAX: usize = 32;
/// As on the device.
const TOKEN_MAX: usize = 64;

/// A display as the hub keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Display {
    /// Stable and readable, used in the hub's URLs, e.g. `office`.
    pub id: String,
    pub name: String,
    /// Host name or address, with the port unless it is 80.
    pub host: String,
    /// The display's `X-Herald-Token`; empty when it has none. Never sent
    /// to the browser.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub token: String,
}

/// Changes to a display; `None` keeps the field.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub name: Option<String>,
    pub host: Option<String>,
    pub token: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    displays: Vec<Display>,
}

pub struct Store {
    path: PathBuf,
    displays: Vec<Display>,
}

impl Store {
    /// Reads the list from `dir`, which is created if needed.
    ///
    /// # Errors
    /// When the directory cannot be created or the file is unreadable. A
    /// broken file is not replaced, so no list is lost by accident.
    pub fn open(dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        let path = dir.join(FILE);
        let displays = match fs::read_to_string(&path) {
            Ok(text) => {
                serde_json::from_str::<Saved>(&text)
                    .map_err(|e| format!("{} is not a list of displays: {e}", path.display()))?
                    .displays
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
        };
        Ok(Self { path, displays })
    }

    #[must_use]
    pub fn displays(&self) -> &[Display] {
        &self.displays
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Display> {
        self.displays.iter().find(|d| d.id == id)
    }

    /// Adds a display. `name` may be empty: the host then names it.
    ///
    /// # Errors
    /// An invalid host, name or token, a host that is already in the list,
    /// or a file that cannot be written.
    pub fn add(&mut self, name: &str, host: &str, token: &str) -> Result<Display, Rejection> {
        let host = normalize_host(host).map_err(|e| reject(400, e))?;
        let name = check_name(name, &host)?;
        check_token(token)?;
        self.check_unique(&host, None)?;
        let display = Display {
            id: self.free_id(&slug(&name)),
            name,
            host,
            token: token.to_owned(),
        };
        let mut displays = self.displays.clone();
        displays.push(display.clone());
        self.commit(displays)?;
        Ok(display)
    }

    /// # Errors
    /// An unknown id, invalid values, or a file that cannot be written.
    pub fn update(&mut self, id: &str, change: Change) -> Result<Display, Rejection> {
        let mut display = self.get(id).cloned().ok_or_else(|| not_found(id))?;
        if let Some(host) = change.host {
            display.host = normalize_host(&host).map_err(|e| reject(400, e))?;
            self.check_unique(&display.host, Some(id))?;
        }
        if let Some(name) = change.name {
            display.name = check_name(&name, &display.host)?;
        }
        if let Some(token) = change.token {
            check_token(&token)?;
            display.token = token;
        }
        let displays = self
            .displays
            .iter()
            .map(|d| {
                if d.id == id {
                    display.clone()
                } else {
                    d.clone()
                }
            })
            .collect();
        self.commit(displays)?;
        Ok(display)
    }

    /// # Errors
    /// An unknown id, or a file that cannot be written.
    pub fn remove(&mut self, id: &str) -> Result<(), Rejection> {
        if self.get(id).is_none() {
            return Err(not_found(id));
        }
        let displays = self
            .displays
            .iter()
            .filter(|d| d.id != id)
            .cloned()
            .collect();
        self.commit(displays)
    }

    fn check_unique(&self, host: &str, except: Option<&str>) -> Result<(), Rejection> {
        self.displays
            .iter()
            .find(|d| d.host == host && Some(d.id.as_str()) != except)
            .map_or(Ok(()), |d| {
                Err(reject(
                    409,
                    format!("{host} is already in the list as {}", d.name),
                ))
            })
    }

    /// `base`, or `base-2`, `base-3`, ... if it is taken.
    fn free_id(&self, base: &str) -> String {
        let taken = |id: &str| self.displays.iter().any(|d| d.id == id);
        // One of these is free: there are fewer displays than numbers.
        std::iter::once(base.to_owned())
            .chain((2..=self.displays.len() + 2).map(|n| format!("{base}-{n}")))
            .find(|id| !taken(id))
            .unwrap_or_else(|| base.to_owned())
    }

    /// Writes `displays` and keeps them only if that worked.
    fn commit(&mut self, displays: Vec<Display>) -> Result<(), Rejection> {
        let saved = Saved { displays };
        let text = serde_json::to_string_pretty(&saved)
            .map_err(|e| reject(500, format!("cannot encode the list: {e}")))?;
        write_private(&self.path, &text)
            .map_err(|e| reject(500, format!("cannot write {}: {e}", self.path.display())))?;
        self.displays = saved.displays;
        Ok(())
    }
}

fn not_found(id: &str) -> Rejection {
    reject(404, format!("no display {id:?}"))
}

/// Replaces `path` in one step, readable only by the owner: it holds the
/// displays' tokens.
fn write_private(path: &Path, text: &str) -> io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&tmp)?;
    file.write_all(text.as_bytes())?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, path)
}

fn check_name(name: &str, host: &str) -> Result<String, Rejection> {
    let name = name.trim();
    if name.chars().count() > NAME_MAX {
        return Err(reject(
            400,
            format!("name must be at most {NAME_MAX} characters"),
        ));
    }
    if name.chars().any(char::is_control) {
        return Err(reject(400, "name must be plain text"));
    }
    Ok(if name.is_empty() { host } else { name }.to_owned())
}

fn check_token(token: &str) -> Result<(), Rejection> {
    if token.len() > TOKEN_MAX || !token.chars().all(|c| c.is_ascii_graphic()) {
        return Err(reject(
            400,
            format!("token must be at most {TOKEN_MAX} printable ASCII characters"),
        ));
    }
    Ok(())
}

/// Accepts `herald.local`, `192.168.1.20:8080` or a pasted address such as
/// `http://herald.local/`, and returns `host[:port]`, without port 80.
///
/// # Errors
/// What is wrong with it.
pub fn normalize_host(input: &str) -> Result<String, String> {
    let s = input.trim();
    if s.get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
    {
        return Err("displays speak plain HTTP: leave out https://".to_owned());
    }
    let s = match s.get(..7) {
        Some(p) if p.eq_ignore_ascii_case("http://") => &s[7..],
        _ => s,
    };
    let s = s.split(['/', '?', '#']).next().unwrap_or_default();
    let (name, port) = split_port(s)?;
    let name = name.to_ascii_lowercase();
    let valid = name
        .strip_prefix('[')
        .and_then(|n| n.strip_suffix(']'))
        .map_or_else(
            || {
                !name.is_empty()
                    && name.len() <= 253
                    && !name.starts_with(['.', '-'])
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
            },
            |v6| v6.parse::<Ipv6Addr>().is_ok(),
        );
    if !valid {
        return Err(format!("{input:?} is not a host name or address"));
    }
    Ok(match port {
        None | Some(80) => name,
        Some(port) => format!("{name}:{port}"),
    })
}

/// `name` and its port, if it has one. A bare IPv6 address gets brackets.
fn split_port(s: &str) -> Result<(String, Option<u16>), String> {
    if s.parse::<Ipv6Addr>().is_ok() {
        return Ok((format!("[{s}]"), None));
    }
    let (name, port) = s
        .rfind(':')
        .filter(|&i| !s[i..].contains(']'))
        .map_or((s, None), |i| (&s[..i], Some(&s[i + 1..])));
    let port = port
        .map(|p| match p.parse::<u16>() {
            Ok(0) | Err(_) => Err(format!("{p:?} is not a port")),
            Ok(n) => Ok(n),
        })
        .transpose()?;
    Ok((name.to_owned(), port))
}

/// The name and port of a host as [`normalize_host`] returns it.
#[must_use]
pub fn host_and_port(host: &str) -> (&str, u16) {
    host.rfind(':')
        .filter(|&i| !host[i..].contains(']'))
        .and_then(|i| Some((&host[..i], host[i + 1..].parse().ok()?)))
        .unwrap_or((host, 80))
}

/// A readable id: `Office` gives `office`, `herald-hall.local:8080`
/// `herald-hall`, `192.168.1.20` `192-168-1-20`.
#[must_use]
pub fn slug(name: &str) -> String {
    let name = name.split(':').next().unwrap_or_default();
    let name = name.strip_suffix(".local").unwrap_or(name);
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            if out.len() < ID_MAX {
                out.push(c.to_ascii_lowercase());
            }
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "display".to_owned()
    } else {
        out.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty data directory for one test.
    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("herald-hub-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn hosts_are_normalized() {
        for (input, want) in [
            ("herald.local", "herald.local"),
            ("  Herald-Office.LOCAL ", "herald-office.local"),
            ("http://herald.local/", "herald.local"),
            ("HTTP://192.168.1.20:80/#overview", "192.168.1.20"),
            ("192.168.1.20:8080", "192.168.1.20:8080"),
            ("[fe80::1]:8080", "[fe80::1]:8080"),
            ("fe80::1", "[fe80::1]"),
        ] {
            assert_eq!(normalize_host(input).as_deref(), Ok(want), "{input}");
        }
        for bad in [
            "",
            "https://herald.local",
            "herald.local:0",
            "herald.local:http",
            "her ald",
            "-x",
            "[nope]",
            "user@herald.local",
        ] {
            assert!(normalize_host(bad).is_err(), "{bad:?} is rejected");
        }
        assert_eq!(host_and_port("herald.local"), ("herald.local", 80));
        assert_eq!(host_and_port("10.0.0.2:8080"), ("10.0.0.2", 8080));
        assert_eq!(host_and_port("[fe80::1]"), ("[fe80::1]", 80));
        assert_eq!(host_and_port("[fe80::1]:81"), ("[fe80::1]", 81));
    }

    #[test]
    fn ids_are_readable() {
        assert_eq!(slug("Office"), "office");
        assert_eq!(slug("herald-hall.local:8080"), "herald-hall");
        assert_eq!(slug("192.168.1.20"), "192-168-1-20");
        assert_eq!(slug("Küche oben!"), "k-che-oben");
        assert_eq!(slug("***"), "display");
        assert_eq!(slug(&"x".repeat(80)).len(), ID_MAX);
    }

    #[test]
    fn displays_are_added_changed_and_removed() {
        let dir = dir("crud");
        let mut store = Store::open(&dir).unwrap();
        let office = store
            .add("Office", "http://herald-office.local/", "")
            .unwrap();
        assert_eq!(
            (office.id.as_str(), office.host.as_str()),
            ("office", "herald-office.local")
        );
        let hall = store.add("", "192.168.1.30", "s3cret").unwrap();
        assert_eq!(
            (hall.id.as_str(), hall.name.as_str()),
            ("192-168-1-30", "192.168.1.30")
        );
        let second = store.add("Office", "192.168.1.31", "").unwrap();
        assert_eq!(second.id, "office-2", "ids stay unique");

        let dup = store
            .add("Again", "HERALD-OFFICE.local:80", "")
            .unwrap_err();
        assert_eq!(dup.status, 409, "{}", dup.message);
        assert_eq!(store.add("x", "y", "two words").unwrap_err().status, 400);

        let changed = store
            .update(
                "office",
                Change {
                    name: Some("Desk".into()),
                    token: Some("new".into()),
                    ..Change::default()
                },
            )
            .unwrap();
        assert_eq!(
            (
                changed.name.as_str(),
                changed.token.as_str(),
                changed.id.as_str()
            ),
            ("Desk", "new", "office"),
            "the id stays"
        );
        let taken = Change {
            host: Some("192.168.1.30".into()),
            ..Change::default()
        };
        assert_eq!(store.update("office", taken).unwrap_err().status, 409);
        assert_eq!(
            store.update("nope", Change::default()).unwrap_err().status,
            404
        );

        store.remove("office-2").unwrap();
        assert_eq!(store.remove("office-2").unwrap_err().status, 404);

        let reopened = Store::open(&dir).unwrap();
        assert_eq!(reopened.displays(), store.displays(), "kept in the file");
        assert_eq!(reopened.get("192-168-1-30").unwrap().token, "s3cret");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.join(FILE)).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "only the owner can read the tokens");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_file_is_not_overwritten() {
        let dir = dir("broken");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(FILE), "{not json").unwrap();
        assert!(Store::open(&dir).is_err());
        assert_eq!(fs::read_to_string(dir.join(FILE)).unwrap(), "{not json");
        let _ = fs::remove_dir_all(&dir);
    }
}
