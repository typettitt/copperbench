//! Linux live checks. Resolve routes without an interface override, then bind
//! both the device and source on the actual measurement sockets.
use crate::{
    engine::{Request, Result},
    linux::indexed_snapshot,
    live::{Backend, Link, direct_host, output},
    route::verify_route,
};
use serde_json::Value;
use std::{
    net::Ipv4Addr,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

pub struct Platform;
const SYSFS: &str = "/sys/class/net";
const ROUTE_ERROR: &str = "Cannot confirm a direct route on the selected Ethernet adapter.";
const DEVICE_ERROR: &str = "Reconnect the selected wired Ethernet adapter.";

fn ip(start: Instant, args: &[&str]) -> Result<Vec<u8>> {
    let binary = ["/usr/sbin/ip", "/usr/bin/ip", "/sbin/ip", "/bin/ip"]
        .into_iter()
        .find(|name| Path::new(name).is_file())
        .ok_or("Install iproute2 for live tests.")?;
    // The session checks cancellation between snapshots. Bound the entire
    // sequence of local lookups, not each command separately.
    let timeout = Duration::from_secs(1)
        .checked_sub(start.elapsed())
        .ok_or("Ethernet route inspection timed out.")?;
    output(
        Command::new(binary)
            .env_clear()
            .args(["-j", "-4"])
            .args(args),
        timeout,
    )
}

fn address(v: &Value) -> Result<Ipv4Addr> {
    v.as_str()
        .and_then(|a| a.parse::<Ipv4Addr>().ok())
        .filter(Ipv4Addr::is_private)
        .ok_or_else(|| ROUTE_ERROR.into())
}

fn gateway(routes: &[u8], dev: &str) -> Result<Ipv4Addr> {
    let rows: Vec<Value> = serde_json::from_slice(routes).map_err(|_| ROUTE_ERROR)?;
    let mut defaults = rows
        .iter()
        .filter(|r| r["dev"] == dev && r["dst"] == "default");
    let one = defaults
        .next()
        .ok_or("No IPv4 gateway on this Ethernet adapter.")?;
    if defaults.next().is_some() {
        return Err("Multiple IPv4 gateways on this Ethernet adapter.".into());
    }
    if one.get("type").is_some_and(|kind| kind != "unicast")
        || one
            .get("flags")
            .is_some_and(|flags| !flags.as_array().is_some_and(Vec::is_empty))
        || one.get("nexthops").is_some()
    {
        return Err(ROUTE_ERROR.into());
    }
    address(&one["gateway"])
}

fn prefix(info: &[u8], dev: &str, index: u32, source: Ipv4Addr) -> Result<u8> {
    let [port]: [Value; 1] = serde_json::from_slice(info).map_err(|_| ROUTE_ERROR)?;
    if port["ifindex"] != index || port["ifname"] != dev {
        return Err(DEVICE_ERROR.into());
    }
    let mut matching = port["addr_info"]
        .as_array()
        .ok_or(ROUTE_ERROR)?
        .iter()
        .filter(|a| {
            a["family"] == "inet" && a["scope"] == "global" && a["local"] == source.to_string()
        });
    let bits = matching.next().ok_or(ROUTE_ERROR)?["prefixlen"]
        .as_u64()
        .filter(|n| *n <= 32)
        .ok_or(ROUTE_ERROR)?;
    if matching.next().is_some() {
        return Err(ROUTE_ERROR.into());
    }
    Ok(bits as u8)
}

fn mtu(path: &Path) -> Result<usize> {
    std::fs::read_to_string(path.join("mtu"))
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .filter(|n| *n >= 576)
        .ok_or_else(|| "Cannot determine Ethernet MTU.".into())
}

fn inspect(
    root: &Path,
    dev: &str,
    peer: Option<Ipv4Addr>,
    query: impl Fn(&[&str]) -> Result<Vec<u8>>,
) -> Result<Link> {
    if !(1..=15).contains(&dev.len())
        || !dev.starts_with(|c: char| c.is_ascii_alphanumeric())
        || !dev
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
    {
        return Err(DEVICE_ERROR.into());
    }
    let path = root.join(dev);
    let (index, adapter) = indexed_snapshot(&path).ok_or(DEVICE_ERROR)?;
    let speed = adapter
        .speed_mbps
        .ok_or("Cannot confirm negotiated Ethernet speed.")?;
    let gateway = gateway(&query(&["route", "show", "default"])?, dev)?;
    let lookup = |host: Ipv4Addr| query(&["route", "get", &host.to_string()]);
    let route = lookup(gateway)?;
    let [entry]: [Value; 1] = serde_json::from_slice(&route).map_err(|_| ROUTE_ERROR)?;
    let source = address(&entry["prefsrc"])?;
    let prefix = prefix(
        &query(&["address", "show", "dev", dev])?,
        dev,
        index,
        source,
    )?;
    let direct = |host, raw: &[u8]| -> Result<()> {
        if !direct_host(source, prefix, host) {
            return Err(ROUTE_ERROR.into());
        }
        verify_route(raw, &adapter, source, host).map_err(|e| e.to_string())?;
        let [route]: [Value; 1] = serde_json::from_slice(raw).map_err(|_| ROUTE_ERROR)?;
        if route.get("gateway").is_some() {
            return Err(ROUTE_ERROR.into());
        }
        Ok(())
    };
    direct(gateway, &route)?;
    if let Some(host) = peer {
        direct(host, &lookup(host)?)?;
    }
    Ok(Link {
        device: dev.to_owned(),
        adapter: adapter.driver,
        identity: index.to_string(),
        mtu: mtu(&path)?,
        source,
        gateway,
        prefix,
        speed,
        full_duplex: adapter.full_duplex,
        rx_packets: adapter.rx_packets,
        tx_packets: adapter.tx_packets,
        rx_errors: adapter.rx_errors,
        tx_errors: adapter.tx_errors,
    })
}

pub fn direct_route(peer: &str) -> Option<String> {
    let peer = peer.parse::<Ipv4Addr>().ok().filter(Ipv4Addr::is_private)?;
    let start = Instant::now();
    let raw = ip(start, &["route", "get", &peer.to_string()]).ok()?;
    let [route]: [Value; 1] = serde_json::from_slice(&raw).ok()?;
    let dev = route["dev"].as_str()?;
    Some(
        inspect(Path::new(SYSFS), dev, Some(peer), |args| ip(start, args))
            .ok()?
            .device,
    )
}

impl Backend for Platform {
    fn snapshot(&self, req: &Request) -> Result<Link> {
        let peer = if req.full {
            Some(
                req.server
                    .parse::<Ipv4Addr>()
                    .ok()
                    .filter(Ipv4Addr::is_private)
                    .ok_or(ROUTE_ERROR)?,
            )
        } else {
            None
        };
        let start = Instant::now();
        inspect(Path::new(SYSFS), &req.device, peer, |args| ip(start, args))
    }

    fn ping(&self, link: &Link) -> Result<Option<f64>> {
        #[cfg(target_os = "linux")]
        {
            echo(link)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = link;
            Err("Linux ICMP sockets require Linux.".into())
        }
    }

    fn iperf(&self, link: &Link, peer: Ipv4Addr, reverse: bool) -> Result<Command> {
        // Prefer the distribution binary, then allow user-local installations.
        // Never resolve executables against the process working directory.
        let path = std::env::var_os("PATH").unwrap_or_default();
        let binary = ["/usr/bin", "/usr/local/bin"]
            .into_iter()
            .map(std::path::PathBuf::from)
            .chain(std::env::split_paths(&path).filter(|dir| dir.is_absolute()))
            .map(|dir| dir.join("iperf3"))
            .find(|file| file.is_file())
            .ok_or("Install iPerf3 with --bind-dev support for Full tests.")?;
        transfer_command(&binary, link, peer, reverse)
    }
}

fn transfer_command(binary: &Path, link: &Link, peer: Ipv4Addr, reverse: bool) -> Result<Command> {
    if !direct_host(link.source, link.prefix, peer) {
        return Err(ROUTE_ERROR.into());
    }
    let mut cmd = Command::new(binary);
    cmd.env_clear()
        .args(["-4", "-c"])
        .arg(peer.to_string())
        .arg("-B")
        .arg(link.source.to_string())
        .arg("--bind-dev")
        .arg(&link.device)
        .args(["-t", "5", "-J", "--connect-timeout", "3000"]);
    if reverse {
        cmd.arg("-R");
    }
    Ok(cmd)
}

#[cfg(target_os = "linux")]
fn echo(link: &Link) -> Result<Option<f64>> {
    use socket2::{Domain, Protocol, Socket, Type};
    use std::{
        io::{ErrorKind, Read},
        net::SocketAddrV4,
    };
    const BIND: &str =
        "Cannot bind ICMP to the selected Ethernet adapter. Check Linux ping permissions.";
    if !direct_host(link.source, link.prefix, link.gateway) {
        return Err(ROUTE_ERROR.into());
    }
    let path = Path::new(SYSFS).join(&link.device);
    let mtu = mtu(&path)?;
    let mut socket =
        Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::ICMPV4)).map_err(|_| BIND)?;
    socket
        .bind_device(Some(link.device.as_bytes()))
        .map_err(|_| BIND)?;
    socket
        .bind(&SocketAddrV4::new(link.source, 0).into())
        .map_err(|_| BIND)?;
    socket.set_ttl_v4(1).map_err(|_| BIND)?;
    socket
        .connect(&SocketAddrV4::new(link.gateway, 0).into())
        .map_err(|_| BIND)?;
    let local = socket
        .local_addr()
        .map_err(|_| BIND)?
        .as_socket_ipv4()
        .ok_or(BIND)?;
    if *local.ip() != link.source
        || socket.device().map_err(|_| BIND)?.as_deref() != Some(link.device.as_bytes())
    {
        return Err(BIND.into());
    }
    let (index, adapter) = indexed_snapshot(&path).ok_or(DEVICE_ERROR)?;
    if index.to_string() != link.identity
        || mtu != link.mtu
        || adapter.speed_mbps != Some(link.speed)
        || adapter.full_duplex != link.full_duplex
    {
        return Err(DEVICE_ERROR.into());
    }
    // A new Linux ping socket per request assigns its own echo identifier and
    // computes the ICMP checksum. Verify the sender explicitly because Linux
    // can demultiplex ICMP replies by identifier, local address and device.
    let mut packet = vec![0u8; link.payload_len()? + 8];
    packet[0] = 8;
    packet[4..6].copy_from_slice(&local.port().to_be_bytes());
    packet[7] = 1;
    socket
        .set_write_timeout(Some(Duration::from_millis(200)))
        .map_err(|_| BIND)?;
    let start = Instant::now();
    if socket
        .send(&packet)
        .map_err(|_| "Cannot send the bound Ethernet ping.")?
        != packet.len()
    {
        return Err("Incomplete Ethernet ping.".into());
    }
    let Some(remaining) = Duration::from_secs(1).checked_sub(start.elapsed()) else {
        return Ok(None);
    };
    socket.set_read_timeout(Some(remaining)).map_err(|_| BIND)?;
    let sender = match socket.peek_sender() {
        Ok(addr) => addr.as_socket_ipv4(),
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            return Ok(None);
        }
        _ => None,
    };
    let elapsed = start.elapsed();
    socket.set_nonblocking(true).map_err(|_| BIND)?;
    let mut reply = [0u8; 1500];
    if sender.is_some_and(|addr| *addr.ip() == link.gateway)
        && socket
            .read(&mut reply)
            .is_ok_and(|n| matches_echo(&packet, &reply[..n]))
    {
        return Ok(Some(elapsed.as_secs_f64() * 1000.0));
    }
    Err("Could not verify the Ethernet gateway reply.".into())
}

// Type and checksum change on reply. The identifier, sequence and payload
// must come back unchanged.
fn matches_echo(sent: &[u8], reply: &[u8]) -> bool {
    reply.len() >= 8 && reply[..2] == [0, 0] && sent.get(4..) == Some(&reply[4..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{fs, os::unix::fs::symlink};
    const PEER: Ipv4Addr = Ipv4Addr::new(10, 42, 0, 2);

    #[test]
    fn accepts_only_matching_echo_replies() {
        let sent = [8, 0, 0, 0, 12, 34, 0, 1, 55];
        let reply = [0, 0, 9, 7, 12, 34, 0, 1, 55];
        assert!(matches_echo(&sent, &reply));
        assert!(!matches_echo(&sent, &reply[..7]));
        for index in [0, 1, 4, 7, 8] {
            let mut changed = reply;
            changed[index] ^= 1;
            assert!(!matches_echo(&sent, &changed));
        }
    }

    fn port() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let dev = tmp.path().join("eth0");
        fs::create_dir_all(dev.join("device")).unwrap();
        fs::create_dir(dev.join("statistics")).unwrap();
        symlink("/sys/bus/usb", dev.join("device/subsystem")).unwrap();
        symlink("/sys/bus/usb/drivers/r8152", dev.join("device/driver")).unwrap();
        for (file, value) in [
            ("ifindex", "3"),
            ("iflink", "3"),
            ("type", "1"),
            ("mtu", "1500"),
            ("operstate", "up"),
            ("carrier", "1"),
            ("speed", "1000"),
            ("duplex", "full"),
            ("statistics/rx_packets", "100"),
            ("statistics/tx_errors", "0"),
        ] {
            fs::write(dev.join(file), value).unwrap();
        }
        tmp
    }

    fn reply(args: &[&str]) -> Value {
        match args {
            ["route", "show", "default"] => {
                json!([{"dev":"wlan0","dst":"default","gateway":"10.10.0.1"},{"dev":"eth0","dst":"default","gateway":"10.42.0.1"}])
            }
            ["route", "get", host] => {
                json!([{"dst":host,"dev":"eth0","prefsrc":"10.42.0.3","flags":[],"uid":1000,"cache":[]}])
            }
            ["address", "show", "dev", "eth0"] => {
                json!([{"ifindex":3,"ifname":"eth0","addr_info":[{"family":"inet","local":"10.42.0.3","scope":"global","prefixlen":24}]}])
            }
            _ => panic!("unexpected iproute2 query"),
        }
    }

    #[test]
    fn inspection_and_bound_transfer_arguments() {
        let tmp = port();
        let quick = inspect(tmp.path(), "eth0", None, |args| {
            assert_ne!(args, ["route", "get", "10.42.0.2"]);
            Ok(reply(args).to_string().into_bytes())
        })
        .unwrap();
        assert_eq!(quick.rx_packets, Some(100));
        assert_eq!(quick.tx_errors, Some(0));
        assert_eq!(quick.rx_errors, None);
        let link = inspect(tmp.path(), "eth0", Some(PEER), |args| {
            Ok(reply(args).to_string().into_bytes())
        })
        .unwrap();
        for reverse in [true, false] {
            let cmd = transfer_command(Path::new("/usr/bin/iperf3"), &link, PEER, reverse).unwrap();
            let args: Vec<_> = cmd.get_args().map(|a| a.to_str().unwrap()).collect();
            assert!(args.windows(2).any(|w| w == ["--bind-dev", "eth0"]));
            assert!(args.windows(2).any(|w| w == ["-B", "10.42.0.3"]));
            assert_eq!(args.contains(&"-R"), reverse);
        }
        assert!(
            transfer_command(
                Path::new("unused"),
                &link,
                Ipv4Addr::new(10, 43, 0, 1),
                false
            )
            .is_err()
        );
    }

    #[test]
    fn rejects_stale_defaults_and_detects_mtu_change() {
        let invalid =
            json!([{"dev":"eth0","dst":"default","gateway":"10.42.0.1","flags":["linkdown"]}]);
        assert!(gateway(&serde_json::to_vec(&invalid).unwrap(), "eth0").is_err());
        let tmp = port();
        let read = || {
            inspect(tmp.path(), "eth0", None, |args| {
                Ok(reply(args).to_string().into_bytes())
            })
        };
        let before = read().unwrap();
        let path = tmp.path().join("eth0/mtu");
        fs::write(&path, "1400").unwrap();
        assert_ne!(before.mtu, read().unwrap().mtu);
        assert_eq!(read().unwrap().payload_len().unwrap(), 1372);
        fs::write(&path, "575").unwrap();
        assert!(read().is_err());
    }

    #[test]
    fn refuses_fallback_routed_peer_changed_index_or_unsafe_device() {
        let tmp = port();
        for (query, key, value) in [
            ("10.42.0.1", "dev", json!("wlan0")),
            ("10.42.0.2", "dev", json!("wlan0")),
            ("10.42.0.2", "gateway", json!("10.42.0.1")),
            ("10.42.0.2", "prefsrc", json!("10.42.0.4")),
            ("eth0", "ifindex", json!(4)),
        ] {
            let result = inspect(tmp.path(), "eth0", Some(PEER), |args| {
                let mut response = reply(args);
                if args.last() == Some(&query) {
                    response[0][key] = value.clone();
                }
                Ok(response.to_string().into_bytes())
            });
            assert!(result.is_err());
        }
        for dev in ["../eth0", "-d", "..", ""] {
            assert!(inspect(tmp.path(), dev, None, |_| unreachable!()).is_err());
        }
        assert!(direct_route("example.invalid").is_none());
        assert!(direct_route("192.0.2.1").is_none());
        assert!(
            Platform
                .snapshot(&Request {
                    device: "../".into(),
                    server: String::new(),
                    full: false,
                    label: String::new(),
                    peer: None,
                    target: 1000,
                    scenario: String::new(),
                    reference_id: None
                })
                .is_err()
        );
    }
}
