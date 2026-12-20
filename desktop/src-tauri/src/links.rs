//! Cheap idle snapshots. The live tester still rechecks the route before use.
use crate::{connectivity, engine::Result, platform};
use serde_json::{Value, json};
use std::path::Path;

#[cfg(target_os = "macos")]
fn inventory(root: &Path, force: bool) -> Result<(Vec<Value>, Option<bool>)> {
    use std::{
        sync::Mutex,
        time::{Duration, Instant},
    };
    struct Cache {
        stamp: Instant,
        state: String,
        ports: Vec<Value>,
        wifi: Option<bool>,
    }
    static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
    let output = std::process::Command::new("/sbin/ifconfig")
        .arg("-a")
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err("Unable to inspect link state.".into());
    }
    // Do not retain addresses, hardware IDs or SSIDs.
    let state = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| {
            line.starts_with("en")
                || line.trim().starts_with("status:")
                || line.trim().starts_with("media:")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut cache = CACHE.lock().map_err(|_| "Link cache unavailable")?;
    if !force
        && let Some(c) = cache.as_ref()
        && c.state == state
        && c.stamp.elapsed() < Duration::from_secs(30)
    {
        return Ok((c.ports.clone(), c.wifi));
    }
    let ports = platform::probe(root)?;
    let wifi = connectivity::wifi_active();
    *cache = Some(Cache {
        stamp: Instant::now(),
        state,
        ports: ports.clone(),
        wifi,
    });
    Ok((ports, wifi))
}

#[cfg(target_os = "macos")]
fn direct_route(peer: &str) -> Option<String> {
    let addr = peer
        .parse::<std::net::Ipv4Addr>()
        .ok()
        .filter(|a| a.is_private())?;
    let out = std::process::Command::new("/sbin/route")
        .args(["-n", "get", &addr.to_string()])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let route = String::from_utf8(out.stdout).ok()?;
    if route.contains("GATEWAY") || route.contains("BROADCAST") {
        return None;
    }
    route.lines().find_map(|s| {
        s.trim()
            .strip_prefix("interface:")
            .map(|s| s.trim().to_owned())
    })
}

pub fn snapshot(root: &Path, force: bool, peer: &str) -> Result<Value> {
    #[cfg(target_os = "macos")]
    let (ports, wifi) = inventory(root, force)?;
    #[cfg(not(target_os = "macos"))]
    let ports = platform::probe(root)?;
    #[cfg(target_os = "windows")]
    let (wifi, wired) = connectivity::windows_links();
    #[cfg(not(target_os = "macos"))]
    let _ = (force, peer);
    #[cfg(target_os = "linux")]
    let wifi = connectivity::wifi_active();
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    let wifi = None::<bool>;
    #[cfg(not(target_os = "windows"))]
    let wired = wired_active(&ports);
    #[cfg(target_os = "macos")]
    let route = direct_route(peer);
    #[cfg(not(target_os = "macos"))]
    let route = None::<String>;
    Ok(json!({"ports":ports,"wifi":wifi,"wired":wired,"route":route}))
}

#[cfg(any(not(target_os = "windows"), test))]
fn wired_active(ports: &[Value]) -> Option<bool> {
    connectivity::any_active(ports.iter().map(|p| {
        p["active"]
            .as_bool()
            .or_else(|| p["inspection"]["carrier"].as_bool())
    }))
}

#[test]
fn carrier_precedes_cached_speed() {
    let unknown = json!({"inspection":{"carrier":null},"speed":1000});
    let unplugged = json!({"active":false,"speed":1000});
    assert_eq!(wired_active(std::slice::from_ref(&unplugged)), Some(false));
    assert_eq!(wired_active(&[unknown.clone(), unplugged]), None);
    assert_eq!(wired_active(&[unknown, json!({"active":true})]), Some(true));
}
