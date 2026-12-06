//! mDNS: finds displays on the network and resolves their
//! `<hostname>.local` names, which the system resolver in a container
//! usually cannot.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use mdns_sd::{HostnameResolutionEvent, ServiceDaemon, ServiceEvent};

/// What displays announce today (`_http._tcp`, named after the host), and
/// a type of their own in case they announce one later.
pub const SERVICE_TYPES: [&str; 2] = ["_http._tcp.local.", "_herald._tcp.local."];
/// How long a resolved address is used before asking again.
const KEEP: Duration = Duration::from_secs(120);
/// How long a name nobody answered for is not asked about again.
const KEEP_MISS: Duration = Duration::from_secs(30);
const RESOLVE_WAIT: Duration = Duration::from_millis(1500);

/// A service found on the network: a candidate, not yet known to be a
/// display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    /// The announced host name, e.g. `herald-office.local`.
    pub hostname: String,
    pub ip: IpAddr,
    pub port: u16,
}

pub struct Mdns {
    daemon: ServiceDaemon,
    /// `<name>.local` to its address (`None`: nobody answered), and when
    /// that was learnt.
    cache: Mutex<HashMap<String, (Option<IpAddr>, Instant)>>,
    /// Held while browsing: the daemon keeps one listener per service type,
    /// so a second search at the same time would take the first one's
    /// answers, and the first one's stop would end the second.
    browsing: Mutex<()>,
}

impl Mdns {
    /// # Errors
    /// When no multicast socket can be opened.
    pub fn start() -> Result<Self, String> {
        let daemon = ServiceDaemon::new().map_err(|e| format!("mDNS unavailable: {e}"))?;
        Ok(Self {
            daemon,
            cache: Mutex::new(HashMap::new()),
            browsing: Mutex::new(()),
        })
    }

    /// The address to connect to for `host` (`name.local` or
    /// `name.local:port`): the IP and port, or `None` when `host` is no
    /// `.local` name or nobody answers.
    pub fn resolve(&self, host: &str) -> Option<String> {
        let (name, port) = crate::store::host_and_port(host);
        let name = name.to_ascii_lowercase();
        if name.strip_suffix(".local").is_none_or(str::is_empty) {
            return None;
        }
        let ip = self.address(&name)?;
        Some(authority(ip, port))
    }

    /// The address of `name`, from the cache while that is recent enough.
    fn address(&self, name: &str) -> Option<IpAddr> {
        let known = self
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(name)
            .copied();
        if let Some((ip, at)) = known
            && at.elapsed() < if ip.is_some() { KEEP } else { KEEP_MISS }
        {
            return ip;
        }
        self.lookup(name)
    }

    fn remember(&self, name: &str, ip: Option<IpAddr>) {
        self.cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name.to_ascii_lowercase(), (ip, Instant::now()));
    }

    fn lookup(&self, name: &str) -> Option<IpAddr> {
        let fqdn = format!("{name}.");
        let wait = RESOLVE_WAIT.as_millis() as u64;
        let events = self.daemon.resolve_hostname(&fqdn, Some(wait)).ok()?;
        let deadline = Instant::now() + RESOLVE_WAIT;
        let mut found = None;
        while let Ok(event) = events.recv_deadline(deadline) {
            if let HostnameResolutionEvent::AddressesFound(_, addrs) = &event {
                found = best(addrs.iter().map(mdns_sd::ScopedIp::to_ip_addr));
            }
            let over = matches!(
                event,
                HostnameResolutionEvent::SearchTimeout(_)
                    | HostnameResolutionEvent::SearchStopped(_)
            );
            if found.is_some() || over {
                break;
            }
        }
        let _ = self.daemon.stop_resolve_hostname(&fqdn);
        self.remember(name, found);
        found
    }

    /// Everything that answers for [`SERVICE_TYPES`] within `wait`. A search
    /// started meanwhile waits for this one.
    pub fn browse(&self, wait: Duration) -> Vec<Service> {
        let _one_at_a_time = self.browsing.lock().unwrap_or_else(PoisonError::into_inner);
        let receivers: Vec<_> = SERVICE_TYPES
            .iter()
            .filter_map(|ty| self.daemon.browse(ty).ok())
            .collect();
        let deadline = Instant::now() + wait;
        let mut found: Vec<Service> = Vec::new();
        while Instant::now() < deadline {
            for events in &receivers {
                while let Ok(event) = events.try_recv() {
                    if let ServiceEvent::ServiceResolved(info) = event {
                        let hostname = info.host.trim_end_matches('.').to_ascii_lowercase();
                        let ip = best(info.addresses.iter().map(mdns_sd::ScopedIp::to_ip_addr));
                        if let Some(ip) = ip {
                            self.remember(&hostname, Some(ip));
                            let service = Service {
                                hostname,
                                ip,
                                port: info.port,
                            };
                            if !found.contains(&service) {
                                found.push(service);
                            }
                        }
                    }
                }
            }
            thread::sleep(Duration::from_millis(50));
        }
        for ty in SERVICE_TYPES {
            let _ = self.daemon.stop_browse(ty);
        }
        found
    }
}

/// IPv4 first: the displays have no IPv6.
fn best(addrs: impl Iterator<Item = IpAddr>) -> Option<IpAddr> {
    let mut addrs: Vec<IpAddr> = addrs.collect();
    addrs.sort_by_key(|ip| (!ip.is_ipv4(), *ip));
    addrs.into_iter().next()
}

/// `ip:port` as in a URL, without port 80.
#[must_use]
pub fn authority(ip: IpAddr, port: u16) -> String {
    match (ip, port) {
        (IpAddr::V4(v4), 80) => v4.to_string(),
        (IpAddr::V6(v6), 80) => format!("[{v6}]"),
        (IpAddr::V4(v4), port) => format!("{v4}:{port}"),
        (IpAddr::V6(v6), port) => format!("[{v6}]:{port}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_prefer_ipv4() {
        let v6: IpAddr = "fe80::1".parse().unwrap();
        let v4: IpAddr = "192.168.1.20".parse().unwrap();
        assert_eq!(best([v6, v4].into_iter()), Some(v4));
        assert_eq!(best([v6].into_iter()), Some(v6));
        assert_eq!(best(std::iter::empty()), None);
    }

    #[test]
    fn authorities_leave_out_port_80() {
        let v4: IpAddr = "192.168.1.20".parse().unwrap();
        let v6: IpAddr = "fe80::1".parse().unwrap();
        assert_eq!(authority(v4, 80), "192.168.1.20");
        assert_eq!(authority(v4, 8080), "192.168.1.20:8080");
        assert_eq!(authority(v6, 80), "[fe80::1]");
        assert_eq!(authority(v6, 81), "[fe80::1]:81");
    }
}
