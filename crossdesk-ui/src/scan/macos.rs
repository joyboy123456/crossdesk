//! Use the broadcast address macOS reports for each Wi-Fi or Ethernet interface.

use std::net::Ipv4Addr;

use nix::{
    ifaddrs::{InterfaceAddress, getifaddrs},
    net::if_::InterfaceFlags,
    sys::socket::SockaddrStorage,
};

use super::{DISCOVERY_PORT, ScanPlan, Target};

fn ipv4(address: Option<SockaddrStorage>) -> Option<Ipv4Addr> {
    Some(Ipv4Addr::from(address?.as_sockaddr_in()?.ip()))
}

pub(super) fn scan_plan() -> nix::Result<ScanPlan> {
    let mut plan = ScanPlan::default();
    for interface in getifaddrs()? {
        add_interface(&mut plan, interface);
    }
    Ok(plan)
}

fn add_interface(plan: &mut ScanPlan, interface: InterfaceAddress) {
    let Some(source) = ipv4(interface.address) else {
        return;
    };
    // A reply from any local address belongs to this Mac, including tunnels.
    plan.local_ips.push(source.into());

    let required =
        InterfaceFlags::IFF_UP | InterfaceFlags::IFF_RUNNING | InterfaceFlags::IFF_BROADCAST;
    if !interface.flags.contains(required)
        || !interface.interface_name.starts_with("en")
        || source.is_loopback()
        || source.is_link_local()
        || source.is_unspecified()
    {
        return;
    }
    let Some(broadcast) = ipv4(interface.broadcast) else {
        return;
    };
    if broadcast.is_unspecified() || broadcast == source {
        return;
    }
    plan.targets.push(Target {
        source,
        destination: (broadcast, DISCOVERY_PORT).into(),
    });
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddrV4;

    use super::*;

    #[test]
    fn local_addresses_include_loopback_but_never_probe_it() {
        let plan = scan_plan().expect("read macOS interfaces");
        assert!(plan.local_ips.contains(&Ipv4Addr::LOCALHOST.into()));
        assert!(
            plan.targets
                .iter()
                .all(|target| !target.source.is_loopback())
        );
    }

    fn interface(name: &str, ip: [u8; 4], broadcast: [u8; 4]) -> InterfaceAddress {
        InterfaceAddress {
            interface_name: name.into(),
            flags: InterfaceFlags::IFF_UP
                | InterfaceFlags::IFF_RUNNING
                | InterfaceFlags::IFF_BROADCAST,
            address: Some(SocketAddrV4::new(ip.into(), 0).into()),
            broadcast: Some(SocketAddrV4::new(broadcast.into(), 0).into()),
            netmask: None,
            destination: None,
        }
    }

    #[test]
    fn discovers_each_lan_and_recognizes_other_local_addresses() {
        let mut plan = ScanPlan::default();
        add_interface(
            &mut plan,
            interface("en0", [10, 0, 17, 3], [10, 0, 31, 255]),
        );
        add_interface(
            &mut plan,
            interface("en5", [192, 168, 1, 2], [192, 168, 1, 255]),
        );
        add_interface(
            &mut plan,
            interface("bridge100", [192, 168, 64, 1], [192, 168, 64, 255]),
        );
        let mut down = interface("en1", [10, 0, 1, 1], [10, 0, 1, 255]);
        down.flags.remove(InterfaceFlags::IFF_RUNNING);
        add_interface(&mut plan, down);
        add_interface(
            &mut plan,
            interface("en2", [169, 254, 1, 1], [169, 254, 255, 255]),
        );

        assert_eq!(plan.local_ips.len(), 5);
        assert_eq!(plan.targets.len(), 2);
        assert_eq!(plan.targets[0].source, Ipv4Addr::new(10, 0, 17, 3));
        assert_eq!(
            plan.targets[0].destination,
            ([10, 0, 31, 255], DISCOVERY_PORT).into()
        );
        assert_eq!(plan.targets[1].source, Ipv4Addr::new(192, 168, 1, 2));
    }
}
