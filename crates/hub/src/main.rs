//! Herald hub: one web app for several Herald displays. It keeps the list
//! of displays and their tokens on the server, finds displays on the
//! network, and talks to each over its HTTP API, also to many at once.
//!
//! ```text
//! herald-hub                                   # http://0.0.0.0:8090, data in ./data
//! herald-hub --listen 127.0.0.1:9000 --data /var/lib/herald-hub --no-mdns
//! ```
//!
//! `HERALD_HUB_LISTEN`, `HERALD_HUB_DATA` and `HERALD_HUB_MDNS=off` do the
//! same as the options. `HERALD_HUB_TOKEN` sets a token that the hub's own
//! API then requires (an environment variable, so it does not show up in
//! the process list).

mod bulk;
mod device;
mod discover;
mod mdns;
mod server;
mod store;

use std::{path::PathBuf, process::ExitCode, sync::Arc};

/// The version this build reports: `0.2.0` for a release, otherwise a
/// pre-release naming the commit (`0.2.0-dev+g1a2b3c4`). See the `version`
/// crate.
pub const VERSION: &str = env!("HERALD_BUILD_VERSION");

const USAGE: &str = "usage: herald-hub [--listen ADDR:PORT] [--data DIR] [--no-mdns]";

/// Why a request was not carried out. `status` follows HTTP conventions.
#[derive(Debug, PartialEq, Eq)]
pub struct Rejection {
    pub status: u16,
    pub message: String,
}

pub fn reject(status: u16, message: impl Into<String>) -> Rejection {
    Rejection {
        status,
        message: message.into(),
    }
}

struct Args {
    listen: String,
    data: PathBuf,
    mdns: bool,
}

fn parse_args() -> Result<Args, String> {
    let env = |key: &str| std::env::var(key).ok().filter(|v| !v.trim().is_empty());
    let mut args = Args {
        listen: env("HERALD_HUB_LISTEN").unwrap_or_else(|| "0.0.0.0:8090".to_owned()),
        data: env("HERALD_HUB_DATA").map_or_else(|| PathBuf::from("data"), PathBuf::from),
        mdns: env("HERALD_HUB_MDNS").is_none_or(|v| v != "off"),
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--listen" => args.listen = it.next().ok_or("--listen needs ADDR:PORT")?,
            "--data" => args.data = it.next().ok_or("--data needs a directory")?.into(),
            "--no-mdns" => args.mdns = false,
            "-h" | "--help" => return Err(String::new()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(args)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(args) => args,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("{e}");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let store = match store::Store::open(&args.data) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let mdns = if args.mdns {
        mdns::Mdns::start()
            .inspect_err(|e| eprintln!("{e}; .local names and discovery over mDNS are off"))
            .ok()
    } else {
        None
    };
    let token = std::env::var("HERALD_HUB_TOKEN").unwrap_or_default();
    println!(
        "Herald hub {VERSION} on http://{}, {} display(s) in {}{}",
        args.listen,
        store.displays().len(),
        args.data.display(),
        if token.is_empty() {
            ""
        } else {
            ", token required"
        }
    );
    let hub = Arc::new(server::Hub::new(store, mdns, token));
    if let Err(e) = server::serve(&hub, &args.listen) {
        eprintln!("{e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
