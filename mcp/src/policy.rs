//! Launch-time grants are immutable. A stdio peer cannot mint new permissions.
use std::{
    collections::VecDeque,
    ffi::OsString,
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

#[derive(Default)]
pub struct Policy {
    pub inventory: bool,
    pub route: bool,
    pub audit: bool,
    #[cfg(target_os = "macos")]
    pub peer: Option<crate::peer::Peer>,
    #[cfg(target_os = "macos")]
    pub app: Option<std::path::PathBuf>,
}

impl Policy {
    pub fn parse(args: impl Iterator<Item = OsString>) -> Result<Self, &'static str> {
        let mut grants = Self::default();
        for arg in args {
            #[cfg(target_os = "macos")]
            if let Some((key, value)) = arg.to_str().and_then(|a| a.split_once('=')) {
                match key {
                    "--existing-peer" | "--allow-peer-start" if grants.peer.is_none() => {
                        grants.peer = Some(crate::peer::Peer::parse(
                            value,
                            key == "--allow-peer-start",
                        )?)
                    }
                    "--allow-launch" if grants.app.is_none() => {
                        grants.app = Some(crate::peer::app_path(value)?)
                    }
                    _ => return Err("Unknown or duplicate option."),
                }
                continue;
            }
            let flag = match arg.to_str() {
                Some("--allow-inventory")
                    if cfg!(any(target_os = "linux", target_os = "macos")) =>
                {
                    &mut grants.inventory
                }
                Some("--allow-route") if cfg!(target_os = "linux") => &mut grants.route,
                Some("--audit") => &mut grants.audit,
                _ => {
                    return Err(
                        "Unknown or unsupported option. See the CopperBench MCP launch policy.",
                    );
                }
            };
            if *flag {
                return Err("Duplicate MCP option.");
            }
            *flag = true;
        }
        #[cfg(target_os = "macos")]
        if grants.app.is_some() && grants.peer.is_none() {
            return Err("Launch option requires a peer grant.");
        }
        Ok(grants)
    }
}

#[derive(Default)]
struct Window(VecDeque<Instant>);
impl Window {
    fn admit(&mut self, now: Instant, limit: usize) -> bool {
        while self
            .0
            .front()
            .is_some_and(|&t| now.duration_since(t) >= Duration::from_secs(1))
        {
            self.0.pop_front();
        }
        if self.0.len() >= limit {
            return false;
        }
        self.0.push_back(now);
        true
    }
}

pub struct Controls {
    calls: Mutex<Window>,
    probes: Mutex<Window>,
    pub probe_slot: Semaphore,
    pub policy: Policy,
    #[cfg(target_os = "macos")]
    pub launched: std::sync::atomic::AtomicBool,
    #[cfg(target_os = "macos")]
    pub ready: Mutex<Option<(Instant, u32)>>,
}

impl Controls {
    pub fn new(policy: Policy) -> Self {
        Self {
            calls: Mutex::default(),
            probes: Mutex::default(),
            probe_slot: Semaphore::new(1),
            policy,
            #[cfg(target_os = "macos")]
            launched: std::sync::atomic::AtomicBool::new(false),
            #[cfg(target_os = "macos")]
            ready: Mutex::default(),
        }
    }
    pub fn admit(&self, probe: bool) -> bool {
        let (window, limit) = if probe {
            (&self.probes, 5)
        } else {
            (&self.calls, 30)
        };
        window
            .lock()
            .is_ok_and(|mut w| w.admit(Instant::now(), limit))
    }
    pub fn log(&self, tool: &'static str, outcome: &'static str) {
        if self.policy.audit {
            use std::io::Write;
            // No request IDs, user-provided names, arguments, results or raw errors.
            let entry = serde_json::json!({"timestamp_ms":time::OffsetDateTime::now_utc().unix_timestamp_nanos()/1_000_000,"tool":tool,"outcome":outcome});
            let _ = writeln!(std::io::stderr().lock(), "{entry}");
        }
    }
}

#[test]
fn sliding_window_has_a_bounded_queue_and_exact_expiry() {
    let now = Instant::now();
    let mut window = Window::default();
    assert!(window.admit(now, 2));
    assert!(window.admit(now + Duration::from_millis(700), 2));
    assert!(!window.admit(now + Duration::from_millis(999), 2));
    assert!(window.admit(now + Duration::from_secs(1), 2));
    assert!(!window.admit(now + Duration::from_secs(1), 2));
    assert_eq!(window.0.len(), 2);
}
