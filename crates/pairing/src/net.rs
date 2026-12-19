//! Which address of this computer the tablet can reach.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};

/// This computer's address on its local network: the address it would send from to reach a
/// device beyond it. Found by pointing an unconnected UDP socket at a documentation address
/// (192.0.2.1, never routed); connecting a UDP socket only chooses the route and sends nothing.
/// `None` when the computer is on no network, or only on its loopback. The probe socket is never
/// read from and is closed before this returns.
pub fn lan_address() -> Option<IpAddr> {
    let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    probe.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = probe.local_addr().ok()?.ip();
    usable(ip).then_some(ip)
}

/// Whether `ip` looks like a VPN's address rather than a home or office network's: outside the
/// private ranges a Wi-Fi router hands out (10/8, 172.16/12, 192.168/16), such as the
/// 100.64/10 range many VPNs use. The pairing then listens where the tablet probably cannot
/// reach, so the app says to turn the VPN off. A VPN that hands out a private address is not
/// caught.
pub fn may_be_vpn(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !v4.is_private() && !v4.is_link_local(),
        IpAddr::V6(_) => true,
    }
}

/// Whether a tablet on the network could reach `ip`.
fn usable(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !v4.is_loopback() && !v4.is_unspecified() && !v4.is_broadcast() && !v4.is_multicast(),
        IpAddr::V6(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_reachable_address_is_used() {
        assert!(!usable(Ipv4Addr::LOCALHOST.into()));
        assert!(!usable(Ipv4Addr::UNSPECIFIED.into()));
        assert!(usable(Ipv4Addr::new(192, 168, 1, 20).into()));
        assert!(!may_be_vpn(Ipv4Addr::new(192, 168, 0, 243).into()), "home Wi-Fi");
        assert!(!may_be_vpn(Ipv4Addr::new(10, 0, 0, 4).into()));
        assert!(may_be_vpn(Ipv4Addr::new(100, 101, 7, 9).into()), "a VPN's shared range");
        if let Some(ip) = lan_address() {
            assert!(usable(ip), "{ip}");
        }
    }
}
