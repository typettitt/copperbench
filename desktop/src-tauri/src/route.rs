//! Offline checks for Linux iproute2 route lookups.
use crate::linux::Adapter;
use std::{fmt, net::Ipv4Addr};

#[derive(Debug, PartialEq, Eq)]
pub enum RouteError {
    LinkUnavailable,
    InvalidEndpoint,
    Unverified,
    WrongDestination,
    WrongInterface,
    WrongSource,
}

impl fmt::Display for RouteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::LinkUnavailable => "The selected adapter has no confirmed active link.",
            Self::InvalidEndpoint => "Choose distinct unicast IPv4 addresses.",
            Self::Unverified => "Could not verify a single unicast route.",
            Self::WrongDestination => "The route returned a different destination.",
            Self::WrongInterface => "The route uses a different network interface.",
            Self::WrongSource => "The route uses a different source address.",
        })
    }
}

/// Check stdout of a successful `ip -j -4 route get <destination>` against a
/// freshly discovered wired adapter. Do not force `from` or `oif`: that would
/// conceal fallback routes. A snapshot does not bind any later sockets.
pub fn verify_route(
    stdout: &[u8],
    selected: &Adapter,
    source: Ipv4Addr,
    destination: Ipv4Addr,
) -> Result<(), RouteError> {
    verified_gateway(stdout, selected, source, destination).map(|_| ())
}

/// Return the validated next hop so peer measurements can additionally
/// require a direct route without narrowing the read-only MCP route check.
pub(crate) fn verified_gateway(
    stdout: &[u8],
    selected: &Adapter,
    source: Ipv4Addr,
    destination: Ipv4Addr,
) -> Result<Option<Ipv4Addr>, RouteError> {
    use RouteError::*;

    // Support only ordinary resolved unicast replies. Unknown fields (including
    // multipath, errors and source overrides), duplicate keys, and any route
    // or cache flags must fail closed.
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Route {
        dst: Ipv4Addr,
        dev: String,
        prefsrc: Ipv4Addr,
        #[serde(rename = "type")]
        _kind: Option<String>,
        #[serde(default, rename = "uid")]
        _uid: u32,
        #[serde(default, rename = "flags")]
        _flags: [String; 0],
        #[serde(default, rename = "cache")]
        _cache: [String; 0],
        gateway: Option<Ipv4Addr>,
    }

    fn unicast(ip: Ipv4Addr) -> bool {
        !matches!(ip.octets()[0], 0 | 127 | 224..=255)
    }

    if selected.dev.is_empty() || selected.operstate != "up" || selected.carrier != Some(true) {
        return Err(LinkUnavailable);
    }
    if !unicast(source) || !unicast(destination) || source == destination {
        return Err(InvalidEndpoint);
    }
    // Serde also accepts positional arrays for structs, and null for an
    // optional field. Require the iproute2 object shape first, then deserialize
    // the original bytes so duplicate keys cannot silently overwrite a route.
    let [object]: [serde_json::Map<String, serde_json::Value>; 1] =
        serde_json::from_slice(stdout).map_err(|_| Unverified)?;
    if object.get("type").is_some_and(|v| v != "unicast")
        || object.get("gateway").is_some_and(|v| v.is_null())
    {
        return Err(Unverified);
    }
    let [route]: [Route; 1] = serde_json::from_slice(stdout).map_err(|_| Unverified)?;
    if route.dst != destination {
        return Err(WrongDestination);
    }
    if route.dev != selected.dev {
        return Err(WrongInterface);
    }
    if route.prefsrc != source {
        return Err(WrongSource);
    }
    if route.gateway.is_some_and(|ip| !unicast(ip) || ip == source) {
        return Err(Unverified);
    }
    Ok(route.gateway)
}

#[cfg(test)]
mod tests {
    use super::{RouteError::*, *};
    use serde_json::{Value, json};

    fn adapter() -> Adapter {
        Adapter {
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
        }
    }

    const SOURCE: Ipv4Addr = Ipv4Addr::new(10, 42, 0, 3);
    const DEST: Ipv4Addr = Ipv4Addr::new(10, 42, 0, 2);

    fn reply() -> Value {
        json!([{"dst": "10.42.0.2", "dev": "eth0", "prefsrc": "10.42.0.3",
                "flags": [], "uid": 1000, "cache": []}])
    }

    fn check(data: Value) -> Result<(), RouteError> {
        verify_route(
            &serde_json::to_vec(&data).unwrap(),
            &adapter(),
            SOURCE,
            DEST,
        )
    }

    #[test]
    fn direct_and_routed_unicast_match() {
        let mut data = reply();
        assert_eq!(check(data.clone()), Ok(()));
        data[0]["type"] = json!("unicast");
        data[0]["gateway"] = json!("10.42.0.1");
        assert_eq!(check(data), Ok(()));
    }

    #[test]
    fn wifi_fallback_and_stale_addresses_are_rejected() {
        for (field, value, error) in [
            ("dev", "wlan0", WrongInterface),
            ("dev", "eth0.1", WrongInterface),
            ("prefsrc", "10.42.0.4", WrongSource),
            ("dst", "10.42.0.5", WrongDestination),
        ] {
            let mut data = reply();
            data[0][field] = json!(value);
            assert_eq!(check(data), Err(error));
        }
        let mut nic = adapter();
        for (state, carrier) in [("down", Some(true)), ("up", None), ("up", Some(false))] {
            nic.operstate = state.into();
            nic.carrier = carrier;
            assert_eq!(
                verify_route(&serde_json::to_vec(&reply()).unwrap(), &nic, SOURCE, DEST),
                Err(LinkUnavailable)
            );
        }
    }

    #[test]
    fn reject_self_routes_and_invalid_endpoints() {
        let bytes = serde_json::to_vec(&reply()).unwrap();
        for (src, dst) in [
            (SOURCE, SOURCE),
            (Ipv4Addr::UNSPECIFIED, DEST),
            (Ipv4Addr::LOCALHOST, DEST),
            (SOURCE, Ipv4Addr::BROADCAST),
            (SOURCE, Ipv4Addr::new(224, 0, 0, 1)),
        ] {
            assert_eq!(
                verify_route(&bytes, &adapter(), src, dst),
                Err(InvalidEndpoint)
            );
        }
    }

    #[test]
    fn ambiguous_or_incomplete_lookup_never_verifies() {
        let row = &reply()[0];
        for data in [
            json!([]),
            json!([row, row]),
            row.clone(),
            json!([[
                "10.42.0.2",
                "eth0",
                "10.42.0.3",
                "unicast",
                1000,
                [],
                [],
                null
            ]]),
        ] {
            assert_eq!(check(data), Err(Unverified));
        }
        for field in ["dev", "dst", "prefsrc"] {
            let mut data = reply();
            data[0].as_object_mut().unwrap().remove(field);
            assert_eq!(check(data), Err(Unverified));
        }
        for (key, value) in [
            ("type", Value::Null),
            ("gateway", Value::Null),
            ("type", json!("local")),
            ("type", json!("unreachable")),
            ("flags", json!(["linkdown"])),
            ("cache", json!(["redirected"])),
            ("nexthops", json!([{"dev":"wlan0"}])),
            ("from", json!("10.42.0.4")),
            ("gateway", json!("0.0.0.0")),
            ("prefsrc", json!("::1")),
        ] {
            let mut data = reply();
            data[0][key] = value;
            assert_eq!(check(data), Err(Unverified));
        }
        for bytes in [
            b"[".as_slice(),
            br#"[{"dst":"10.42.0.2","dev":"wlan0","dev":"eth0","prefsrc":"10.42.0.3"}]"#,
        ] {
            assert_eq!(
                verify_route(bytes, &adapter(), SOURCE, DEST),
                Err(Unverified)
            );
        }
    }
}
