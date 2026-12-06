//! Talking to a display over its HTTP API.

use std::{sync::Arc, time::Duration};

use serde_json::Value;
use ureq::{Agent, http};

use crate::{Rejection, mdns::Mdns, reject, store::Display};

/// The header that carries a display's access token.
pub const TOKEN_HEADER: &str = "X-Herald-Token";
/// Longer replies are cut off; the longest a display sends is the e-paper
/// picture, about 48 KB.
const REPLY_MAX: u64 = 1 << 20;

/// One request to a display.
pub struct Call<'a> {
    pub method: &'a str,
    /// Path on the display, e.g. `/api/settings`.
    pub path: &'a str,
    pub body: Option<&'a [u8]>,
    pub if_none_match: Option<&'a str>,
}

impl<'a> Call<'a> {
    #[must_use]
    pub const fn get(path: &'a str) -> Self {
        Self {
            method: "GET",
            path,
            body: None,
            if_none_match: None,
        }
    }
}

/// A display's answer.
#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub content_type: String,
    pub etag: Option<String>,
    pub body: Vec<u8>,
}

impl Reply {
    #[must_use]
    pub const fn ok(&self) -> bool {
        self.status >= 200 && self.status < 300
    }

    #[must_use]
    pub fn json(&self) -> Option<Value> {
        serde_json::from_slice(&self.body).ok()
    }

    /// Why the display said no: its `{"error": ...}`, else the status.
    #[must_use]
    pub fn error(&self) -> String {
        self.json()
            .and_then(|v| v["error"].as_str().map(str::to_owned))
            .unwrap_or_else(|| format!("the display answered {}", self.status))
    }

    /// The answer as a rejection for the browser. A display's 401 becomes
    /// 403, so it is not taken for the hub asking for its own token.
    #[must_use]
    pub fn rejection(&self) -> Rejection {
        if self.status == 401 {
            return reject(
                403,
                "the display does not accept the token the hub has for it",
            );
        }
        reject(self.status, self.error())
    }
}

#[derive(Clone)]
pub struct Client {
    agent: Agent,
    mdns: Option<Arc<Mdns>>,
}

impl Client {
    /// A client that gives up on a display after `timeout`, and resolves
    /// `.local` names with `mdns` when given.
    #[must_use]
    pub fn new(timeout: Duration, mdns: Option<Arc<Mdns>>) -> Self {
        let agent = Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            // Displays are on the local network, never behind a proxy.
            .proxy(None)
            .timeout_connect(Some(timeout / 2))
            .timeout_global(Some(timeout))
            .user_agent("herald-hub")
            .build()
            .into();
        Self { agent, mdns }
    }

    /// Sends `call` to the display at `host` with `token` (may be empty).
    ///
    /// # Errors
    /// When the display cannot be reached. An answer of any status is `Ok`.
    pub fn send(&self, host: &str, token: &str, call: &Call<'_>) -> Result<Reply, String> {
        let authority = self
            .mdns
            .as_ref()
            .and_then(|m| m.resolve(host))
            .unwrap_or_else(|| host.to_owned());
        let url = format!("http://{authority}{}", call.path);
        let mut request = http::Request::builder().method(call.method).uri(&url);
        if !token.is_empty() {
            request = request.header(TOKEN_HEADER, token);
        }
        if let Some(tag) = call.if_none_match {
            request = request.header("If-None-Match", tag);
        }
        let sent = match call.body {
            Some(body) => request
                .header("Content-Type", "application/json")
                .body(body)
                .map(|r| self.agent.run(r)),
            None => request.body(()).map(|r| self.agent.run(r)),
        };
        let mut response = sent
            .map_err(|e| format!("{url} is not a valid address: {e}"))?
            .map_err(|e| unreachable(host, &e))?;
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        let content_type = header("content-type").unwrap_or_default();
        let etag = header("etag");
        let body = response
            .body_mut()
            .with_config()
            .limit(REPLY_MAX)
            .read_to_vec()
            .map_err(|e| format!("{host} sent a broken reply: {e}"))?;
        Ok(Reply {
            status: response.status().as_u16(),
            content_type,
            etag,
            body,
        })
    }

    /// Reads JSON from a display.
    ///
    /// # Errors
    /// A display that cannot be reached (502) or says no.
    pub fn get_json(&self, display: &Display, path: &str) -> Result<Value, Rejection> {
        self.call_json(display, &Call::get(path))
    }

    /// Sends JSON to a display and returns its answer.
    ///
    /// # Errors
    /// A display that cannot be reached (502) or says no.
    pub fn send_json(
        &self,
        display: &Display,
        method: &str,
        path: &str,
        body: &Value,
    ) -> Result<Value, Rejection> {
        let body = body.to_string();
        self.call_json(
            display,
            &Call {
                method,
                path,
                body: Some(body.as_bytes()),
                if_none_match: None,
            },
        )
    }

    fn call_json(&self, display: &Display, call: &Call<'_>) -> Result<Value, Rejection> {
        let reply = self
            .send(&display.host, &display.token, call)
            .map_err(|e| reject(502, e))?;
        if !reply.ok() {
            return Err(reply.rejection());
        }
        reply
            .json()
            .ok_or_else(|| reject(502, format!("{} did not answer with JSON", display.host)))
    }
}

/// Why `host` could not be asked, in words for the web app.
fn unreachable(host: &str, e: &ureq::Error) -> String {
    if matches!(e, ureq::Error::Timeout(_)) {
        format!("{host} did not answer in time")
    } else if matches!(e, ureq::Error::HostNotFound) {
        format!("{host} was not found on the network")
    } else {
        format!("{host} is not reachable: {e}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(status: u16, body: &str) -> Reply {
        Reply {
            status,
            content_type: "application/json".to_owned(),
            etag: None,
            body: body.as_bytes().to_vec(),
        }
    }

    #[test]
    fn errors_come_from_the_display() {
        let r = reply(400, r#"{"error":"brightness must be 5..=100"}"#);
        assert!(!r.ok());
        assert_eq!(r.rejection(), reject(400, "brightness must be 5..=100"));
        assert_eq!(reply(500, "oops").error(), "the display answered 500");
        assert_eq!(
            reply(401, r#"{"error":"missing token"}"#)
                .rejection()
                .status,
            403,
            "not mistaken for the hub's own token"
        );
    }

    #[test]
    fn an_unreachable_display_is_an_error() {
        // Port 9 (discard) is closed on test machines: refused at once.
        let client = Client::new(Duration::from_secs(2), None);
        let display = Display {
            id: "x".to_owned(),
            name: "x".to_owned(),
            host: "127.0.0.1:9".to_owned(),
            token: String::new(),
        };
        let err = client.get_json(&display, "/api/state").unwrap_err();
        assert_eq!(err.status, 502, "{}", err.message);
        assert!(err.message.contains("127.0.0.1:9"), "{}", err.message);
    }
}
