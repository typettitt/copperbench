//! Link state only. No SSIDs, addresses, route lookups or connectivity probes.

// One active interface is decisive. A failed lookup must not hide a known
// active link or turn an unknown state into a confident "disconnected".
pub(crate) fn any_active(states: impl IntoIterator<Item = Option<bool>>) -> Option<bool> {
    let mut result = Some(false);
    for state in states {
        match state {
            Some(true) => return Some(true),
            None => result = None,
            Some(false) => {}
        }
    }
    result
}

#[cfg(any(target_os = "macos", test))]
fn mac_wifi(ports: &str, mut inspect: impl FnMut(&str) -> Option<String>) -> Option<bool> {
    let mut hardware = ports.split("Hardware Port: ").skip(1).peekable();
    hardware.peek()?;
    any_active(hardware.filter_map(|block| {
        let mut lines = block.lines();
        if !matches!(lines.next()?.trim(), "Wi-Fi" | "AirPort") {
            return None;
        }
        let dev = lines.find_map(|line| line.trim().strip_prefix("Device: "));
        Some(dev.and_then(|dev| {
            let digits = dev.strip_prefix("en")?;
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            inspect(dev)?.lines().find_map(|line| match line.trim() {
                "status: active" => Some(true),
                "status: inactive" => Some(false),
                _ => None,
            })
        }))
    }))
}

#[cfg(target_os = "macos")]
pub fn wifi_active() -> Option<bool> {
    fn output(program: &str, argument: &str) -> Option<String> {
        let result = std::process::Command::new(program)
            .env("LC_ALL", "C")
            .arg(argument)
            .output()
            .ok()?;
        if !result.status.success() {
            return None;
        }
        String::from_utf8(result.stdout).ok()
    }
    let ports = output("/usr/sbin/networksetup", "-listallhardwareports")?;
    mac_wifi(&ports, |dev| output("/sbin/ifconfig", dev))
}

#[cfg(any(target_os = "linux", test))]
fn linux_wifi(root: &std::path::Path) -> Option<bool> {
    use std::fs;

    let entries = fs::read_dir(root).ok()?;
    any_active(entries.map(|entry| {
        let path = entry.ok()?.path();
        if !path.join("wireless").try_exists().ok()? && !path.join("phy80211").try_exists().ok()? {
            return Some(false);
        }
        match fs::read_to_string(path.join("operstate")).ok()?.trim() {
            "up" => Some(true),
            "down" | "lowerlayerdown" | "notpresent" => Some(false),
            _ => None,
        }
    }))
}

#[cfg(target_os = "linux")]
pub fn wifi_active() -> Option<bool> {
    linux_wifi(std::path::Path::new("/sys/class/net"))
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub fn wifi_active() -> Option<bool> {
    None
}

#[cfg(any(target_os = "windows", test))]
mod windows {
    use super::any_active;
    use windows_sys::Win32::NetworkManagement::{
        IpHelper::{IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, MIB_IF_ROW2},
        Ndis::{
            IfOperStatusUp, MediaConnectStateConnected, MediaConnectStateDisconnected,
            NdisPhysicalMedium802_3, NdisPhysicalMediumNative802_11, NdisPhysicalMediumWirelessLan,
            TUNNEL_TYPE_NONE,
        },
    };

    // MIB_IF_ROW2.InterfaceAndOperStatusFlags packs these BOOLEAN fields in declaration order.
    const HARDWARE: u8 = 1;
    const FILTER: u8 = 1 << 1;
    const CONNECTOR: u8 = 1 << 2;
    const NOT_AUTHENTICATED: u8 = 1 << 3;
    const NOT_MEDIA_CONNECTED: u8 = 1 << 4;
    const PAUSED: u8 = 1 << 5;
    const LOW_POWER: u8 = 1 << 6;
    const ENDPOINT: u8 = 1 << 7;

    fn physical(row: &MIB_IF_ROW2, kind: u32) -> bool {
        row.Type == kind
            && row.TunnelType == TUNNEL_TYPE_NONE
            && row.InterfaceAndOperStatusFlags._bitfield & (HARDWARE | FILTER | ENDPOINT)
                == HARDWARE
    }

    fn supported(row: &MIB_IF_ROW2) -> bool {
        let medium = row.PhysicalMediumType;
        if row.Type == IF_TYPE_IEEE80211 {
            medium == NdisPhysicalMediumNative802_11 || medium == NdisPhysicalMediumWirelessLan
        } else {
            medium == NdisPhysicalMedium802_3
                && row.InterfaceAndOperStatusFlags._bitfield & CONNECTOR != 0
        }
    }

    fn active(rows: &[MIB_IF_ROW2], kind: u32) -> Option<bool> {
        any_active(rows.iter().filter(|row| physical(row, kind)).map(|row| {
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            let known = supported(row);
            if row.MediaConnectState == MediaConnectStateDisconnected {
                Some(false)
            // During an adapter transition flags and media status can disagree.
            // Avoid announcing an active link until the snapshot is consistent.
            } else if known
                && flags & (NOT_AUTHENTICATED | NOT_MEDIA_CONNECTED | PAUSED | LOW_POWER) == 0
                && row.MediaConnectState == MediaConnectStateConnected
                && row.OperStatus == IfOperStatusUp
            {
                Some(true)
            } else {
                None
            }
        }))
    }

    fn classify(rows: &[MIB_IF_ROW2]) -> (Option<bool>, Option<bool>) {
        (
            active(rows, IF_TYPE_IEEE80211),
            active(rows, IF_TYPE_ETHERNET_CSMACD),
        )
    }

    pub(crate) fn adapters(rows: &[MIB_IF_ROW2]) -> Vec<serde_json::Value> {
        rows.iter().filter(|row| physical(row, IF_TYPE_ETHERNET_CSMACD) && supported(row))
            .map(|row| {
                let carrier = active(std::slice::from_ref(row), IF_TYPE_ETHERNET_CSMACD);
                let bits = row.ReceiveLinkSpeed;
                // Do not guess a negotiated rate on stale or asymmetric links.
                let speed = (carrier == Some(true) && bits == row.TransmitLinkSpeed &&
                    bits > 0 && bits.is_multiple_of(1_000_000)).then_some(bits / 1_000_000);
                let end = row.Alias.iter().position(|c| *c == 0).unwrap_or(row.Alias.len());
                let name = String::from_utf16_lossy(&row.Alias[..end]);
                let packets = |u: u64, other| u.checked_add(other).map(|v| v.to_string());
                serde_json::json!({
                    "dev": format!("if{}", row.InterfaceIndex), "name": name, "speed": speed,
                    "inspection": {
                        "state": match carrier { Some(true) => "up", Some(false) => "down", None => "unknown" },
                        "carrier": carrier, "fullDuplex": null,
                        "rxPackets": packets(row.InUcastPkts, row.InNUcastPkts),
                        "txPackets": packets(row.OutUcastPkts, row.OutNUcastPkts),
                        "rxErrors": row.InErrors.to_string(), "txErrors": row.OutErrors.to_string()
                    }
                })
            }).collect()
    }

    #[cfg(target_os = "windows")]
    pub fn windows_links() -> (Option<bool>, Option<bool>, Vec<serde_json::Value>) {
        use windows_sys::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2};
        let mut table = std::ptr::null_mut();
        // SAFETY: GetIfTable2 owns the allocation and provides NumEntries
        // contiguous rows starting at Table. Borrow only until FreeMibTable.
        unsafe {
            if GetIfTable2(&mut table) != 0 || table.is_null() {
                return (None, None, vec![]);
            }
            let rows = std::slice::from_raw_parts(
                (&raw const (*table).Table).cast::<MIB_IF_ROW2>(),
                (*table).NumEntries as usize,
            );
            let (wifi, wired) = classify(rows);
            let ports = adapters(rows);
            FreeMibTable(table.cast());
            (wifi, wired, ports)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows_sys::Win32::NetworkManagement::Ndis::{
            IfOperStatusDormant, MediaConnectStateUnknown, NdisPhysicalMediumUnspecified,
            TUNNEL_TYPE_OTHER,
        };

        fn connected(kind: u32) -> MIB_IF_ROW2 {
            let wifi = kind == IF_TYPE_IEEE80211;
            let mut row = MIB_IF_ROW2 {
                Type: kind,
                PhysicalMediumType: if wifi {
                    NdisPhysicalMediumNative802_11
                } else {
                    NdisPhysicalMedium802_3
                },
                TunnelType: TUNNEL_TYPE_NONE,
                MediaConnectState: MediaConnectStateConnected,
                OperStatus: IfOperStatusUp,
                ..Default::default()
            };
            row.InterfaceAndOperStatusFlags._bitfield =
                if wifi { HARDWARE } else { HARDWARE | CONNECTOR };
            row
        }

        #[test]
        fn inspection_only_reports_supported_ports_and_consistent_speed() {
            let mut cable = connected(IF_TYPE_ETHERNET_CSMACD);
            cable.InterfaceIndex = 7;
            cable.Alias[..3].copy_from_slice(&[85, 83, 66]);
            cable.ReceiveLinkSpeed = 100_000_000;
            cable.TransmitLinkSpeed = cable.ReceiveLinkSpeed;
            cable.InUcastPkts = 1 << 53;
            cable.InNUcastPkts = 1;
            cable.OutErrors = 2;
            let mut virtual_port = cable;
            virtual_port.InterfaceAndOperStatusFlags._bitfield |= FILTER;
            let ports = adapters(&[connected(IF_TYPE_IEEE80211), virtual_port, cable]);
            assert_eq!(ports.len(), 1);
            assert_eq!(ports[0]["dev"], "if7");
            assert_eq!(ports[0]["name"], "USB");
            assert_eq!(ports[0]["speed"], 100);
            let info = &ports[0]["inspection"];
            assert_eq!(info["rxPackets"], "9007199254740993");
            assert_eq!(info["txErrors"], "2");
            assert!(info["fullDuplex"].is_null());
            cable.TransmitLinkSpeed *= 10;
            assert!(adapters(&[cable])[0]["speed"].is_null());
            cable.ReceiveLinkSpeed = cable.TransmitLinkSpeed;
            assert_eq!(adapters(&[cable])[0]["speed"], 1000);
            cable.MediaConnectState = MediaConnectStateDisconnected;
            assert!(adapters(&[cable])[0]["speed"].is_null());
        }

        #[test]
        fn snapshot_keeps_wifi_and_ethernet_independent() {
            let mut radio = connected(IF_TYPE_IEEE80211);
            let mut cable = connected(IF_TYPE_ETHERNET_CSMACD);
            assert_eq!(classify(&[]), (Some(false), Some(false)));
            assert_eq!(classify(&[radio]), (Some(true), Some(false)));
            radio.PhysicalMediumType = NdisPhysicalMediumWirelessLan;
            assert_eq!(classify(&[radio, cable]), (Some(true), Some(true)));
            cable.MediaConnectState = MediaConnectStateDisconnected;
            assert_eq!(classify(&[radio, cable]), (Some(true), Some(false)));
            radio.OperStatus = IfOperStatusDormant;
            assert_eq!(classify(&[radio, cable]), (None, Some(false)));
        }

        #[test]
        fn only_physical_non_tunnel_rows_contribute() {
            for kind in [IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211] {
                let mut row = connected(kind);
                row.TunnelType = TUNNEL_TYPE_OTHER;
                assert_eq!(active(&[row], kind), Some(false));
                row.TunnelType = TUNNEL_TYPE_NONE;
                for flags in [
                    0,
                    CONNECTOR,
                    HARDWARE | CONNECTOR | FILTER,
                    HARDWARE | CONNECTOR | ENDPOINT,
                ] {
                    row.InterfaceAndOperStatusFlags._bitfield = flags;
                    assert_eq!(active(&[row], kind), Some(false));
                }
            }
            let mut cable = connected(IF_TYPE_ETHERNET_CSMACD);
            cable.InterfaceAndOperStatusFlags._bitfield = HARDWARE;
            assert_eq!(classify(&[cable]), (Some(false), None));
        }

        #[test]
        fn ambiguous_or_transitioning_rows_cannot_confirm_a_link() {
            for kind in [IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211] {
                let good = connected(kind);
                for flag in [NOT_AUTHENTICATED, NOT_MEDIA_CONNECTED, PAUSED, LOW_POWER] {
                    let mut row = good;
                    row.InterfaceAndOperStatusFlags._bitfield |= flag;
                    assert_eq!(active(&[row], kind), None);
                }
                let mut row = good;
                row.PhysicalMediumType = NdisPhysicalMediumUnspecified;
                assert_eq!(active(&[row], kind), None);
                row = good;
                row.MediaConnectState = MediaConnectStateUnknown;
                assert_eq!(active(&[row], kind), None);
                row = good;
                row.OperStatus = IfOperStatusDormant;
                assert_eq!(active(&[row], kind), None);
                row.MediaConnectState = MediaConnectStateDisconnected;
                assert_eq!(active(&[row], kind), Some(false));
            }
        }

        #[test]
        fn active_beats_unknown_and_unknown_beats_disconnected_in_either_order() {
            let up = connected(IF_TYPE_ETHERNET_CSMACD);
            let mut down = up;
            down.MediaConnectState = MediaConnectStateDisconnected;
            let mut ambiguous = up;
            ambiguous.PhysicalMediumType = NdisPhysicalMediumNative802_11;
            for rows in [[down, ambiguous], [ambiguous, down]] {
                assert_eq!(classify(&rows), (Some(false), None));
            }
            for rows in [[up, ambiguous, down], [down, ambiguous, up]] {
                assert_eq!(classify(&rows), (Some(false), Some(true)));
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub(crate) use windows::{adapters as windows_adapters, windows_links};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_filters_ports_and_requires_explicit_status() {
        let ports = "Hardware Port: Ethernet\nDevice: en7\n\nHardware Port: Wi-Fi\nDevice: en0\n";
        for (text, expected) in [
            ("\tstatus: active\n", Some(true)),
            ("\tstatus: inactive\n", Some(false)),
            ("media: autoselect", None),
        ] {
            assert_eq!(
                mac_wifi(ports, |dev| {
                    assert_eq!(dev, "en0");
                    Some(text.to_string())
                }),
                expected
            );
        }
        assert_eq!(mac_wifi(ports, |_| None), None);
        assert_eq!(mac_wifi("failure", |_| unreachable!()), None);
        assert_eq!(
            mac_wifi("Hardware Port: Wi-Fi\nDevice: -a", |_| unreachable!()),
            None
        );
        assert_eq!(
            mac_wifi("Hardware Port: Ethernet\nDevice: en0", |_| unreachable!()),
            Some(false)
        );
    }

    #[test]
    fn linux_uses_wireless_markers_and_preserves_indeterminate_states() {
        use std::fs;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        assert_eq!(linux_wifi(&root.join("missing")), None);
        fs::create_dir(root.join("eth0")).unwrap();
        fs::write(root.join("eth0/operstate"), "up").unwrap();
        assert_eq!(linux_wifi(root), Some(false));
        fs::create_dir_all(root.join("radio/wireless")).unwrap();
        assert_eq!(linux_wifi(root), None);
        fs::write(root.join("radio/operstate"), "down\n").unwrap();
        assert_eq!(linux_wifi(root), Some(false));
        fs::create_dir_all(root.join("wifi/phy80211")).unwrap();
        fs::write(root.join("wifi/operstate"), "unknown").unwrap();
        assert_eq!(linux_wifi(root), None);
        fs::write(root.join("radio/operstate"), "up\n").unwrap();
        assert_eq!(linux_wifi(root), Some(true));
    }
}
