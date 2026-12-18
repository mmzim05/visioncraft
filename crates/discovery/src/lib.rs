//! Finding runtimes on the local network with mDNS (DNS-SD).
//!
//! A runtime calls [`announce`] with its name and API port and keeps the returned [`Announcement`]
//! alive. The studio calls [`browse`] and gets the runtimes that answered. Nothing here reaches
//! beyond the local network, and what a runtime announces is only its name, its address and its
//! port. Signing in is still needed to use it.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};

/// The DNS-SD service type of a runtime.
pub const SERVICE: &str = "_visioncraft._tcp.local.";

/// Why discovery failed.
#[derive(Debug, thiserror::Error)]
pub enum DiscoveryError {
    /// The mDNS service could not start or answer.
    #[error("network discovery: {0}")]
    Mdns(#[from] mdns_sd::Error),
}

/// A runtime that answered.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Found {
    /// The name the runtime announced.
    pub name: String,
    /// The addresses it can be reached at, the IPv4 ones first.
    pub addresses: Vec<String>,
    /// The port of its API.
    pub port: u16,
}

impl Found {
    /// The first address with the port, as a URL start such as `https://192.168.1.5:8443`.
    #[must_use]
    pub fn url(&self) -> Option<String> {
        let address = self.addresses.first()?;
        Some(if address.contains(':') {
            format!("https://[{address}]:{}", self.port)
        } else {
            format!("https://{address}:{}", self.port)
        })
    }
}

/// A runtime's announcement. It stops when this is dropped.
pub struct Announcement {
    daemon: ServiceDaemon,
}

impl Drop for Announcement {
    fn drop(&mut self) {
        // The goodbye packet lets browsers forget the runtime at once.
        let _ = self.daemon.shutdown();
    }
}

/// Announces a runtime named `name` whose API listens on `port`, on every network interface.
///
/// # Errors
///
/// The mDNS service could not start, or the name is not usable.
pub fn announce(name: &str, port: u16) -> Result<Announcement, DiscoveryError> {
    let daemon = ServiceDaemon::new()?;
    let host = format!("{}.local.", name.replace([' ', '.'], "-"));
    let info = ServiceInfo::new(
        SERVICE,
        name,
        &host,
        "",
        port,
        None::<std::collections::HashMap<String, String>>,
    )?
    .enable_addr_auto();
    daemon.register(info)?;
    Ok(Announcement { daemon })
}

/// Looks for runtimes for `wait` and returns the ones that answered, sorted by name.
///
/// # Errors
///
/// The mDNS service could not start.
pub fn browse(wait: Duration) -> Result<Vec<Found>, DiscoveryError> {
    let daemon = ServiceDaemon::new()?;
    let receiver = daemon.browse(SERVICE)?;
    let end = Instant::now() + wait;
    let mut found = BTreeSet::new();
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match receiver.recv_timeout(left) {
            Ok(ServiceEvent::ServiceResolved(service)) => {
                let mut addresses: Vec<String> = service
                    .get_addresses()
                    .iter()
                    .map(ToString::to_string)
                    .collect();
                addresses.sort_by_key(|address| address.contains(':'));
                let name = service
                    .get_fullname()
                    .strip_suffix(&format!(".{SERVICE}"))
                    .unwrap_or_else(|| service.get_fullname())
                    .to_owned();
                found.insert(Found {
                    name,
                    addresses,
                    port: service.get_port(),
                });
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let _ = daemon.shutdown();
    Ok(found.into_iter().collect())
}
