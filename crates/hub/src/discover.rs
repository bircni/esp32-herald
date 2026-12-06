//! Finding displays: over mDNS, and by asking every address of a subnet
//! for `/api/state`, for networks where multicast does not get through.

use std::{
    net::{IpAddr, Ipv4Addr},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use serde::Deserialize;
use serde_json::Value;

use crate::{
    Rejection,
    device::{Call, Client},
    mdns::{Mdns, authority},
    reject,
};

/// Largest subnet scanned, a /22.
const SCAN_MAX: usize = 1024;
/// Addresses asked at the same time.
const WORKERS: usize = 64;
const MDNS_WAIT: Duration = Duration::from_secs(3);

/// What to search, as the web app sends it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Search {
    #[serde(default = "yes")]
    pub mdns: bool,
    #[serde(default)]
    pub scan: bool,
    /// `a.b.c.d/n`; empty scans the hub's own networks.
    #[serde(default)]
    pub subnet: String,
    #[serde(default = "http_port")]
    pub port: u16,
}

const fn yes() -> bool {
    true
}

const fn http_port() -> u16 {
    80
}

/// A display that answered.
#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    /// How to reach it: its `.local` name if it announced one, else the
    /// address.
    pub host: String,
    /// The address it answered on.
    pub address: String,
    pub state: Value,
}

/// What a search turned up.
#[derive(Debug, Default)]
pub struct Results {
    pub found: Vec<Found>,
    /// Addresses asked, from mDNS and the scan.
    pub asked: usize,
    /// Why mDNS was not used, if it was not.
    pub mdns_problem: Option<String>,
}

/// Searches as `search` says; `client` should give up quickly.
///
/// # Errors
/// An invalid or too large subnet.
pub fn search(client: &Client, mdns: Option<&Mdns>, search: &Search) -> Result<Results, Rejection> {
    // (host, address) pairs to ask, mDNS first so their names win.
    let mut candidates: Vec<(String, String)> = Vec::new();
    let mut scan = Vec::new();
    if search.scan {
        let subnets = if search.subnet.trim().is_empty() {
            local_subnets()
        } else {
            vec![search.subnet.trim().to_owned()]
        };
        if subnets.is_empty() {
            return Err(reject(400, "the hub has no network to scan; name a subnet"));
        }
        for subnet in &subnets {
            scan.extend(subnet_hosts(subnet).map_err(|e| reject(400, e))?);
        }
        if scan.len() > SCAN_MAX {
            return Err(reject(400, format!("at most {SCAN_MAX} addresses at once")));
        }
    }
    let mut results = Results::default();
    if search.mdns {
        match mdns {
            Some(mdns) => {
                for s in mdns.browse(MDNS_WAIT) {
                    let host = if s.port == 80 {
                        s.hostname
                    } else {
                        format!("{}:{}", s.hostname, s.port)
                    };
                    candidates.push((host, authority(s.ip, s.port)));
                }
            }
            None => results.mdns_problem = Some("mDNS is switched off or unavailable".to_owned()),
        }
    }
    for ip in scan {
        let address = authority(IpAddr::V4(ip), search.port);
        candidates.push((address.clone(), address));
    }
    let mut seen = std::collections::HashSet::new();
    candidates.retain(|(_, address)| seen.insert(address.clone()));
    results.asked = candidates.len();
    results.found = probe(client, &candidates);
    Ok(results)
}

/// Asks every candidate for `/api/state`, [`WORKERS`] at a time, and keeps
/// the displays, in the order given.
fn probe(client: &Client, candidates: &[(String, String)]) -> Vec<Found> {
    let next = AtomicUsize::new(0);
    let found = Mutex::new(Vec::new());
    thread::scope(|s| {
        for _ in 0..WORKERS.min(candidates.len()) {
            s.spawn(|| {
                while let Some((host, address)) =
                    candidates.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let Ok(reply) = client.send(address, "", &Call::get("/api/state")) else {
                        continue;
                    };
                    if let Some(state) = reply.json().filter(|s| reply.ok() && is_display(s)) {
                        let mut found = found.lock().unwrap_or_else(PoisonError::into_inner);
                        found.push(Found {
                            host: host.clone(),
                            address: address.clone(),
                            state,
                        });
                    }
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap_or_else(PoisonError::into_inner);
    found.sort_by_key(|f| candidates.iter().position(|(_, a)| *a == f.address));
    found
}

/// Whether a `/api/state` reply comes from a Herald display.
#[must_use]
pub fn is_display(state: &Value) -> bool {
    state["version"].is_string() && state["hostname"].is_string() && state["views"].is_array()
}

/// The addresses of `a.b.c.d/n` worth asking: all but the network and
/// broadcast addresses.
///
/// # Errors
/// When it is no IPv4 subnet, or larger than a /22.
pub fn subnet_hosts(subnet: &str) -> Result<Vec<Ipv4Addr>, String> {
    let (ip, bits) = subnet.split_once('/').unwrap_or((subnet, "32"));
    let ip: Ipv4Addr = ip
        .trim()
        .parse()
        .map_err(|_| format!("{subnet:?} is not an IPv4 subnet like 192.168.1.0/24"))?;
    let bits: u32 = match bits.trim().parse() {
        Ok(b) if b <= 32 => b,
        _ => return Err(format!("{subnet:?}: the prefix length must be 0..=32")),
    };
    let size = 1u64 << (32 - bits);
    if size > SCAN_MAX as u64 {
        return Err(format!(
            "{subnet} has {size} addresses; scan at most a /22 at a time"
        ));
    }
    let mask = u32::MAX.checked_shl(32 - bits).unwrap_or(0);
    let network = u32::from(ip) & mask;
    let all = (0..size as u32).map(|i| Ipv4Addr::from(network + i));
    Ok(if bits >= 31 {
        all.collect()
    } else {
        all.skip(1).take(size as usize - 2).collect()
    })
}

/// The hub's own IPv4 networks, each at most a /24 around its address, as
/// a default for the scan.
#[must_use]
pub fn local_subnets() -> Vec<String> {
    let Ok(interfaces) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    let mut subnets: Vec<String> = interfaces
        .iter()
        .filter_map(|i| match &i.addr {
            if_addrs::IfAddr::V4(v4) if !v4.ip.is_loopback() && !v4.ip.is_link_local() => {
                let bits = v4.prefixlen.max(24);
                let mask = u32::MAX.checked_shl(32 - u32::from(bits)).unwrap_or(0);
                Some(format!(
                    "{}/{bits}",
                    Ipv4Addr::from(u32::from(v4.ip) & mask)
                ))
            }
            if_addrs::IfAddr::V4(_) | if_addrs::IfAddr::V6(_) => None,
        })
        .collect();
    subnets.sort();
    subnets.dedup();
    subnets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subnets_list_their_hosts() {
        let hosts = subnet_hosts("192.168.1.77/24").unwrap();
        assert_eq!(hosts.len(), 254);
        assert_eq!(hosts.first(), Some(&Ipv4Addr::new(192, 168, 1, 1)));
        assert_eq!(hosts.last(), Some(&Ipv4Addr::new(192, 168, 1, 254)));
        assert_eq!(
            subnet_hosts("10.0.0.5").unwrap(),
            [Ipv4Addr::new(10, 0, 0, 5)]
        );
        assert_eq!(subnet_hosts("10.0.0.4/31").unwrap().len(), 2);
        assert_eq!(subnet_hosts("10.0.0.0/22").unwrap().len(), 1022);
        for bad in [
            "10.0.0.0/16",
            "10.0.0.0/33",
            "fe80::/64",
            "herald.local",
            "10.0.0/24",
        ] {
            assert!(subnet_hosts(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn displays_are_told_apart_from_other_web_servers() {
        let state = serde_json::json!({
            "version": "0.2.0", "hostname": "herald", "views": [{"name": "home"}],
            "data_prefix": "home/data", "something_new": true,
        });
        assert!(is_display(&state), "new fields do not matter");
        assert!(!is_display(
            &serde_json::json!({"version": "1.0", "status": "ok"})
        ));
        assert!(!is_display(&Value::Null));
    }

    #[test]
    fn own_subnets_are_small_enough_to_scan() {
        for subnet in local_subnets() {
            assert!(subnet_hosts(&subnet).is_ok(), "{subnet}");
        }
    }

    #[test]
    fn nothing_found_where_nothing_answers() {
        let client = Client::new(Duration::from_millis(500), None);
        let search = Search {
            mdns: false,
            scan: true,
            subnet: "127.0.0.1/32".to_owned(),
            port: 9,
        };
        let results = super::search(&client, None, &search).unwrap();
        assert_eq!((results.asked, results.found.len()), (1, 0));
        let too_big = Search {
            subnet: "10.0.0.0/8".to_owned(),
            ..search
        };
        assert_eq!(
            super::search(&client, None, &too_big).unwrap_err().status,
            400
        );
    }
}
