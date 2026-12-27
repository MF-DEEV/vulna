//! The addresses another device on the network can reach this computer at.

use std::net::{IpAddr, SocketAddr};

/// Network interfaces of containers and virtual machines: no phone is there.
const VIRTUAL: [&str; 8] = [
    "docker", "br-", "veth", "virbr", "vmnet", "vboxnet", "podman", "cni",
];

/// Where a listener bound to `addr` can be reached from the local network, as
/// URLs, the likeliest first. Empty when it listens on this computer only.
/// Read anew each time, since a laptop changes networks.
#[must_use]
pub fn lan_urls(addr: SocketAddr) -> Vec<String> {
    let ip = addr.ip();
    if ip.is_loopback() {
        return Vec::new();
    }
    if !ip.is_unspecified() {
        return vec![format!("http://{addr}")];
    }
    let found = if_addrs::get_if_addrs().unwrap_or_default();
    pick(found.into_iter().map(|i| {
        let ip = i.ip();
        (i.name, ip)
    }))
    .into_iter()
    .map(|ip| format!("http://{}", SocketAddr::new(ip, addr.port())))
    .collect()
}

/// The IPv4 addresses worth showing: home and office networks before the rest,
/// such as a VPN's, otherwise in the system's order.
fn pick(interfaces: impl Iterator<Item = (String, IpAddr)>) -> Vec<IpAddr> {
    let mut picked: Vec<IpAddr> = Vec::new();
    for (name, ip) in interfaces {
        let IpAddr::V4(v4) = ip else { continue };
        let usable = !v4.is_loopback() && !v4.is_link_local() && !v4.is_unspecified();
        if usable && !VIRTUAL.iter().any(|v| name.starts_with(v)) && !picked.contains(&ip) {
            picked.push(ip);
        }
    }
    picked.sort_by_key(|ip| match ip {
        IpAddr::V4(v4) => !v4.is_private(),
        IpAddr::V6(_) => true,
    });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picked(interfaces: &[(&str, &str)]) -> Vec<String> {
        let parsed = interfaces
            .iter()
            .map(|(name, ip)| ((*name).to_owned(), ip.parse().unwrap()));
        pick(parsed).iter().map(ToString::to_string).collect()
    }

    #[test]
    fn keeps_the_addresses_a_phone_can_reach() {
        assert_eq!(
            picked(&[
                ("lo", "127.0.0.1"),
                ("docker0", "172.17.0.1"),
                ("tailscale0", "100.101.102.103"),
                ("en0", "169.254.10.1"),
                ("en0", "fe80::1"),
                ("wlan0", "192.168.1.20"),
                ("eth0", "10.0.0.5"),
                ("eth0", "10.0.0.5"),
            ]),
            ["192.168.1.20", "10.0.0.5", "100.101.102.103"]
        );
        assert_eq!(picked(&[]), [""; 0]);
    }

    #[test]
    fn a_listener_on_one_address_is_reached_there() {
        let urls = |addr: &str| lan_urls(addr.parse().unwrap());
        assert_eq!(urls("127.0.0.1:8080"), [""; 0]);
        assert_eq!(urls("[::1]:8080"), [""; 0]);
        assert_eq!(urls("192.168.1.20:8080"), ["http://192.168.1.20:8080"]);
        for url in urls("0.0.0.0:8080") {
            assert!(url.ends_with(":8080") && !url.contains("0.0.0.0"), "{url}");
        }
    }
}
