//! Fixed targets and permissions come from the operator, never tool arguments.
use crate::{Bench, inventory::local};
use rmcp::{model::CallToolResult, tool, tool_router};
use serde::Deserialize;
use serde_json::json;
use std::{
    net::Ipv4Addr,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub struct Peer {
    alias: String,
    ip: Ipv4Addr,
    start: AtomicBool,
}

impl Peer {
    pub fn parse(value: &str, start: bool) -> Result<Self, &'static str> {
        let error = "Expected SSH alias,private IPv4 for peer option.";
        let (alias, addr) = value.split_once(',').ok_or(error)?;
        let ip: Ipv4Addr = addr.parse().map_err(|_| error)?;
        if !ip.is_private()
            || alias.len() > 64
            || !alias
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            || !alias
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        {
            return Err(error);
        }
        Ok(Self {
            alias: alias.to_owned(),
            ip,
            start: AtomicBool::new(start),
        })
    }

    fn take_start_grant(&self) -> bool {
        self.start.swap(false, Ordering::Relaxed)
    }

    fn ssh(&self, source: Ipv4Addr, start: bool) -> tokio::process::Command {
        // Keep login settings from the trusted alias but pin the network destination.
        let mut cmd = local::command("/usr/bin/ssh");
        cmd.args([
            "-4",
            &format!("-oHostName={}", self.ip),
            "-oCanonicalizeHostname=no",
            "-oProxyCommand=none",
            "-oProxyJump=none",
            "-b",
            &source.to_string(),
            "-T",
            "-oVerifyHostKeyDNS=no",
            "-oUpdateHostKeys=no",
            "-oBatchMode=yes",
            "-oStrictHostKeyChecking=yes",
            "-oClearAllForwardings=yes",
            "-oForwardAgent=no",
            "-oForwardX11=no",
            "-oControlPath=none",
            "-oConnectTimeout=5",
            "-oPermitLocalCommand=no",
            "--",
            &self.alias,
            "/usr/bin/python3",
            "-I",
            "-",
            &self.ip.to_string(),
            if start { "start" } else { "existing" },
        ]);
        cmd
    }

    async fn prepare(&self) -> Result<Ready, &'static str> {
        // SSH cancellation or timeout can leave a remote listener running.
        // Spend the grant before dispatch, regardless of the reply.
        let start = self.take_start_grant();
        let source = crate::inventory::peer_source(self.ip).await?;
        let cmd = self.ssh(source, start);
        let output = local::with_input(
            cmd,
            256,
            Duration::from_secs(12),
            include_bytes!("../../server/prepare_peer.py"),
        )
        .await
        .map_err(
            |_| "Check SSH trust, the wired address and iPerf3 on the configured Linux peer.",
        )?;
        let invalid = "Unexpected peer response.";
        let data: Ready = serde_json::from_slice(&output).map_err(|_| invalid)?;
        if !matches!(data.speed, 0 | 100 | 1000 | 2500 | 5000 | 10000)
            || !(data.state == "existing" || start && data.state == "started")
        {
            return Err(invalid);
        }
        Ok(data)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ready {
    state: String,
    speed: u32,
}

pub fn app_path(value: &str) -> Result<PathBuf, &'static str> {
    let path = PathBuf::from(value);
    if !path.is_absolute()
        || path.file_name().is_none_or(|p| p != "CopperBench.app")
        || !path.is_dir()
        || path.canonicalize().ok().as_ref() != Some(&path)
    {
        return Err("Launch option requires a canonical absolute CopperBench.app path.");
    }
    Ok(path)
}

async fn checked(mut cmd: tokio::process::Command) -> bool {
    cmd.stdout(std::process::Stdio::null());
    matches!(tokio::time::timeout(Duration::from_secs(10), cmd.status()).await,
             Ok(Ok(status)) if status.success())
}

#[tool_router(router = peer_tools, vis = "pub(super)")]
impl Bench {
    #[tool(
        description = "Check the configured Linux peer over SSH. A start grant permits a temporary iPerf3 listener for up to ten minutes. Existing listeners are not authenticated.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = true
        )
    )]
    async fn prepare_peer(&self) -> CallToolResult {
        let gate = &self.controls;
        let peer = gate.policy.peer.as_ref().expect("peer grant");
        gate.ready.lock().unwrap().take();
        match peer.prepare().await {
            Ok(data) => {
                *gate.ready.lock().unwrap() = Some((Instant::now(), data.speed));
                CallToolResult::structured(json!({"listener":data.state, "peer_mbps":data.speed}))
            }
            Err(e) => CallToolResult::structured_error(json!({"error":e})),
        }
    }

    #[tool(
        description = "Open the approved CopperBench macOS app with the prepared peer and Full mode. The user starts the test.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = true
        )
    )]
    async fn launch_desktop(&self) -> CallToolResult {
        let gate = &self.controls;
        let ready = gate.ready.lock().unwrap().take();
        let Some((_, speed)) = ready.filter(|(t, _)| t.elapsed() < Duration::from_secs(60)) else {
            return CallToolResult::structured_error(json!({"error":"Run prepare_peer first."}));
        };
        let app = gate.policy.app.as_ref().expect("desktop grant");
        let peer = gate.policy.peer.as_ref().expect("peer grant");
        let mut check = local::command("/usr/bin/codesign");
        check
            .args([
                "--verify",
                "--deep",
                "--strict",
                "-R=identifier \"app.copperbench.desktop\"",
            ])
            .arg(app);
        if !checked(check).await {
            return CallToolResult::structured_error(
                json!({"error":"App signature or identifier check failed."}),
            );
        }
        if gate.launched.swap(true, Ordering::Relaxed) {
            return CallToolResult::structured_error(
                json!({"error":"Desktop launch already requested."}),
            );
        }
        let mut open = local::command("/usr/bin/open");
        open.arg("-n").arg(app).args([
            "--args",
            "--copperbench-peer",
            &peer.ip.to_string(),
            "--copperbench-peer-mbps",
            &speed.to_string(),
        ]);
        if !checked(open).await {
            return CallToolResult::structured_error(
                json!({"error":"Could not open CopperBench."}),
            );
        }
        CallToolResult::structured(json!({"launch_requested":true,"test_started":false}))
    }
}

#[test]
fn peer_start_cannot_be_retried_after_ambiguous_completion() {
    let peer = Peer::parse("bench,10.42.0.2", true).unwrap();
    assert!(peer.take_start_grant());
    // No result was received. Every later attempt must be inspection only.
    assert!(!peer.take_start_grant());
    assert!(!peer.take_start_grant());
    let existing = Peer::parse("bench,10.42.0.2", false).unwrap();
    assert!(!existing.take_start_grant());
}

#[test]
fn alias_preserves_login_settings_without_redirecting_ssh() {
    let peer = Peer::parse("bench,10.42.0.2", false).unwrap();
    let cmd = peer.ssh(Ipv4Addr::new(10, 42, 0, 3), false);
    // Evaluate OpenSSH's effective settings without connecting or using the user's config.
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    std::fs::write(&config, "Host bench\n HostName outside.invalid\n User tester\n Port 2222\n ProxyJump relay.invalid\n").unwrap();
    let result = std::process::Command::new("/usr/bin/ssh")
        .args(["-G", "-F"])
        .arg(config)
        .args(cmd.as_std().get_args())
        .output()
        .unwrap();
    assert!(result.status.success());
    let settings = String::from_utf8(result.stdout).unwrap();
    for expected in [
        "user tester",
        "port 2222",
        "hostname 10.42.0.2",
        "bindaddress 10.42.0.3",
    ] {
        assert!(settings.lines().any(|line| line == expected), "{expected}");
    }
    assert!(!settings.contains("relay.invalid"));
    assert!(!settings.contains("outside.invalid"));
}
