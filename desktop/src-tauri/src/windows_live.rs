//! Windows uses source-bound IPv4 with the strong-host model. Never force a
//! desired route before checking the route Windows would actually choose.
use crate::engine::Result;
use crate::live::direct_host;
use std::{net::Ipv4Addr, process::Command};
use windows_sys::Win32::{
    NetworkManagement::IpHelper::{
        MIB_IPFORWARD_ROW2, MIB_IPINTERFACE_ROW, MIB_UNICASTIPADDRESS_ROW,
    },
    Networking::WinSock::{AF_INET, IpDadStatePreferred, SOCKADDR_INET},
};

fn ip(addr: SOCKADDR_INET) -> Option<Ipv4Addr> {
    // SAFETY: sockaddr family is the common initial field of the union.
    unsafe {
        (addr.si_family == AF_INET)
            .then(|| Ipv4Addr::from(addr.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes()))
    }
}

fn address(ip: Ipv4Addr) -> SOCKADDR_INET {
    let mut addr = SOCKADDR_INET::default();
    addr.Ipv4.sin_family = AF_INET;
    addr.Ipv4.sin_addr.S_un.S_addr = u32::from_ne_bytes(ip.octets());
    addr
}

fn gateway(routes: &[MIB_IPFORWARD_ROW2], index: u32) -> Result<Ipv4Addr> {
    let mut defaults = routes.iter().filter(|row| {
        row.InterfaceIndex == index
            && row.DestinationPrefix.PrefixLength == 0
            && ip(row.DestinationPrefix.Prefix) == Some(Ipv4Addr::UNSPECIFIED)
    });
    let gateway = defaults
        .next()
        .and_then(|row| ip(row.NextHop))
        .filter(|a| a.is_private());
    gateway
        .filter(|_| defaults.next().is_none())
        .ok_or_else(|| "A single private IPv4 gateway is required on the selected adapter.".into())
}

fn strong_host(interfaces: &[MIB_IPINTERFACE_ROW], index: u32) -> Result<()> {
    // Reject weak-host sending and receiving: a different NIC could carry
    // a source-bound transfer or its replies after a route change.
    if !interfaces.iter().any(|row| row.InterfaceIndex == index)
        || interfaces
            .iter()
            .any(|row| row.WeakHostSend || row.WeakHostReceive)
    {
        return Err("Could not verify strong-host IPv4 operation across Windows adapters.".into());
    }
    Ok(())
}

fn verify(
    index: u32,
    route: &MIB_IPFORWARD_ROW2,
    source: Ipv4Addr,
    dst: Ipv4Addr,
    addresses: &[MIB_UNICASTIPADDRESS_ROW],
) -> Result<u8> {
    let mut owners = addresses.iter().filter(|a| ip(a.Address) == Some(source));
    let Some(local) = owners.next() else {
        return Err("The Ethernet source address disappeared.".into());
    };
    let prefix = local.OnLinkPrefixLength;
    if local.InterfaceIndex != index
        || owners.next().is_some()
        || local.SkipAsSource
        || local.DadState != IpDadStatePreferred
        || addresses.iter().any(|a| ip(a.Address) == Some(dst))
        || !direct_host(source, prefix, dst)
        || route.InterfaceIndex != index
        || route.Loopback
        || ip(route.NextHop) != Some(Ipv4Addr::UNSPECIFIED)
    {
        return Err(
            "A direct private IPv4 route through the selected Ethernet adapter is required.".into(),
        );
    }
    Ok(prefix)
}

fn transfer(program: &std::path::Path, source: Ipv4Addr, peer: Ipv4Addr, reverse: bool) -> Command {
    let mut cmd = Command::new(program);
    cmd.args([
        "-4",
        "-B",
        &source.to_string(),
        "-c",
        &peer.to_string(),
        "-t",
        "5",
        "-J",
    ]);
    if reverse {
        cmd.arg("-R");
    }
    cmd
}

// MSFT_NetAdapter exposes FullDuplex and the numeric NDIS MediaDuplexState.
// Treat an unknown/contradictory report as unverified rather than half duplex.
fn parse_duplex(bytes: &[u8]) -> Option<bool> {
    use windows_sys::Win32::NetworkManagement::Ndis::{MediaDuplexStateFull, MediaDuplexStateHalf};
    let response = std::str::from_utf8(bytes).ok()?.trim();
    let (boolean, state) = response.split_once('|')?;
    let actual = match boolean {
        "True" => Some(true),
        "False" => Some(false),
        "" => None,
        _ => return None,
    };
    let media = match state {
        "" | "0" => None,
        value if value.parse::<i32>().ok()? == MediaDuplexStateFull => Some(true),
        value if value.parse::<i32>().ok()? == MediaDuplexStateHalf => Some(false),
        _ => return None,
    };
    if actual.is_some() && media.is_some() && actual != media {
        return None;
    }
    actual.or(media)
}

const MAX_PAYLOAD: usize = 1500 - 28;

// The synchronous ICMP API needs space for one reply, its payload, an
// eight-byte ICMP error and an IO_STATUS_BLOCK. Keep the header aligned.
#[repr(C)]
struct EchoBuffer {
    reply: windows_sys::Win32::NetworkManagement::IpHelper::ICMP_ECHO_REPLY,
    payload: [u8; MAX_PAYLOAD],
    error: [u8; 8],
    io: windows_sys::Win32::System::IO::IO_STATUS_BLOCK,
}

impl Default for EchoBuffer {
    fn default() -> Self {
        Self {
            reply: Default::default(),
            payload: [0; MAX_PAYLOAD],
            error: [0; 8],
            io: Default::default(),
        }
    }
}

fn latency(
    dst: u32,
    expected: usize,
    count: u32,
    error: u32,
    buffer: &EchoBuffer,
) -> Result<Option<f64>> {
    use windows_sys::Win32::{
        Foundation::ERROR_TIMEOUT,
        NetworkManagement::IpHelper::{IP_REQ_TIMED_OUT, IP_SUCCESS},
    };
    if count == 0 && matches!(error, IP_REQ_TIMED_OUT | ERROR_TIMEOUT) {
        return Ok(None);
    }
    if count != 1 {
        return Err("Windows could not complete the Ethernet ping.".into());
    }
    let reply = &buffer.reply;
    if reply.Status == IP_REQ_TIMED_OUT {
        return Ok(None);
    }
    if reply.Status != IP_SUCCESS || reply.Address != dst || usize::from(reply.DataSize) != expected
    {
        return Err("Windows reported an ICMP error or an unexpected reply.".into());
    }
    Ok(Some(f64::from(reply.RoundTripTime)))
}

#[cfg(windows)]
pub use native::{Platform, direct_route};

#[cfg(windows)]
mod native {
    use super::*;
    use crate::{
        engine::Request,
        live::{Backend, Link, output},
    };
    use std::{
        ptr::{null, null_mut},
        sync::OnceLock,
        time::Duration,
    };
    use windows_sys::Win32::{
        Foundation::{GetLastError, INVALID_HANDLE_VALUE},
        NetworkManagement::IpHelper::*,
    };

    // SAFETY: these three IPv4 IP Helper calls return an owned variable-
    // length table. Copy its POD rows before freeing it with FreeMibTable.
    macro_rules! table {
        ($get:ident, $row:ty) => {{
            let mut raw = null_mut();
            unsafe {
                if $get(AF_INET, &mut raw) != 0 || raw.is_null() {
                    return Err("Could not inspect Windows IPv4 configuration.".into());
                }
                let rows = std::slice::from_raw_parts(
                    (&raw const (*raw).Table).cast::<$row>(),
                    (*raw).NumEntries as usize,
                )
                .to_vec();
                FreeMibTable(raw.cast());
                rows
            }
        }};
    }

    fn best(dst: Ipv4Addr) -> Result<u32> {
        let mut best = 0;
        // SAFETY: the output index lives for the duration of the call.
        if !dst.is_private()
            || unsafe { GetBestInterface(u32::from_ne_bytes(dst.octets()), &mut best) } != 0
            || best == 0
        {
            return Err("Could not determine the preferred IPv4 adapter.".into());
        }
        Ok(best)
    }

    fn direct(index: u32, dst: Ipv4Addr) -> Result<(Ipv4Addr, u8)> {
        if best(dst)? != index {
            return Err("Windows prefers a different adapter for this destination.".into());
        }
        let mut route = MIB_IPFORWARD_ROW2::default();
        let mut source = SOCKADDR_INET::default();
        // SAFETY: valid input and output buffers, no pointer retained.
        if unsafe {
            GetBestRoute2(
                null(),
                index,
                null(),
                &address(dst),
                0,
                &mut route,
                &mut source,
            )
        } != 0
        {
            return Err("Could not verify the Ethernet route.".into());
        }
        let src = ip(source).ok_or("Windows did not select an IPv4 source.")?;
        let rows = table!(GetUnicastIpAddressTable, MIB_UNICASTIPADDRESS_ROW);
        Ok((src, verify(index, &route, src, dst, &rows)?))
    }

    pub fn direct_route(peer: &str) -> Option<String> {
        let dst = peer.parse().ok()?;
        let index = best(dst).ok()?;
        direct(index, dst).ok()?;
        Some(format!("if{index}"))
    }

    fn duplex(index: u32) -> Option<bool> {
        let system = std::path::PathBuf::from(std::env::var_os("SystemRoot")?)
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        if !system.is_absolute() {
            return None;
        }
        let mut command = Command::new(system);
        command.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!("$a = Get-NetAdapter -InterfaceIndex {index} -ErrorAction Stop; '{{0}}|{{1}}' -f $a.FullDuplex, $a.CimInstanceProperties['MediaDuplexState'].Value"),
        ]);
        // live::output uses CREATE_NO_WINDOW and a bounded, drained stdout.
        parse_duplex(&output(&mut command, Duration::from_secs(5)).ok()?)
    }

    #[derive(Default)]
    pub struct Platform {
        duplex: OnceLock<Option<bool>>,
    }

    impl Backend for Platform {
        fn snapshot(&self, req: &Request) -> Result<Link> {
            let index = req
                .device
                .strip_prefix("if")
                .and_then(|s| s.parse::<u32>().ok())
                .filter(|i| *i != 0 && req.device == format!("if{i}"))
                .ok_or("Choose a Windows Ethernet adapter.")?;
            let full_duplex = *self.duplex.get_or_init(|| duplex(index));
            let mut row = MIB_IF_ROW2 {
                InterfaceIndex: index,
                ..Default::default()
            };
            // SAFETY: row initialized with the selected index and valid for this call.
            if unsafe { GetIfEntry2(&mut row) } != 0 {
                return Err("The selected adapter disappeared.".into());
            }
            let port = crate::connectivity::windows_adapters(&[row])
                .pop()
                .ok_or("Select a supported physical Ethernet adapter.")?;
            let speed = port["speed"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("Connect Ethernet and wait for a stable link speed.")?;
            strong_host(&table!(GetIpInterfaceTable, MIB_IPINTERFACE_ROW), index)?;
            let gateway = gateway(&table!(GetIpForwardTable2, MIB_IPFORWARD_ROW2), index)?;
            let (source, prefix) = direct(index, gateway)?;
            if req.full {
                let peer = req
                    .server
                    .parse()
                    .map_err(|_| "Choose a private IPv4 peer.")?;
                if direct(index, peer)? != (source, prefix) {
                    return Err("Gateway and peer must use the same Ethernet source.".into());
                }
            }
            Ok(Link {
                device: req.device.clone(),
                adapter: port["name"].as_str().unwrap_or_default().into(),
                identity: format!("{:x}", unsafe { row.InterfaceLuid.Value }),
                mtu: row.Mtu as usize,
                source,
                gateway,
                prefix,
                speed,
                full_duplex,
                rx_errors: Some(row.InErrors),
                tx_errors: Some(row.OutErrors),
                rx_packets: row.InUcastPkts.checked_add(row.InNUcastPkts),
                tx_packets: row.OutUcastPkts.checked_add(row.OutNUcastPkts),
            })
        }

        fn ping(&self, link: &Link) -> Result<Option<f64>> {
            let dst = u32::from_ne_bytes(link.gateway.octets());
            let payload = vec![0u8; link.payload_len()?];
            let options = IP_OPTION_INFORMATION {
                Ttl: 1,
                ..Default::default()
            };
            let mut buffer = EchoBuffer::default();
            // SAFETY: synchronous call (no event, APC or callback), buffers
            // live through completion, one close for every valid handle.
            let (count, status) = unsafe {
                let handle = IcmpCreateFile();
                if handle == INVALID_HANDLE_VALUE {
                    return Err("Windows could not open an ICMP handle.".into());
                }
                let count = IcmpSendEcho2Ex(
                    handle,
                    null_mut(),
                    None,
                    null(),
                    u32::from_ne_bytes(link.source.octets()),
                    dst,
                    payload.as_ptr().cast(),
                    payload.len() as u16,
                    &options,
                    (&raw mut buffer).cast(),
                    std::mem::size_of_val(&buffer) as u32,
                    1000,
                );
                let status = GetLastError();
                IcmpCloseHandle(handle);
                (count, status)
            };
            latency(dst, payload.len(), count, status, &buffer)
        }

        fn iperf(&self, link: &Link, peer: Ipv4Addr, reverse: bool) -> Result<Command> {
            let path = std::env::var_os("PATH").unwrap_or_default();
            let exe = std::env::split_paths(&path)
                .filter(|dir| dir.is_absolute())
                .map(|dir| dir.join("iperf3.exe"))
                .find(|file| file.is_file())
                .ok_or("Install iperf3.exe in a directory on PATH for Full tests.")?;
            Ok(transfer(&exe, link.source, peer, reverse))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: Ipv4Addr = Ipv4Addr::new(10, 1, 1, 2);
    const PEER: Ipv4Addr = Ipv4Addr::new(10, 1, 1, 3);

    #[test]
    fn accepts_boolean_or_ndis_duplex_while_rejecting_conflicts() {
        assert_eq!(parse_duplex(b"True|2\r\n"), Some(true));
        assert_eq!(parse_duplex(b"False|"), Some(false));
        assert_eq!(parse_duplex(b"|2"), Some(true));
        assert_eq!(parse_duplex(b"|1"), Some(false));
        for data in ["|0", "True|1", "False|2", "unexpected", "True|2\nTrue|2"] {
            assert_eq!(parse_duplex(data.as_bytes()), None);
        }
    }

    #[test]
    fn echo_timeout_is_distinct_from_invalid_reply_and_submillisecond_success() {
        use windows_sys::Win32::NetworkManagement::IpHelper::IP_REQ_TIMED_OUT;
        let dst = u32::from_ne_bytes(PEER.octets());
        let mut buffer = EchoBuffer::default();
        buffer.reply.Address = dst;
        buffer.reply.DataSize = MAX_PAYLOAD as u16;
        assert_eq!(latency(dst, MAX_PAYLOAD, 1, 0, &buffer), Ok(Some(0.0)));
        assert_eq!(
            latency(dst, MAX_PAYLOAD, 0, IP_REQ_TIMED_OUT, &buffer),
            Ok(None)
        );
        assert!(latency(dst, MAX_PAYLOAD, 0, 5, &buffer).is_err());
        assert!(latency(dst + 1, MAX_PAYLOAD, 1, 0, &buffer).is_err());
        buffer.reply.Status = IP_REQ_TIMED_OUT;
        assert_eq!(latency(dst, MAX_PAYLOAD, 1, 0, &buffer), Ok(None));
        buffer.reply.Status = 0;
        buffer.reply.DataSize = 1;
        assert!(latency(dst, MAX_PAYLOAD, 1, 0, &buffer).is_err());
    }

    fn direct() -> MIB_IPFORWARD_ROW2 {
        let mut row = MIB_IPFORWARD_ROW2 {
            InterfaceIndex: 4,
            NextHop: address(Ipv4Addr::UNSPECIFIED),
            ..Default::default()
        };
        row.DestinationPrefix.Prefix = address(Ipv4Addr::UNSPECIFIED);
        row
    }
    fn local() -> MIB_UNICASTIPADDRESS_ROW {
        MIB_UNICASTIPADDRESS_ROW {
            Address: address(SOURCE),
            InterfaceIndex: 4,
            OnLinkPrefixLength: 24,
            DadState: IpDadStatePreferred,
            ..Default::default()
        }
    }

    #[test]
    fn source_must_be_unique_preferred_and_on_the_wired_adapter() {
        let route = direct();
        let mut nic = local();
        assert_eq!(verify(4, &route, SOURCE, PEER, &[nic]), Ok(24));
        assert!(verify(4, &route, SOURCE, PEER, &[nic, nic]).is_err());
        assert!(verify(4, &route, SOURCE, PEER, &[]).is_err());
        nic.InterfaceIndex = 9;
        assert!(verify(4, &route, SOURCE, PEER, &[nic]).is_err());
        nic = local();
        nic.SkipAsSource = true;
        assert!(verify(4, &route, SOURCE, PEER, &[nic]).is_err());
        nic.Address = address(PEER);
        assert!(verify(4, &route, SOURCE, PEER, &[local(), nic]).is_err());
    }

    #[test]
    fn reject_wrong_interface_routed_endpoints_and_weak_host_fallback() {
        let mut route = direct();
        for dst in [
            SOURCE,
            Ipv4Addr::new(10, 1, 2, 3),
            Ipv4Addr::new(8, 8, 8, 8),
        ] {
            assert!(verify(4, &route, SOURCE, dst, &[local()]).is_err());
        }
        route.InterfaceIndex = 9;
        assert!(verify(4, &route, SOURCE, PEER, &[local()]).is_err());
        route.InterfaceIndex = 4;
        route.NextHop = address(Ipv4Addr::new(10, 1, 1, 1));
        assert!(verify(4, &route, SOURCE, PEER, &[local()]).is_err());
        let eth = MIB_IPINTERFACE_ROW {
            InterfaceIndex: 4,
            ..Default::default()
        };
        let wifi = MIB_IPINTERFACE_ROW {
            InterfaceIndex: 9,
            WeakHostSend: true,
            ..Default::default()
        };
        assert!(strong_host(&[eth], 4).is_ok());
        assert!(strong_host(&[eth, wifi], 4).is_err());
        let weak_rx = MIB_IPINTERFACE_ROW {
            WeakHostReceive: true,
            WeakHostSend: false,
            ..wifi
        };
        assert!(strong_host(&[eth, weak_rx], 4).is_err());
        assert!(strong_host(&[], 4).is_err());
    }

    #[test]
    fn gateway_must_be_a_single_private_default_for_selected_nic() {
        let mut row = direct();
        row.NextHop = address(PEER);
        assert_eq!(gateway(&[row], 4), Ok(PEER));
        assert!(gateway(&[row], 9).is_err());
        assert!(gateway(&[row, row], 4).is_err());
        row.NextHop = address(Ipv4Addr::new(8, 8, 8, 8));
        assert!(gateway(&[row], 4).is_err());
        row.NextHop = address(PEER);
        row.DestinationPrefix.PrefixLength = 24;
        assert!(gateway(&[row], 4).is_err());
    }

    #[test]
    fn both_transfer_directions_bind_the_selected_source() {
        for reverse in [false, true] {
            let cmd = transfer(std::path::Path::new("iperf3.exe"), SOURCE, PEER, reverse);
            let args = cmd
                .get_args()
                .map(|s| s.to_str().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(
                &args[..8],
                &["-4", "-B", "10.1.1.2", "-c", "10.1.1.3", "-t", "5", "-J"]
            );
            assert_eq!(args.contains(&"-R"), reverse);
        }
    }
}
