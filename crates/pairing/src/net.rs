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
        if let Some(ip) = lan_address() {
            assert!(usable(ip), "{ip}");
        }
    }
}
