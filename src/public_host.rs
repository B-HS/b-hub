//! Tells hosts on the internet from those in the network of this server, which nobody may reach through it.

use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use tokio::net::lookup_host;
use url::Host;

const INTERNAL_NAMES: [&str; 4] = ["localhost", "metadata.google.internal", "metadata.google", "kubernetes.default"];

/// Checks the name or address of a host without looking it up.
pub fn is_public(host: &str) -> bool {
    let host = host.trim().to_lowercase();
    let parsed = host.parse().map_or_else(|_| Host::parse(&host), |address| Ok(Host::Ipv6(address)));
    match parsed {
        Ok(Host::Domain(name)) => !INTERNAL_NAMES.iter().any(|internal| {
            name.strip_suffix(internal)
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        }),
        Ok(Host::Ipv4(address)) => is_public_v4(address),
        Ok(Host::Ipv6(address)) => is_public_v6(address),
        Err(_) => false,
    }
}

fn is_public_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => is_public_v4(address),
        IpAddr::V6(address) => is_public_v6(address),
    }
}

fn is_public_v4(address: Ipv4Addr) -> bool {
    let [first, second, ..] = address.octets();
    let is_shared_by_carriers = first == 100 && (64..128).contains(&second);
    let is_for_benchmarks = first == 198 && matches!(second, 18 | 19);
    let is_reserved = first >= 240;
    !(address.is_loopback()
        || address.is_private()
        || address.is_link_local()
        || address.is_multicast()
        || is_shared_by_carriers
        || is_for_benchmarks
        || is_reserved
        || first == 0)
}

/// Some networks reach IPv4 addresses through IPv6 addresses that end in them.
fn translated(address: Ipv6Addr) -> Option<Ipv4Addr> {
    let [0x64, 0xff9b, 0, 0, 0, 0, ..] = address.segments() else {
        return None;
    };
    let [.., a, b, c, d] = address.octets();
    Some(Ipv4Addr::new(a, b, c, d))
}

fn is_public_v6(address: Ipv6Addr) -> bool {
    !(address.is_loopback()
        || address.is_unspecified()
        || address.is_unicast_link_local()
        || address.is_unique_local()
        || address.is_multicast()
        || address
            .to_ipv4()
            .or_else(|| translated(address))
            .is_some_and(|address| !is_public_v4(address)))
}

/// Looks up names, but refuses those that lead into the network of this server.
/// The connection uses exactly the addresses that were checked.
pub struct PublicResolver;

impl Resolve for PublicResolver {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let addresses: Vec<SocketAddr> = lookup_host((name.as_str(), 0)).await?.collect();
            if !addresses.iter().all(|address| is_public_address(address.ip())) {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the host is not public").into());
            }
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_clients_out_of_the_internal_network() {
        for host in [
            "localhost",
            "db.localhost",
            "metadata.google.internal",
            "127.0.0.1",
            "0x7f.0.0.1",
            "0177.0.0.1",
            "10.1.2.3",
            "100.64.0.1",
            "172.31.0.1",
            "192.168.0.1",
            "169.254.169.254",
            "224.0.0.1",
            "0.0.0.0",
            "198.18.0.1",
            "255.255.255.255",
            "::1",
            "[::1]",
            "::ffff:10.0.0.1",
            "64:ff9b::10.0.0.1",
            "fe80::1",
            "fd00::1",
            "not a host",
            "",
        ] {
            assert!(!is_public(host), "{host}");
        }
        for host in [
            "imap.naver.com",
            "172.32.0.1",
            "8.8.8.8",
            "2606:4700::1111",
            "64:ff9b::8.8.8.8",
            "localhost.example.test",
        ] {
            assert!(is_public(host), "{host}");
        }
    }

    #[tokio::test]
    async fn refuses_names_that_lead_inside() {
        assert!(PublicResolver.resolve("localhost".parse().unwrap()).await.is_err());
    }
}
