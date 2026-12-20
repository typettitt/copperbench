use serde_json::Value;
#[cfg(any(test, target_os = "linux", target_os = "macos"))]
use serde_json::json;

#[cfg(any(test, target_os = "linux", target_os = "macos"))]
const MAX_ADAPTERS: usize = 64;

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) mod local {
    use std::{process::Stdio, time::Duration};
    use tokio::{io::AsyncReadExt, process::Command};

    pub fn command(program: &'static str) -> Command {
        let mut cmd = Command::new(program);
        cmd.env_clear()
            .current_dir("/")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .kill_on_drop(true);
        cmd
    }

    // Drop kills an unfinished child on timeout, cancellation or oversized
    // output. Never expose raw diagnostics or accept a truncated JSON prefix.
    pub async fn output(cmd: Command, limit: u64, deadline: Duration) -> Result<Vec<u8>, String> {
        with_input(cmd, limit, deadline, &[]).await
    }

    pub async fn with_input(
        mut cmd: Command,
        limit: u64,
        deadline: Duration,
        input: &[u8],
    ) -> Result<Vec<u8>, String> {
        use tokio::io::AsyncWriteExt;
        if !input.is_empty() {
            cmd.stdin(Stdio::piped());
        }
        let capture = async {
            let mut child = cmd
                .spawn()
                .map_err(|_| "Could not start local inspection.")?;
            if let Some(mut stdin) = child.stdin.take() {
                stdin
                    .write_all(input)
                    .await
                    .map_err(|_| "Unable to prepare command.")?;
            }
            let stdout = child.stdout.take().ok_or("Missing inspection output.")?;
            let mut bytes = Vec::new();
            stdout
                .take(limit + 1)
                .read_to_end(&mut bytes)
                .await
                .map_err(|_| "Could not read inspection output.")?;
            if bytes.len() as u64 > limit {
                return Err("Inspection output exceeded the limit.".into());
            }
            let status = child
                .wait()
                .await
                .map_err(|_| "Could not finish local inspection.")?;
            if !status.success() || bytes.is_empty() {
                return Err("Local inspection failed.".into());
            }
            Ok(bytes)
        };
        tokio::time::timeout(deadline, capture)
            .await
            .map_err(|_| "Local inspection timed out.")?
    }
}

#[cfg(any(test, target_os = "linux"))]
pub(super) fn valid_device(name: &str) -> bool {
    name.len() <= 15
        && name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

#[cfg(target_os = "linux")]
pub(super) async fn wired() -> Result<Vec<crate::linux::Adapter>, String> {
    use std::{path::Path, time::Duration};
    use tokio::sync::Semaphore;
    // A blocking driver read can outlive its requesting task. Keep its slot
    // until the read actually exits so repeated timeouts cannot stack scans.
    static SCAN: Semaphore = Semaphore::const_new(1);
    let permit = SCAN.try_acquire().map_err(|_| "Adapter discovery busy.")?;
    let scan = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        crate::linux::discover(Path::new("/sys/class/net"))
    });
    let ports = tokio::time::timeout(Duration::from_secs(3), scan)
        .await
        .map_err(|_| "Adapter discovery timed out.")?
        .map_err(|_| "Adapter discovery failed.")?
        .map_err(|_| "Could not inspect network interfaces.")?;
    if ports.len() > MAX_ADAPTERS
        || ports.iter().any(|port| {
            !valid_device(&port.dev)
                || !matches!(
                    port.operstate.as_str(),
                    "unknown"
                        | "notpresent"
                        | "down"
                        | "lowerlayerdown"
                        | "testing"
                        | "dormant"
                        | "up"
                )
        })
    {
        return Err("Invalid local adapter inventory.".into());
    }
    Ok(ports)
}

#[cfg(target_os = "linux")]
pub async fn read() -> Result<Vec<Value>, String> {
    Ok(wired()
        .await?
        .into_iter()
        .map(|a| {
            json!({
                "device": a.dev, "name": a.driver, "speed_mbps": a.speed_mbps,
                "state": a.operstate, "carrier": a.carrier, "full_duplex": a.full_duplex,
                "rx_packets": a.rx_packets.map(|n| n.to_string()),
                "tx_packets": a.tx_packets.map(|n| n.to_string()),
                "rx_errors": a.rx_errors.map(|n| n.to_string()),
                "tx_errors": a.tx_errors.map(|n| n.to_string())
            })
        })
        .collect())
}

// Adapter labels are untrusted single-line display text. Preserve localized
// names, but reject Unicode line separators and explicit bidi controls that
// can change how a client displays the surrounding tool result.
#[cfg(any(test, target_os = "macos"))]
fn unsafe_label_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

#[cfg(any(test, target_os = "macos"))]
fn mac_ports(bytes: &[u8]) -> Result<Vec<Value>, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Port {
        dev: String,
        name: String,
        speed: u32,
        active: bool,
    }
    const INVALID: &str = "Invalid adapter response.";
    let ports: Vec<Port> = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    if ports.len() > MAX_ADAPTERS {
        return Err(INVALID.into());
    }
    let mut seen = std::collections::HashSet::new();
    ports
        .into_iter()
        .map(|port| {
            let suffix = port.dev.strip_prefix("en").ok_or(INVALID)?;
            if suffix.is_empty()
                || port.dev.len() > 15
                || !suffix.bytes().all(|b| b.is_ascii_digit())
                || !seen.insert(port.dev.clone())
                || port.name.trim().is_empty()
                || port.name.len() > 256
                || port.name.chars().any(unsafe_label_char)
            {
                return Err(INVALID.into());
            }
            let speed = (port.active && port.speed > 0).then_some(port.speed);
            Ok(json!({"device":port.dev,"name":port.name,"speed_mbps":speed}))
        })
        .collect()
}

#[cfg(target_os = "macos")]
async fn mac_probe(args: &[&str]) -> Result<Vec<u8>, String> {
    use std::{fs::Permissions, os::unix::fs::PermissionsExt, time::Duration};
    // The probe imports its bundled sibling. Disable user and system site
    // packages and run in a fresh private directory with no inherited HOME.
    // The parent of executable files must not come from the launcher's TMPDIR.
    // Use the system sticky directory, with no fallback if creation fails.
    let temp = tempfile::Builder::new()
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in("/private/tmp")
        .map_err(|_| "Could not prepare adapter discovery.")?;
    for (name, source) in [
        (
            "cable_test.py",
            include_bytes!("../../scripts/cable_test.py").as_slice(),
        ),
        (
            "cable_speed.py",
            include_bytes!("../../scripts/cable_speed.py").as_slice(),
        ),
    ] {
        std::fs::write(temp.path().join(name), source)
            .map_err(|_| "Could not prepare adapter discovery.")?;
    }
    let mut cmd = local::command("/usr/bin/python3");
    cmd.env("PATH", "/usr/bin:/usr/sbin:/bin:/sbin")
        .env("HOME", temp.path())
        .current_dir(temp.path())
        .args(["-E", "-s", "-S", "-B"])
        .args(args);
    local::output(cmd, 32 * 1024, Duration::from_secs(20)).await
}

#[cfg(target_os = "macos")]
pub async fn read() -> Result<Vec<Value>, String> {
    mac_ports(&mac_probe(&["cable_test.py", "--probe"]).await?)
}

#[cfg(target_os = "macos")]
pub(super) async fn peer_source(
    peer: std::net::Ipv4Addr,
) -> Result<std::net::Ipv4Addr, &'static str> {
    // Use the same subnet and route policy as iPerf3, before invoking SSH.
    const CHECK: &str = r#"import sys, cable_test as c
wired = dict(c.adapters())
route = c.cable_speed.direct_source(sys.argv[1], c.run)
if route and route[1] in wired:
    print(route[0])
"#;
    let error = "Peer must be directly connected on a private Ethernet subnet.";
    let bytes = mac_probe(&["-c", CHECK, &peer.to_string()])
        .await
        .map_err(|_| error)?;
    std::str::from_utf8(&bytes)
        .map_err(|_| error)?
        .trim()
        .parse::<std::net::Ipv4Addr>()
        .ok()
        .filter(|ip| ip.is_private())
        .ok_or(error)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub async fn read() -> Result<Vec<Value>, String> {
    Err("Local Ethernet discovery is available on Linux and macOS.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_and_inventory_limits() {
        for name in ["enp3s0", "ethernet_1", "dock-1.2"] {
            assert!(valid_device(name));
        }
        for name in ["", "-V", "en 7", "eth0\n", "eth0/1", "1234567890123456"] {
            assert!(!valid_device(name));
        }
        let port = json!({"dev":"en7","name":"Dock","speed":1000,"active":false});
        let parse = |rows: Value| mac_ports(&serde_json::to_vec(&rows).unwrap());
        assert_eq!(parse(json!([port])).unwrap()[0]["speed_mbps"], Value::Null);
        let localized = json!({"dev":"en7","name":"Büro • 有線","speed":1000,"active":true});
        assert_eq!(
            parse(json!([localized])).unwrap()[0]["name"],
            localized["name"]
        );
        for rows in [json!([port, port]), json!(vec![&port; MAX_ADAPTERS + 1])] {
            assert!(parse(rows).is_err());
        }
        for (key, value) in [
            ("name", json!("Dock\nOther")),
            ("name", json!("Dock\u{2028}Other")),
            ("name", json!("Dock\u{2029}Other")),
            ("name", json!("Dock\u{202e}Other")),
            ("name", json!("Dock\u{2066}Other")),
            ("name", json!("Dock\u{200f}Other")),
            ("name", json!("A".repeat(257))),
            ("dev", json!("en")),
            ("dev", json!("en7.1")),
            ("speed", json!(-1)),
            ("active", json!("true")),
            ("unexpected", json!("private")),
        ] {
            let mut invalid = port.clone();
            invalid[key] = value;
            assert_eq!(
                parse(json!([invalid])).unwrap_err(),
                "Invalid adapter response."
            );
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[tokio::test]
    async fn local_command_output_is_limited_and_diagnostics_are_private() {
        use std::time::Duration;
        let deadline = Duration::from_secs(3);
        let mut cmd = local::command("/bin/echo");
        cmd.arg("test");
        assert_eq!(local::output(cmd, 5, deadline).await.unwrap(), b"test\n");
        let mut cmd = local::command("/bin/echo");
        cmd.arg("longer");
        assert_eq!(
            local::output(cmd, 5, deadline).await.unwrap_err(),
            "Inspection output exceeded the limit."
        );
        let cmd = local::command("/no/such/private/command");
        assert_eq!(
            local::output(cmd, 5, deadline).await.unwrap_err(),
            "Could not start local inspection."
        );
        let mut cmd = local::command("/bin/sleep");
        cmd.arg("5");
        assert_eq!(
            local::output(cmd, 5, Duration::from_millis(50))
                .await
                .unwrap_err(),
            "Local inspection timed out."
        );
    }
}
