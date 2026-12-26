//! IPv4 LAN discovery on Windows. Virtual switches can report the same
//! Ethernet type as a NIC, so also check the NDIS hardware flag.

use std::{net::Ipv4Addr, ptr, slice};

use windows::Win32::{
    NetworkManagement::{
        IpHelper::{
            FreeMibTable, GetIfEntry2, GetUnicastIpAddressTable, IF_TYPE_ETHERNET_CSMACD,
            IF_TYPE_IEEE80211, MIB_IF_ROW2, MIB_UNICASTIPADDRESS_ROW,
        },
        Ndis::IfOperStatusUp,
    },
    Networking::WinSock::{AF_INET, IpDadStatePreferred},
};

use super::{DISCOVERY_PORT, ScanPlan, Target};

pub(super) fn scan_plan() -> windows::core::Result<ScanPlan> {
    let mut table = ptr::null_mut();
    // SAFETY: IP Helper returns NumEntries contiguous IPv4 rows on success.
    // Copy them before freeing the variable-length table with its matching API.
    let rows = unsafe {
        GetUnicastIpAddressTable(AF_INET, &mut table).ok()?;
        let first = ptr::addr_of!((*table).Table).cast::<MIB_UNICASTIPADDRESS_ROW>();
        let rows = slice::from_raw_parts(first, (*table).NumEntries as usize).to_vec();
        FreeMibTable(table.cast());
        rows
    };

    let mut plan = ScanPlan::default();
    for row in rows {
        // SAFETY: the table was requested for AF_INET only.
        let ip = Ipv4Addr::from(unsafe { row.Address.Ipv4.sin_addr });
        plan.local_ips.push(ip.into());
        if row.SkipAsSource || row.DadState != IpDadStatePreferred {
            continue;
        }
        let mut interface = MIB_IF_ROW2 {
            InterfaceLuid: row.InterfaceLuid,
            ..Default::default()
        };
        // SAFETY: the row identifies the interface by LUID and is writable.
        if unsafe { GetIfEntry2(&mut interface) }.is_ok() {
            add_target(&mut plan, ip, row.OnLinkPrefixLength, &interface);
        }
    }
    Ok(plan)
}

// HardwareInterface is bit 0 of MIB_IF_ROW2::InterfaceAndOperStatusFlags.
const HARDWARE_INTERFACE: u8 = 1;

fn add_target(plan: &mut ScanPlan, ip: Ipv4Addr, prefix: u8, interface: &MIB_IF_ROW2) {
    if interface.OperStatus != IfOperStatusUp
        || interface.InterfaceAndOperStatusFlags._bitfield & HARDWARE_INTERFACE == 0
        || !matches!(interface.Type, IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211)
        || !(1..=30).contains(&prefix)
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
    {
        return;
    }
    let broadcast = Ipv4Addr::from(u32::from(ip) | (u32::MAX >> prefix));
    let target = Target {
        source: ip,
        destination: (broadcast, DISCOVERY_PORT).into(),
    };
    if interface.Type == IF_TYPE_ETHERNET_CSMACD {
        plan.targets.insert(0, target);
    } else {
        plan.targets.push(target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_ethernet_precedes_wifi_and_excludes_virtual_switches() {
        let mut plan = ScanPlan::default();
        let mut nic = MIB_IF_ROW2 {
            OperStatus: IfOperStatusUp,
            Type: IF_TYPE_ETHERNET_CSMACD,
            ..Default::default()
        };
        add_target(&mut plan, Ipv4Addr::new(172, 16, 32, 1), 20, &nic);
        nic.InterfaceAndOperStatusFlags._bitfield = HARDWARE_INTERFACE;
        nic.Type = IF_TYPE_IEEE80211;
        add_target(&mut plan, Ipv4Addr::new(10, 0, 17, 2), 20, &nic);
        nic.Type = IF_TYPE_ETHERNET_CSMACD;
        let ip = Ipv4Addr::new(192, 0, 2, 10);
        add_target(&mut plan, ip, 24, &nic);
        for prefix in [0, 31, 32, 255] {
            add_target(&mut plan, ip, prefix, &nic);
        }
        nic.OperStatus = Default::default();
        add_target(&mut plan, ip, 24, &nic);

        assert_eq!(plan.targets.len(), 2);
        assert_eq!(plan.targets[0].source, ip);
        assert_eq!(
            plan.targets[0].destination.ip(),
            Ipv4Addr::new(192, 0, 2, 255)
        );
        assert_eq!(
            plan.targets[1].destination.ip(),
            Ipv4Addr::new(10, 0, 31, 255)
        );
    }
}
