//! Read-only Linux network inventory. A candidate is not proof of a physical
//! cable: a hypervisor can emulate a NIC, and some ports accept optical modules.
use std::{fs, io, path::Path};

#[derive(Debug)]
pub struct Adapter {
    pub dev: String,
    pub driver: String,
    pub operstate: String,
    pub carrier: Option<bool>,
    pub speed_mbps: Option<u32>,
    pub full_duplex: Option<bool>,
    pub rx_errors: Option<u64>,
    pub tx_errors: Option<u64>,
    pub rx_packets: Option<u64>,
    pub tx_packets: Option<u64>,
}

fn read(path: &Path, field: &str) -> Option<String> {
    Some(fs::read_to_string(path.join(field)).ok()?.trim().to_owned())
}

fn link_name(path: &Path, field: &str) -> Option<String> {
    Some(
        fs::read_link(path.join(field))
            .ok()?
            .file_name()?
            .to_str()?
            .to_owned(),
    )
}

// Require a known wired driver on the expected bus. Generic CDC gadgets,
// software links and common emulated PCI adapters also use ARPHRD_ETHER.
fn wired(path: &Path, index: &str) -> Option<String> {
    if read(path, "type")? != "1"
        || index != read(path, "iflink")?
        || ["wireless", "phy80211", "device/physfn"]
            .iter()
            .any(|name| fs::symlink_metadata(path.join(name)).is_ok())
    {
        return None;
    }
    let driver = link_name(path, "device/driver")?;
    let bus = link_name(path, "device/subsystem")?;
    let supported = match bus.as_str() {
        "pci" => match driver.as_str() {
            // QEMU emulates the Intel 82574L and 82576. These models are
            // ambiguous even on bare metal, so omit both from discovery.
            "e1000e" | "igb" => {
                let id = read(path, "device/device")?;
                let id = u16::from_str_radix(id.strip_prefix("0x")?, 16).ok()?;
                !matches!(id, 0x10d3 | 0x10c9)
            }
            "igc" | "ixgbe" | "r8169" | "r8125" | "r8168" | "tg3" | "atlantic" => true,
            _ => false,
        },
        "usb" => matches!(
            driver.as_str(),
            "r8152" | "asix" | "ax88179_178a" | "lan78xx" | "smsc95xx"
        ),
        "platform" => matches!(driver.as_str(), "bcmgenet" | "genet" | "macb" | "fec"),
        _ => false,
    };
    supported.then_some(driver)
}

pub(crate) fn indexed_snapshot(path: &Path) -> Option<(u32, Adapter)> {
    let dev = path.file_name()?.to_str()?.to_owned();
    let raw_index = read(path, "ifindex")?;
    let index = raw_index.parse::<u32>().ok().filter(|n| *n > 0)?;
    let driver = wired(path, &raw_index)?;
    let operstate = read(path, "operstate")?;
    let carrier = match read(path, "carrier").as_deref() {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    };
    // Drivers may retain the last negotiated values after unplugging.
    let (speed_mbps, full_duplex) = if operstate == "up" && carrier == Some(true) {
        let speed = read(path, "speed")
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|&v| v > 0 && v != u32::MAX);
        let duplex = match read(path, "duplex").as_deref() {
            Some("full") => Some(true),
            Some("half") => Some(false),
            _ => None,
        };
        (speed, duplex)
    } else {
        (None, None)
    };
    let counter = |field| read(path, field)?.parse::<u64>().ok();
    let adapter = Adapter {
        dev,
        driver,
        operstate,
        carrier,
        speed_mbps,
        full_duplex,
        rx_errors: counter("statistics/rx_errors"),
        tx_errors: counter("statistics/tx_errors"),
        rx_packets: counter("statistics/rx_packets"),
        tx_packets: counter("statistics/tx_packets"),
    };
    // The same name can refer to a replacement dock before a scan finishes.
    (read(path, "ifindex")? == raw_index).then_some((index, adapter))
}

fn snapshot(path: &Path) -> Option<Adapter> {
    indexed_snapshot(path).map(|(_, adapter)| adapter)
}

/// Pass /sys/class/net. Hot-unplug can remove individual entries mid-scan.
pub fn discover(sysfs_net: &Path) -> io::Result<Vec<Adapter>> {
    let mut ports: Vec<_> = fs::read_dir(sysfs_net)?
        .filter_map(|entry| snapshot(&entry.ok()?.path()))
        .collect();
    ports.sort_by(|a, b| a.dev.cmp(&b.dev));
    Ok(ports)
}

#[test]
fn empty_inventory_differs_from_unreadable_sysfs() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(discover(tmp.path()).unwrap().is_empty());
    assert!(discover(&tmp.path().join("absent")).is_err());
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{os::unix::fs::symlink, path::PathBuf};

    fn fixture(root: &Path, dev: &str, bus: &str, driver: &str) -> PathBuf {
        let path = root.join(dev);
        fs::create_dir_all(path.join("device")).unwrap();
        fs::create_dir(path.join("statistics")).unwrap();
        symlink(format!("/sys/bus/{bus}"), path.join("device/subsystem")).unwrap();
        symlink(
            format!("/sys/bus/{bus}/drivers/{driver}"),
            path.join("device/driver"),
        )
        .unwrap();
        for (key, value) in [
            ("type", "1"),
            ("ifindex", "2"),
            ("iflink", "2"),
            ("operstate", "up"),
            ("carrier", "1"),
            ("speed", "2500"),
            ("duplex", "full"),
            ("statistics/rx_packets", "5000000000"),
            ("statistics/tx_packets", "0"),
            ("statistics/rx_errors", "2"),
            ("statistics/tx_errors", "bad"),
        ] {
            fs::write(path.join(key), format!("{value}\n")).unwrap();
        }
        path
    }

    #[test]
    fn requires_a_positive_interface_index_even_if_iflink_matches() {
        let tmp = tempfile::tempdir().unwrap();
        let path = fixture(tmp.path(), "eth0", "platform", "bcmgenet");
        assert_eq!(indexed_snapshot(&path).unwrap().0, 2);
        for invalid in ["0", "-1", "unknown", "4294967296"] {
            fs::write(path.join("ifindex"), invalid).unwrap();
            fs::write(path.join("iflink"), invalid).unwrap();
            assert!(indexed_snapshot(&path).is_none());
        }
    }

    #[test]
    fn gigabit_platform_link_reports_zero_errors() {
        let tmp = tempfile::tempdir().unwrap();
        let path = fixture(tmp.path(), "eth0", "platform", "bcmgenet");
        for (field, value) in [
            ("speed", "1000"),
            ("statistics/rx_errors", "0"),
            ("statistics/tx_errors", "0"),
        ] {
            fs::write(path.join(field), value).unwrap();
        }
        let nic = snapshot(&path).unwrap();
        assert_eq!(nic.speed_mbps, Some(1000));
        assert_eq!(nic.full_duplex, Some(true));
        assert_eq!((nic.rx_errors, nic.tx_errors), (Some(0), Some(0)));
    }

    #[test]
    fn inventory_preserves_missing_data_and_sorts_by_interface() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fixture(root, "uplink", "usb", "r8152");
        let pi = fixture(root, "eth0", "platform", "bcmgenet");
        fs::write(pi.join("duplex"), "half").unwrap();
        let ports = discover(root).unwrap();
        assert_eq!(ports.len(), 2);
        assert_eq!(ports[0].dev, "eth0");
        assert_eq!(ports[0].full_duplex, Some(false));
        let nic = &ports[1];
        assert_eq!(nic.driver, "r8152");
        assert_eq!(nic.speed_mbps, Some(2500));
        assert_eq!(nic.full_duplex, Some(true));
        assert_eq!(nic.rx_packets, Some(5_000_000_000));
        assert_eq!(nic.tx_packets, Some(0));
        assert_eq!(nic.rx_errors, Some(2));
        assert_eq!(nic.tx_errors, None);
    }

    #[test]
    fn stale_and_unknown_link_data_never_become_a_negotiated_rate() {
        let tmp = tempfile::tempdir().unwrap();
        let path = fixture(tmp.path(), "enp2s0", "pci", "igc");
        for value in ["0", "-1", "4294967295", "unknown"] {
            fs::write(path.join("speed"), value).unwrap();
            assert_eq!(snapshot(&path).unwrap().speed_mbps, None);
        }
        fs::write(path.join("speed"), "1000").unwrap();
        for (state, carrier) in [("up", "0"), ("down", "1"), ("unknown", "1"), ("up", "bad")] {
            fs::write(path.join("operstate"), state).unwrap();
            fs::write(path.join("carrier"), carrier).unwrap();
            let nic = snapshot(&path).unwrap();
            assert_eq!((nic.speed_mbps, nic.full_duplex), (None, None));
        }
    }

    #[test]
    fn reject_virtual_wireless_tunnel_and_unrecognized_devices() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir(root.join("removed")).unwrap();
        fixture(root, "eth0", "virtio", "virtio_net");
        fixture(root, "eth1", "pci", "e1000");
        fixture(root, "eth2", "pci", "vmxnet3");
        fixture(root, "eth3", "usb", "cdc_ether");
        fixture(root, "eth4", "pci", "iwlwifi");
        let emulated = fixture(root, "eth5", "pci", "e1000e");
        fs::write(emulated.join("device/device"), "0x10d3").unwrap();
        let igb = fixture(root, "eth6", "pci", "igb");
        fs::write(igb.join("device/device"), "0x10c9").unwrap();
        for marker in ["wireless", "phy80211", "device/physfn"] {
            let p = fixture(root, &marker.replace('/', "_"), "pci", "igc");
            fs::create_dir(p.join(marker)).unwrap();
        }
        let vlan = fixture(root, "eth0.1", "pci", "igc");
        fs::write(vlan.join("iflink"), "1").unwrap();
        let tun = fixture(root, "tun0", "pci", "igc");
        fs::write(tun.join("type"), "65534").unwrap();
        assert!(discover(root).unwrap().is_empty());
    }
}
