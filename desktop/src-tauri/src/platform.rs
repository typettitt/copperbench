use crate::engine::{Request, Result, Row};
use serde_json::Value;
use std::{path::Path, sync::atomic::AtomicBool};

#[cfg(any(target_os = "linux", all(test, unix)))]
fn inspection(a: crate::linux::Adapter) -> Value {
    // Serialize kernel counters exactly, even above JavaScript's safe integer limit.
    serde_json::json!({
        "dev": a.dev, "name": a.driver, "speed": a.speed_mbps,
        "inspection": {
            "state": a.operstate, "carrier": a.carrier, "fullDuplex": a.full_duplex,
            "rxPackets": a.rx_packets.map(|n| n.to_string()),
            "txPackets": a.tx_packets.map(|n| n.to_string()),
            "rxErrors": a.rx_errors.map(|n| n.to_string()),
            "txErrors": a.tx_errors.map(|n| n.to_string())
        }
    })
}

#[cfg(target_os = "linux")]
pub fn probe(_: &Path) -> Result<Vec<Value>> {
    crate::linux::discover(Path::new("/sys/class/net"))
        .map(|adapters| adapters.into_iter().map(inspection).collect())
        .map_err(|e| format!("Could not read Ethernet interfaces. {e}"))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub fn probe(_: &Path) -> Result<Vec<Value>> {
    Ok(vec![])
}
#[cfg(any(target_os = "linux", windows))]
pub fn run(
    _: &Path,
    req: &Request,
    reference: Option<&Row>,
    stop: &AtomicBool,
    emit: &dyn Fn(Value) -> Result<()>,
) -> Result<Row> {
    #[cfg(target_os = "linux")]
    let backend = crate::linux_live::Platform;
    #[cfg(windows)]
    let backend = crate::windows_live::Platform::default();
    crate::live::run(&backend, req, reference, stop, emit)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub fn run(
    _: &Path,
    _: &Request,
    _: Option<&Row>,
    _: &AtomicBool,
    _: &dyn Fn(Value) -> Result<()>,
) -> Result<Row> {
    Err("Live measurements are unavailable on this platform.".into())
}

pub(crate) fn validate_reference(req: &Request, adapter: &str, row: &Row) -> Result<()> {
    let field = |key: &str| row.get(key).map(String::as_str).unwrap_or("");
    if req.reference_id.as_deref() != Some(field("id"))
        || field("mode") != "Full"
        || field("status") != "PASS"
        || field("device") != req.device
        || field("adapter") != adapter
        || field("server") != req.server
        || field("target_mbps") != req.target.to_string()
        || field("peer_mbps") != req.peer.map(|n| n.to_string()).unwrap_or_default()
        || !field("scenario").is_empty()
    {
        return Err("Choose a matching live Full pass for this adapter, target and server.".into());
    }
    if time::OffsetDateTime::parse(
        field("time"),
        &time::format_description::well_known::Rfc3339,
    )
    .is_err()
    {
        return Err("The reference timestamp is invalid.".into());
    }
    let limit = field("mbps")
        .parse::<u32>()
        .ok()
        .filter(|&n| n >= req.target)
        .ok_or("The reference link speed is invalid.")?;
    let ceiling = req.peer.unwrap_or(limit).min(limit);
    for direction in ["upload_mbps", "download_mbps"] {
        if !field(direction)
            .parse::<f64>()
            .is_ok_and(|n| n > 0.0 && n <= f64::from(ceiling))
        {
            return Err("The reference transfer speeds are invalid.".into());
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub use mac::{probe, run};
#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use crate::engine::check_stop;
    use std::{
        io::{BufRead, BufReader},
        os::unix::process::CommandExt,
        process::{Child, Command, Stdio},
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };

    fn python(root: &Path) -> Command {
        let mut cmd = Command::new("/usr/bin/python3");
        cmd.args(["-E", "-s", "-B", "-u"])
            .arg(root.join("backend/cable_test.py"))
            .env(
                "PATH",
                "/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin:/usr/local/bin",
            );
        cmd
    }
    fn reap(mut child: Child) {
        // The child leads its own group and has not been reaped. Its PID
        // cannot be reused until wait. Never signal the group after wait.
        let pgid = child.id() as libc::pid_t;
        if pgid > 1 {
            // SAFETY: process_group(0) assigned the child its own group.
            unsafe { libc::killpg(pgid, libc::SIGTERM) };
            thread::sleep(Duration::from_millis(300));
            // SAFETY: no wait or try_wait occurred during the grace period.
            unsafe { libc::killpg(pgid, libc::SIGKILL) };
        }
        // Do not block the app on a process stuck in kernel I/O.
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        thread::spawn(move || {
            let _ = child.wait();
        });
    }

    fn execute(
        cmd: &mut Command,
        stop: &AtomicBool,
        timeout: Duration,
        mut consume: impl FnMut(Value) -> Result<()>,
    ) -> Result<()> {
        check_stop(stop)?;
        let mut child = cmd
            .process_group(0)
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let stdout = child.stdout.take().unwrap();
        let (send, recv) = mpsc::sync_channel(16);
        // A stalled descendant may hold stdout open. Only wait on the
        // channel with a deadline, never block on joining the reader.
        thread::spawn(move || {
            for line in BufReader::new(stdout)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if let Ok(event) = serde_json::from_str::<Value>(&line)
                    && send.send(event).is_err()
                {
                    break;
                }
            }
        });
        let deadline = Instant::now() + timeout;
        let reason = loop {
            if let Err(e) = check_stop(stop) {
                break e;
            }
            if Instant::now() >= deadline {
                break "Mac diagnostics timed out.".to_owned();
            }
            match recv.recv_timeout(Duration::from_millis(75)) {
                Ok(event) => {
                    if let Err(e) = consume(event) {
                        break e;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => match child.try_wait() {
                    Ok(Some(_)) => return Ok(()),
                    Ok(None) => thread::sleep(Duration::from_millis(20)),
                    Err(e) => return Err(e.to_string()),
                },
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
        reap(child);
        Err(reason)
    }

    #[test]
    fn cancellation_kills_uncooperative_group_without_signalling_siblings() {
        use std::sync::atomic::Ordering;
        // Both fixture processes ignore TERM, and the grandchild holds
        // stdout open. Both self-expire even if the escalation regresses.
        let script = r#"
import os, signal, subprocess, sys, time
signal.signal(signal.SIGTERM, signal.SIG_IGN)
p = subprocess.Popen(["/bin/sleep", "10"])
print([os.getpid(), os.getpgrp(), p.pid], flush=True)
time.sleep(10)
"#;
        let mut sibling = Command::new("/bin/sleep").arg("10").spawn().unwrap();
        let stop = AtomicBool::new(false);
        let mut ids = [0_i32; 3];
        let start = Instant::now();
        let result = execute(
            Command::new("/usr/bin/python3").args(["-I", "-c", script]),
            &stop,
            Duration::from_secs(5),
            |event| {
                ids = serde_json::from_value(event).unwrap();
                stop.store(true, Ordering::Release);
                Ok(())
            },
        );
        let alive = sibling.try_wait().unwrap().is_none();
        let _ = sibling.kill();
        sibling.wait().unwrap();
        assert!(alive);
        assert_eq!(result.unwrap_err(), "Cancelled");
        assert_eq!(ids[0], ids[1]);
        assert!(ids[0] > 1 && ids[2] > 1);
        // An orphan may briefly remain visible until launchd reaps it.
        for pid in [ids[0], ids[2]] {
            while Command::new("/bin/kill")
                .args(["-0", &pid.to_string()])
                .output()
                .unwrap()
                .status
                .success()
            {
                assert!(
                    start.elapsed() < Duration::from_secs(4),
                    "fixture survived cancellation"
                );
                thread::sleep(Duration::from_millis(20));
            }
        }
        assert!(start.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn timeout_and_delivery_failure_return_bounded_errors() {
        let stop = AtomicBool::new(false);
        let result = execute(
            Command::new("/bin/sleep").arg("10"),
            &stop,
            Duration::from_millis(100),
            |_| Ok(()),
        );
        assert_eq!(result.unwrap_err(), "Mac diagnostics timed out.");
        let result = execute(
            Command::new("/bin/echo").arg("{}"),
            &stop,
            Duration::from_secs(2),
            |_| Err("Receiver gone".into()),
        );
        assert_eq!(result.unwrap_err(), "Receiver gone");
    }

    fn read_ports(root: &Path, stop: &AtomicBool) -> Result<Vec<Value>> {
        let mut ports = None;
        execute(
            python(root).arg("--probe"),
            stop,
            Duration::from_secs(20),
            |v| {
                ports = v.as_array().cloned();
                Ok(())
            },
        )?;
        ports.ok_or_else(|| "Could not probe Ethernet. Check Command Line Tools.".into())
    }

    pub fn probe(root: &Path) -> Result<Vec<Value>> {
        read_ports(root, &AtomicBool::new(false))
    }
    pub(super) fn seed_reference(
        log: &Path,
        req: &Request,
        adapter: &str,
        row: &Row,
    ) -> Result<()> {
        super::validate_reference(req, adapter, row)?;
        let field = |key: &str| row.get(key).map(String::as_str).unwrap_or("");
        // Only this row is visible to the CLI's timestamp lookup. The CSV
        // writer quotes labels and adapter names. No SQLite-only fields leave.
        let mut writer = csv::Writer::from_path(log).map_err(|e| e.to_string())?;
        let keys = crate::engine::FIELDS.split_whitespace();
        writer
            .write_record(keys.clone())
            .map_err(|e| e.to_string())?;
        writer
            .write_record(keys.map(field))
            .map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())
    }

    pub fn run(
        root: &Path,
        req: &Request,
        reference: Option<&Row>,
        stop: &AtomicBool,
        emit: &dyn Fn(Value) -> Result<()>,
    ) -> Result<Row> {
        req.validate()?;
        let ports = read_ports(root, stop)?;
        let adapter = ports
            .iter()
            .find(|port| port["dev"] == req.device)
            .and_then(|port| port["name"].as_str())
            .filter(|name| !name.trim().is_empty())
            .ok_or("Adapter unavailable. Refresh the adapter list.")?;
        check_stop(stop)?;
        let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let log = tmp.path().join("run.csv");
        let mut cmd = python(root);
        cmd.args([
            "--events",
            "--interface",
            &req.device,
            "--target",
            &req.target.to_string(),
        ])
        .arg(format!("--once={}", req.label))
        .arg("--log")
        .arg(&log);
        if req.reference_id.is_some() != reference.is_some() {
            return Err("Choose a saved reference run.".into());
        }
        if let Some(row) = reference {
            seed_reference(&log, req, adapter, row)?;
            cmd.arg(format!("--reference={}", row["time"]));
        }
        if req.full {
            cmd.args(["--server", &req.server]);
            if let Some(peer) = req.peer {
                cmd.args(["--peer-mbps", &peer.to_string()]);
            }
        }
        let mut trace = String::new();
        let mut result = None;
        execute(&mut cmd, stop, Duration::from_secs(120), |event| {
            if event["event"] == "done" {
                result = Some(
                    serde_json::from_value::<Row>(event["data"].clone())
                        .map_err(|e| e.to_string())?,
                );
                return Ok(());
            }
            if let Some(samples) = event["data"]["values"].as_array() {
                trace = samples
                    .iter()
                    .map(Value::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
            }
            emit(event)
        })?;
        let mut row = result.ok_or("Mac diagnostics stopped before completion.")?;
        row.insert("trace".into(), trace);
        Ok(row)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
        sync::atomic::Ordering,
    };
    // Run the packaged Python protocol through the same process doubles as the Mac suite.
    fn fixture() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        fs::create_dir(root.join("backend")).unwrap();
        fs::create_dir(root.join("bin")).unwrap();
        fs::write(root.join("scenario.json"), "{}").unwrap();
        fs::copy(repo.join("tests/e2e/fake.py"), root.join("fake.py")).unwrap();
        fs::set_permissions(root.join("fake.py"), fs::Permissions::from_mode(0o700)).unwrap();
        for tool in [
            "networksetup",
            "route",
            "ping",
            "ifconfig",
            "netstat",
            "iperf3",
        ] {
            symlink(root.join("fake.py"), root.join("bin").join(tool)).unwrap();
        }
        // The launcher loads the unmodified backend from its sandbox.
        let bundle = root.join("bundle/backend");
        fs::create_dir_all(&bundle).unwrap();
        for name in ["cable_test.py", "cable_speed.py"] {
            fs::copy(
                repo.join("scripts").join(name),
                root.join("backend").join(name),
            )
            .unwrap();
        }
        let launcher = fs::read_to_string(repo.join("tests/e2e/launch.py")).unwrap();
        fs::write(bundle.join("cable_test.py"),format!("import os, pathlib\nos.environ['COPPERBENCH_TEST_HOME']=str(pathlib.Path(__file__).resolve().parents[2])\n{launcher}")).unwrap();
        tmp
    }
    fn full() -> Request {
        Request {
            label: "Office".into(),
            reference_id: None,
            device: "en7".into(),
            server: "10.42.0.2".into(),
            target: 1000,
            peer: None,
            full: true,
            scenario: String::new(),
        }
    }
    #[test]
    fn mac_bridge() {
        let tmp = fixture();
        let root = tmp.path().join("bundle");
        let row = run(&root, &full(), None, &AtomicBool::new(false), &|_| Ok(())).unwrap();
        assert_eq!(row["status"], "PASS");
        assert_eq!(row["trace"].split(',').count(), 50);
        assert_eq!(row["download_mbps"], "940.0");
        assert!(!tmp.path().join("CopperBench.csv").exists());
    }
    fn reference_pass() -> Row {
        serde_json::from_value(serde_json::json!({
            "mode":"Full","status":"PASS","device":"en7","adapter":"Test USB en7",
            "time":"2026-01-01T00:00:00Z","cable":"Patch, \"A\"","target_mbps":"1000",
            "server":"10.42.0.2","mbps":"1000","peer_mbps":"","upload_mbps":"950.0",
            "download_mbps":"960.0","room":"Private"
        }))
        .unwrap()
    }
    #[test]
    fn mac_reference_bridge_uses_only_the_selected_saved_pass() {
        let tmp = fixture();
        let root = tmp.path().join("bundle");
        let mut req = full();
        req.reference_id = Some("1".into());
        let baseline = reference_pass();
        let db = crate::store::open(Path::new(":memory:")).unwrap();
        crate::store::save(&db, &baseline).unwrap();
        crate::store::save(&db, &baseline).unwrap();
        let saved = crate::store::reference(&db, 1).unwrap();
        let stop = AtomicBool::new(false);
        let row = run(&root, &req, Some(&saved), &stop, &|_| Ok(())).unwrap();
        assert_eq!(row["reference_time"], saved["time"]);
        assert_eq!(row["upload_min_mbps"], "855.0");
        assert_eq!(row["download_min_mbps"], "864.0");
        assert_eq!(row["status"], "PASS");
        assert!(!tmp.path().join("CopperBench.csv").exists());
        assert_eq!(crate::store::list(&db, 10).unwrap().len(), 2);

        let log = tmp.path().join("seed.csv");
        mac::seed_reference(&log, &req, "Test USB en7", &saved).unwrap();
        let mut csv = csv::Reader::from_path(&log).unwrap();
        let records = csv
            .deserialize::<Row>()
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["cable"], saved["cable"]);
        assert!(!records[0].contains_key("room"));
        for (key, value) in [
            ("id", "2"),
            ("device", "demo"),
            ("status", "CHECK"),
            ("mode", "Quick"),
            ("adapter", "Other"),
            ("target_mbps", "100"),
            ("server", "10.42.0.4"),
            ("peer_mbps", "1000"),
            ("time", "garbage"),
            ("scenario", "healthy"),
            ("mbps", "100"),
            ("upload_mbps", "0"),
            ("download_mbps", "NaN"),
            ("upload_mbps", "inf"),
            ("download_mbps", "1001"),
        ] {
            let mut changed = saved.clone();
            changed.insert(key.into(), value.into());
            assert!(
                mac::seed_reference(&log, &req, "Test USB en7", &changed).is_err(),
                "{key}"
            );
        }
    }
    #[test]
    fn adapter_mismatch_stops_before_ping_or_transfer() {
        let tmp = fixture();
        let root = tmp.path().join("bundle");
        let mut req = full();
        req.reference_id = Some("1".into());
        let mut saved = reference_pass();
        saved.insert("id".into(), "1".into());
        saved.insert("adapter".into(), "Other".into());
        let stop = AtomicBool::new(false);
        assert!(run(&root, &req, Some(&saved), &stop, &|_| Ok(())).is_err());
        assert!(run(&root, &req, None, &stop, &|_| Ok(())).is_err());
        let calls = fs::read_to_string(tmp.path().join("calls.jsonl")).unwrap();
        assert!(!calls.contains("ping") && !calls.contains("iperf3"));
    }
    #[test]
    fn mac_cancel_reaps_transfer() {
        let tmp = fixture();
        let root = tmp.path().join("bundle");
        fs::write(tmp.path().join("scenario.json"), r#"{"hold":"download"}"#).unwrap();
        let stop = AtomicBool::new(false);
        let marker = tmp.path().join("holding");
        let result = run(&root, &full(), None, &stop, &|event| {
            if event["event"] == "download" {
                for _ in 0..150 {
                    if marker.exists() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                stop.store(true, Ordering::Release);
            }
            Ok(())
        });
        assert_eq!(result.unwrap_err(), "Cancelled");
        let pid = fs::read_to_string(marker).unwrap();
        let check = std::process::Command::new("/bin/kill")
            .args(["-0", &pid])
            .output()
            .unwrap();
        assert!(
            !check.status.success(),
            "iPerf3 process survived cancellation"
        );
    }
}

#[test]
#[cfg(unix)]
fn inspection_preserves_unknowns_and_counter_precision() {
    let data = inspection(crate::linux::Adapter {
        dev: "eno1".into(),
        driver: "example".into(),
        operstate: "down".into(),
        carrier: Some(false),
        speed_mbps: None,
        full_duplex: None,
        rx_errors: None,
        tx_errors: Some(0),
        rx_packets: Some(u64::MAX),
        tx_packets: None,
    });
    assert!(data["speed"].is_null());
    let info = &data["inspection"];
    assert_eq!(info["carrier"], false);
    assert!(info["rxErrors"].is_null());
    assert_eq!(info["txErrors"], "0");
    assert_eq!(info["rxPackets"], u64::MAX.to_string());
}
