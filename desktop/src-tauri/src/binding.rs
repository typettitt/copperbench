//! Test-only Linux UDP preparation. There is no connect or send operation.
//! Route and interface snapshots can go stale. A future caller must monitor
//! the link and recheck the route before reporting any measurement.
use crate::{linux::Adapter, route::verified_gateway};
use std::{
    io::{self, Error, ErrorKind},
    net::{Ipv4Addr, SocketAddrV4},
};

// Keep the syscall boundary small enough to test permission failures and
// mismatched readbacks without opening a socket or touching a real interface.
trait LocalUdp {
    fn bind_interface(&mut self, name: &[u8]) -> io::Result<()>;
    fn bind_address(&mut self, addr: SocketAddrV4) -> io::Result<()>;
    fn interface(&self) -> io::Result<Option<Vec<u8>>>;
    fn address(&self) -> io::Result<Option<SocketAddrV4>>;
}

/// Pair an indexed sysfs observation with a successful, unforced lookup
/// of this peer. Never use a cached lookup for the post-bind observation.
pub struct Snapshot {
    pub ifindex: u32,
    pub adapter: Adapter,
    pub route: Vec<u8>,
}

impl Snapshot {
    fn verify(&self, source: Ipv4Addr, destination: Ipv4Addr) -> io::Result<()> {
        let gateway = verified_gateway(&self.route, &self.adapter, source, destination)
            .map_err(|e| Error::new(ErrorKind::InvalidData, e.to_string()))?;
        if self.ifindex == 0
            || self.adapter.speed_mbps.is_none_or(|speed| speed == 0)
            || self.adapter.full_duplex != Some(true)
        {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "Unverified full-duplex Ethernet link",
            ));
        }
        if gateway.is_some() {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "Direct peer route unconfirmed",
            ));
        }
        Ok(())
    }
}

/// Any failure drops the socket without retrying unbound. These two checks
/// cannot detect an intervening route change that has already reverted.
fn prepare<S: LocalUdp>(
    selected: &Snapshot,
    source: Ipv4Addr,
    destination: Ipv4Addr,
    refresh: impl FnOnce() -> io::Result<Snapshot>,
    open: impl FnOnce() -> io::Result<S>,
) -> io::Result<S> {
    // Linux IFNAMSIZ includes the terminating NUL. Reject names that the
    // kernel could truncate, and never allow an empty name to remove a binding.
    let name = selected.adapter.dev.as_bytes();
    if !(1..=15).contains(&name.len())
        || name.contains(&0)
        || !source.is_private()
        || !destination.is_private()
    {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "Invalid interface or private endpoint",
        ));
    }
    selected.verify(source, destination)?;

    let mut socket = open()?;
    socket.bind_interface(name)?;
    socket.bind_address(SocketAddrV4::new(source, 0))?;
    if socket.interface()?.as_deref() != Some(name) {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "Interface binding unconfirmed",
        ));
    }
    if !socket
        .address()?
        .is_some_and(|local| *local.ip() == source && local.port() != 0)
    {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "Source binding unconfirmed",
        ));
    }
    let current = refresh()?;
    current.verify(source, destination)?;
    let before = &selected.adapter;
    let after = &current.adapter;
    if selected.ifindex != current.ifindex
        || before.dev != after.dev
        || before.driver != after.driver
        || before.speed_mbps != after.speed_mbps
    {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "Ethernet link changed during binding",
        ));
    }
    Ok(socket)
}

#[cfg(target_os = "linux")]
impl LocalUdp for socket2::Socket {
    fn bind_interface(&mut self, name: &[u8]) -> io::Result<()> {
        self.bind_device(Some(name))
    }

    fn bind_address(&mut self, addr: SocketAddrV4) -> io::Result<()> {
        self.bind(&addr.into())
    }

    fn interface(&self) -> io::Result<Option<Vec<u8>>> {
        self.device()
    }

    fn address(&self) -> io::Result<Option<SocketAddrV4>> {
        Ok(self.local_addr()?.as_socket_ipv4())
    }
}

#[cfg(target_os = "linux")]
pub fn prepare_udp(
    selected: &Snapshot,
    source: Ipv4Addr,
    destination: Ipv4Addr,
    refresh: impl FnOnce() -> io::Result<Snapshot>,
) -> io::Result<socket2::Socket> {
    use socket2::{Domain, Protocol, Socket, Type};
    prepare(selected, source, destination, refresh, || {
        Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: Ipv4Addr = Ipv4Addr::new(10, 42, 0, 3);
    const PEER: Ipv4Addr = Ipv4Addr::new(10, 42, 0, 2);
    const ROUTE: &[u8] = br#"[{"dst":"10.42.0.2","dev":"eth0","prefsrc":"10.42.0.3"}]"#;

    fn ethernet() -> Snapshot {
        Snapshot {
            ifindex: 2,
            route: ROUTE.to_vec(),
            adapter: Adapter {
                dev: "eth0".into(),
                driver: "bcmgenet".into(),
                operstate: "up".into(),
                carrier: Some(true),
                speed_mbps: Some(1000),
                full_duplex: Some(true),
                rx_errors: None,
                tx_errors: None,
                rx_packets: None,
                tx_packets: None,
            },
        }
    }

    #[derive(Debug, Default)]
    enum Fault {
        #[default]
        None,
        Denied,
        AddressInUse,
        NoDevice,
        WrongDevice,
        UnknownAddress,
        WrongAddress,
        ZeroPort,
        ReadError,
    }

    #[derive(Debug, Default)]
    struct Fake {
        fault: Fault,
        bound: bool,
    }

    impl LocalUdp for Fake {
        fn bind_interface(&mut self, name: &[u8]) -> io::Result<()> {
            assert_eq!(name, b"eth0");
            assert!(!self.bound);
            if matches!(self.fault, Fault::Denied) {
                return Err(ErrorKind::PermissionDenied.into());
            }
            self.bound = true;
            Ok(())
        }

        fn bind_address(&mut self, addr: SocketAddrV4) -> io::Result<()> {
            assert!(self.bound);
            assert_eq!(addr, SocketAddrV4::new(SOURCE, 0));
            if matches!(self.fault, Fault::AddressInUse) {
                return Err(ErrorKind::AddrInUse.into());
            }
            Ok(())
        }

        fn interface(&self) -> io::Result<Option<Vec<u8>>> {
            Ok(match self.fault {
                Fault::NoDevice => None,
                Fault::WrongDevice => Some(b"wlan0".to_vec()),
                _ => Some(b"eth0".to_vec()),
            })
        }

        fn address(&self) -> io::Result<Option<SocketAddrV4>> {
            Ok(match self.fault {
                Fault::ReadError => return Err(ErrorKind::PermissionDenied.into()),
                Fault::UnknownAddress => None,
                Fault::WrongAddress => Some(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 4321)),
                Fault::ZeroPort => Some(SocketAddrV4::new(SOURCE, 0)),
                _ => Some(SocketAddrV4::new(SOURCE, 4321)),
            })
        }
    }

    #[test]
    fn requires_exact_interface_and_local_source_readback() {
        assert!(
            prepare(
                &ethernet(),
                SOURCE,
                PEER,
                || Ok(ethernet()),
                || Ok(Fake::default())
            )
            .unwrap()
            .bound
        );
        for fault in [
            Fault::Denied,
            Fault::AddressInUse,
            Fault::NoDevice,
            Fault::WrongDevice,
            Fault::UnknownAddress,
            Fault::WrongAddress,
            Fault::ZeroPort,
            Fault::ReadError,
        ] {
            let bad = prepare(
                &ethernet(),
                SOURCE,
                PEER,
                || panic!("unexpected refresh before binding confirmed"),
                || {
                    Ok(Fake {
                        fault,
                        bound: false,
                    })
                },
            );
            assert!(bad.is_err(), "unexpected socket: {bad:?}");
        }
    }

    #[test]
    fn rejects_fallback_and_invalid_input_before_socket_creation() {
        let reject = |selected: &Snapshot, peer| {
            prepare(
                selected,
                SOURCE,
                peer,
                || panic!("unexpected refresh"),
                || -> io::Result<Fake> { panic!("unexpected socket creation") },
            )
            .unwrap_err()
            .kind()
        };
        let mut selected = ethernet();
        assert_eq!(
            reject(&selected, Ipv4Addr::LOCALHOST),
            ErrorKind::InvalidInput
        );
        for name in ["", "eth0\0extra", "1234567890123456"] {
            selected.adapter.dev = name.into();
            assert_eq!(reject(&selected, PEER), ErrorKind::InvalidInput);
        }
        let mut selected = ethernet();
        for route in [
            r#"[{"dst":"10.42.0.2","dev":"wlan0","prefsrc":"10.42.0.3"}]"#,
            r#"[{"dst":"10.42.0.2","dev":"eth0","prefsrc":"10.42.0.3","gateway":"10.42.0.1"}]"#,
        ] {
            selected.route = route.as_bytes().to_vec();
            assert_eq!(reject(&selected, PEER), ErrorKind::InvalidData);
        }
        let invalid: [fn(&mut Snapshot); 4] = [
            |s| s.ifindex = 0,
            |s| s.adapter.speed_mbps = None,
            |s| s.adapter.full_duplex = None,
            |s| s.adapter.carrier = Some(false),
        ];
        for change in invalid {
            let mut selected = ethernet();
            change(&mut selected);
            assert_eq!(reject(&selected, PEER), ErrorKind::InvalidData);
        }
    }

    #[test]
    fn post_bind_observation_must_confirm_the_same_direct_path() {
        let check = |fresh| prepare(&ethernet(), SOURCE, PEER, || fresh, || Ok(Fake::default()));
        let mut healthy = ethernet();
        healthy.adapter.rx_packets = Some(123);
        healthy.route =
            br#"[{"dev":"eth0","uid":1000,"prefsrc":"10.42.0.3","dst":"10.42.0.2"}]"#.to_vec();
        assert!(check(Ok(healthy)).is_ok());

        let error = check(Err(ErrorKind::TimedOut.into())).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TimedOut);
        for route in [
            "[]",
            r#"[{"dst":"10.42.0.2","dev":"wlan0","prefsrc":"10.42.0.3"}]"#,
            r#"[{"dst":"10.42.0.2","dev":"eth0","prefsrc":"10.42.0.4"}]"#,
            r#"[{"dst":"10.42.0.2","dev":"eth0","prefsrc":"10.42.0.3","gateway":"10.42.0.1"}]"#,
        ] {
            let mut changed = ethernet();
            changed.route = route.as_bytes().to_vec();
            assert!(check(Ok(changed)).is_err(), "{route}");
        }
        let changes: [fn(&mut Snapshot); 6] = [
            |s| s.ifindex = 3,
            |s| s.adapter.driver = "r8152".into(),
            |s| s.adapter.carrier = None,
            |s| s.adapter.operstate = "down".into(),
            |s| s.adapter.speed_mbps = Some(100),
            |s| s.adapter.full_duplex = Some(false),
        ];
        for change in changes {
            let mut fresh = ethernet();
            change(&mut fresh);
            assert!(check(Ok(fresh)).is_err());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn native_entry_rejects_missing_route_before_open() {
        assert_eq!(
            prepare_udp(
                &Snapshot {
                    route: b"[]".to_vec(),
                    ..ethernet()
                },
                SOURCE,
                PEER,
                || panic!("unexpected refresh")
            )
            .unwrap_err()
            .kind(),
            ErrorKind::InvalidData
        );
    }

    // Explicit opt-in for hosts that permit SO_BINDTODEVICE. This exercises
    // the kernel API only. The route guard rejects loopback in normal use.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a Linux host that allows loopback device binding"]
    fn loopback_binding_readback() -> io::Result<()> {
        use socket2::{Domain, Protocol, Socket, Type};
        let mut socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        socket.bind_interface(b"lo")?;
        socket.bind_address(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))?;
        assert_eq!(socket.interface()?.as_deref(), Some(b"lo".as_slice()));
        let address = socket.address()?.expect("expected an IPv4 socket");
        assert_eq!(*address.ip(), Ipv4Addr::LOCALHOST);
        assert_ne!(address.port(), 0);
        Ok(())
    }
}
