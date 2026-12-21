//! Shared Linux and Windows measurement protocol. No probes during discovery.
//! Each backend must bind its traffic and verify unforced routes independently.
use crate::{
    engine::{FIELDS, Request, Result, Row, check_stop},
    platform, scoring,
};
use serde_json::{Value, json};
use std::{
    io::Read,
    net::Ipv4Addr,
    process::{Command, Stdio},
    sync::{atomic::AtomicBool, mpsc},
    thread,
    time::{Duration, Instant},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Clone, Debug)]
pub struct Link {
    pub device: String,
    pub adapter: String,
    pub identity: String,
    pub mtu: usize,
    pub source: Ipv4Addr,
    pub gateway: Ipv4Addr,
    pub prefix: u8,
    pub speed: u32,
    pub full_duplex: Option<bool>,
    pub rx_packets: Option<u64>,
    pub tx_packets: Option<u64>,
    pub rx_errors: Option<u64>,
    pub tx_errors: Option<u64>,
}

impl Link {
    /// Match the Mac payload, reserving 20 IPv4 and 8 ICMP header bytes.
    pub fn payload_len(&self) -> Result<usize> {
        if self.mtu < 576 {
            return Err("Cannot determine usable Ethernet MTU.".into());
        }
        Ok(self.mtu.min(1500) - 28)
    }
}

pub trait Backend {
    /// Confirm the selected adapter and current routes to gateway and optional peer.
    fn snapshot(&self, req: &Request) -> Result<Link>;
    fn ping(&self, link: &Link) -> Result<Option<f64>>;
    fn iperf(&self, link: &Link, peer: Ipv4Addr, reverse: bool) -> Result<Command>;
}

pub fn direct_host(source: Ipv4Addr, prefix: u8, dst: Ipv4Addr) -> bool {
    let minimum = match source.octets() {
        [10, ..] => 8,
        [172, 16..=31, ..] => 12,
        [192, 168, ..] => 16,
        _ => return false,
    };
    if !(minimum..=31).contains(&prefix) || source == dst {
        return false;
    }
    let mask = u32::MAX << (32 - prefix);
    let a = u32::from(source);
    let b = u32::from(dst);
    let valid = |ip: u32| prefix == 31 || (ip & !mask != 0 && ip & !mask != !mask);
    a & mask == b & mask && valid(a) && valid(b)
}

// All commands here are single executables with fixed argument lists. Drain stdout
// concurrently so a full pipe cannot prevent cancellation. Never surface stderr,
// which may contain local addresses or uncontrolled peer strings.
fn capture(
    cmd: &mut Command,
    timeout: Duration,
    mut poll: impl FnMut() -> Result<()>,
) -> Result<Vec<u8>> {
    const LIMIT: u64 = 2 * 1024 * 1024;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    poll()?;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Could not start the diagnostic tool. Check installation and permissions.")?;
    let mut reader = child.stdout.take().unwrap().take(LIMIT + 1);
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let outcome = reader.read_to_end(&mut bytes).map(|_| bytes);
        let _ = tx.send(outcome);
    });
    let start = Instant::now();
    let mut delay = Duration::from_millis(1);
    let reason = loop {
        if let Err(e) = poll() {
            break e;
        }
        if start.elapsed() >= timeout {
            break "Diagnostic tool timed out.".into();
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return Err(
                        "Diagnostic tool failed. Check permissions and peer availability.".into(),
                    );
                }
                return rx
                    .recv_timeout(Duration::from_secs(1))
                    .ok()
                    .and_then(|v| v.ok())
                    .filter(|v| v.len() as u64 <= LIMIT)
                    .ok_or_else(|| "Invalid diagnostic output.".into());
            }
            Ok(None) => {
                thread::sleep(delay);
                delay = (delay * 2).min(Duration::from_millis(25));
            }
            Err(_) => break "Could not monitor the diagnostic tool.".into(),
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    Err(reason)
}

pub fn output(cmd: &mut Command, timeout: Duration) -> Result<Vec<u8>> {
    capture(cmd, timeout, || Ok(()))
}

fn metrics(bytes: &[u8]) -> Result<(f64, Option<u64>)> {
    let invalid = "iPerf3 returned an incomplete transfer.";
    let report: Value = serde_json::from_slice(bytes).map_err(|_| invalid)?;
    let summary = &report["end"]["sum_received"];
    if !report["error"].is_null() || !summary["seconds"].as_f64().is_some_and(|s| s >= 4.0) {
        return Err(invalid.into());
    }
    let bps = summary["bits_per_second"]
        .as_f64()
        .filter(|v| v.is_finite() && *v >= 0.)
        .ok_or(invalid)?;
    let rate = format!("{:.1}", bps / 1e6).parse().map_err(|_| invalid)?;
    Ok((rate, report["end"]["sum_sent"]["retransmits"].as_u64()))
}

fn now() -> Result<String> {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .map_err(|_| "Invalid system clock.".into())
}

fn verify(before: &Link, after: &Link) -> Result<()> {
    if before.device != after.device
        || before.identity != after.identity
        || before.mtu != after.mtu
        || before.adapter != after.adapter
        || before.source != after.source
        || before.prefix != after.prefix
        || before.gateway != after.gateway
        || before.speed != after.speed
        || before.full_duplex != after.full_duplex
    {
        return Err("The Ethernet link, address or route changed. Repeat the test.".into());
    }
    for (a, b) in [
        (before.rx_packets, after.rx_packets),
        (before.tx_packets, after.tx_packets),
        (before.rx_errors, after.rx_errors),
        (before.tx_errors, after.tx_errors),
    ] {
        if !matches!((a,b),(Some(x),Some(y)) if y>=x) {
            return Err("Ethernet counters are unavailable or reset.".into());
        }
    }
    Ok(())
}

fn observe(row: &mut Row, initial: &Link, end: &Link) -> Result<bool> {
    verify(initial, end)?;
    let rx = end.rx_errors.unwrap() - initial.rx_errors.unwrap();
    let tx = end.tx_errors.unwrap() - initial.tx_errors.unwrap();
    row.insert("rx_errors".into(), rx.to_string());
    row.insert("tx_errors".into(), tx.to_string());
    Ok(rx != 0 || tx != 0)
}

type Verdict = (&'static str, String);
fn check(reason: &str) -> Result<Verdict> {
    Ok(("CHECK", reason.into()))
}

struct Session<'a> {
    backend: &'a dyn Backend,
    req: &'a Request,
    stop: &'a AtomicBool,
    emit: &'a dyn Fn(Value) -> Result<()>,
    interval: Duration,
}

impl Session<'_> {
    fn refresh(&self, last: &Link) -> Result<Link> {
        check_stop(self.stop)?;
        let next = self.backend.snapshot(self.req)?;
        verify(last, &next)?;
        check_stop(self.stop)?;
        Ok(next)
    }

    fn measure(&self, initial: &Link, row: &mut Row, minimums: [f64; 2]) -> Result<Verdict> {
        let req = self.req;
        if initial.speed == 0 {
            return Err("Cannot read negotiated speed.".into());
        }
        if initial.speed < req.target {
            return check("Link negotiated below the selected target.");
        }
        match initial.full_duplex {
            Some(true) => (),
            Some(false) => return check("Full duplex required."),
            None => return Err("Cannot verify full duplex on this adapter.".into()),
        }
        initial.payload_len()?;
        verify(initial, initial)?;
        let mut last = initial.clone();
        (self.emit)(json!({"event":"ping","data":row}))?;
        let mut trace = Vec::new();
        let mut since = Instant::now();
        for i in 0..50 {
            check_stop(self.stop)?;
            if since.elapsed() >= Duration::from_secs(1) {
                last = self.refresh(&last)?;
                since = Instant::now();
            }
            let start = Instant::now();
            if let Some(ms) = self.backend.ping(initial)? {
                if !ms.is_finite() || ms < 0. {
                    return Err("Invalid gateway latency.".into());
                }
                trace.push(ms);
                (self.emit)(json!({"event":"samples","data":{"values":trace}}))?;
            }
            if i < 49 {
                thread::sleep(self.interval.saturating_sub(start.elapsed()))
            }
        }
        let n = trace.len();
        row.insert("sent".into(), "50".into());
        row.insert("received".into(), n.to_string());
        row.insert(
            "trace".into(),
            trace
                .iter()
                .map(f64::to_string)
                .collect::<Vec<_>>()
                .join(","),
        );
        if n > 0 {
            let avg = trace.iter().sum::<f64>() / n as f64;
            let jitter = (trace.iter().map(|v| (v - avg).powi(2)).sum::<f64>() / n as f64).sqrt();
            let max = trace.into_iter().fold(0., f64::max);
            for (key, value) in [("avg_ms", avg), ("jitter_ms", jitter), ("max_ms", max)] {
                row.insert(key.into(), format!("{value:.3}"));
            }
        }
        last = self.refresh(&last)?;
        if observe(row, initial, &last)? {
            return check("Interface errors increased during ping.");
        }
        if n == 0 {
            return Err("Gateway did not respond. Check ICMP permissions.".into());
        }
        if n < 50 {
            return check("Packet loss detected. Repeat with a known-good cable.");
        }
        if last.rx_packets.unwrap() - initial.rx_packets.unwrap() < 50
            || last.tx_packets.unwrap() - initial.tx_packets.unwrap() < 50
        {
            return Err("Could not verify Ethernet packet counters.".into());
        }
        if !req.full {
            return Ok((
                "PASS",
                "Stable link, all replies and no new interface errors.".into(),
            ));
        }
        let peer = req.server.parse().map_err(|_| "Invalid server.")?;
        let mut measured = [0.; 2];
        for (i, direction) in ["upload", "download"].into_iter().enumerate() {
            (self.emit)(json!({"event":direction,"data":row}))?;
            let reverse = i == 1;
            let mut cmd = self.backend.iperf(initial, peer, reverse)?;
            let before = self.refresh(&last)?;
            let mut current = before.clone();
            let mut since = Instant::now();
            let bytes = capture(&mut cmd, Duration::from_secs(15), || {
                check_stop(self.stop)?;
                if since.elapsed() >= Duration::from_secs(1) {
                    current = self.refresh(&current)?;
                    since = Instant::now();
                }
                Ok(())
            })?;
            last = self.refresh(&current)?;
            if observe(row, initial, &last)? {
                return check("New interface errors during transfer.");
            }
            let stalled = if reverse {
                last.rx_packets <= before.rx_packets
            } else {
                last.tx_packets <= before.tx_packets
            };
            if stalled {
                return Err("Transfer not confirmed on the selected Ethernet adapter.".into());
            }
            let (rate, retries) = metrics(&bytes)?;
            measured[i] = rate;
            row.insert(format!("{direction}_mbps"), format!("{rate:.1}"));
            if let Some(n) = retries {
                row.insert(format!("{direction}_retransmits"), n.to_string());
            }
        }
        let status = scoring::assess(req.target, req.peer, measured, minimums);
        Ok((
            status,
            match status {
                "LIMITED" => "The server link is below target. Repeat with a faster peer.",
                "REVIEW" => "Throughput fell below the minimum. Compare with an idle peer.",
                _ => "Clean link, no loss and both transfers met the minimums.",
            }
            .into(),
        ))
    }

    fn run(&self, reference: Option<&Row>) -> Result<Row> {
        let req = self.req;
        req.validate()?;
        check_stop(self.stop)?;
        if req.reference_id.is_some() != reference.is_some() {
            return Err("Choose a saved reference run.".into());
        }
        let initial = self.backend.snapshot(req)?;
        if initial.device != req.device
            || initial.identity.is_empty()
            || initial.adapter.trim().is_empty()
            || !direct_host(initial.source, initial.prefix, initial.gateway)
            || (req.full
                && !req
                    .server
                    .parse()
                    .is_ok_and(|ip| direct_host(initial.source, initial.prefix, ip)))
        {
            return Err("Cannot verify the selected private Ethernet path.".into());
        }
        if let Some(r) = reference {
            platform::validate_reference(req, &initial.adapter, r)?;
        }
        let mut row: Row = FIELDS
            .split_whitespace()
            .map(|key| (key.into(), String::new()))
            .collect();
        for (key, value) in [
            ("schema_version", "1".into()),
            ("device", req.device.clone()),
            ("adapter", initial.adapter.clone()),
            ("cable", req.label.trim().into()),
            ("mode", if req.full { "Full" } else { "Quick" }.into()),
            ("started_at", now()?),
            ("target_mbps", req.target.to_string()),
            ("gateway", initial.gateway.to_string()),
            ("server", req.server.clone()),
            (
                "peer_mbps",
                req.peer.map(|n| n.to_string()).unwrap_or_default(),
            ),
        ] {
            row.insert(key.into(), value);
        }
        if initial.speed > 0 {
            row.insert("mbps".into(), initial.speed.to_string());
        }
        let mut minimums = [0.; 2];
        if req.full {
            for (i, direction) in ["upload", "download"].into_iter().enumerate() {
                let rate = reference.and_then(|r| r[&format!("{direction}_mbps")].parse().ok());
                minimums[i] = scoring::minimum(req.target, rate);
                row.insert(
                    format!("{direction}_min_mbps"),
                    format!("{:.1}", minimums[i]),
                );
            }
            if let Some(r) = reference {
                row.insert("reference_time".into(), r["time"].clone());
            }
        }
        // A closed progress channel must abort the run, just like cancellation.
        (self.emit)(json!({"event":"link","data":row}))?;
        let result = self.measure(&initial, &mut row, minimums);
        check_stop(self.stop)?;
        let (status, reason) = result.unwrap_or_else(|e| ("INCONCLUSIVE", e));
        row.insert("time".into(), now()?);
        row.insert("status".into(), status.into());
        row.insert("reason".into(), reason);
        Ok(row)
    }
}

pub fn run(
    backend: &dyn Backend,
    req: &Request,
    reference: Option<&Row>,
    stop: &AtomicBool,
    emit: &dyn Fn(Value) -> Result<()>,
) -> Result<Row> {
    // Propagate transport errors instead of saving a partial diagnostic when
    // the WebView goes away mid-run.
    let delivery_error = std::cell::RefCell::new(None);
    let send = |event| emit(event).inspect_err(|e| *delivery_error.borrow_mut() = Some(e.clone()));
    let result = Session {
        backend,
        req,
        stop,
        emit: &send,
        interval: Duration::from_millis(200),
    }
    .run(reference);
    delivery_error.into_inner().map_or(result, Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[derive(Default)]
    struct Fixture {
        snapshots: Cell<u32>,
        pings: Cell<u32>,
        problem: &'static str,
    }

    fn request(full: bool) -> Request {
        Request {
            device: "eth0".into(),
            label: "Test".into(),
            target: 1000,
            full,
            peer: None,
            server: if full { "10.0.0.3" } else { "" }.into(),
            scenario: String::new(),
            reference_id: None,
        }
    }

    impl Backend for Fixture {
        fn snapshot(&self, _: &Request) -> Result<Link> {
            let i = self.snapshots.get();
            self.snapshots.set(i + 1);
            let packets = Some(100 + 50 * u64::from(i));
            let mut link = Link {
                device: "eth0".into(),
                adapter: "Synthetic".into(),
                identity: "1".into(),
                mtu: 1500,
                source: Ipv4Addr::new(10, 0, 0, 2),
                prefix: 24,
                gateway: Ipv4Addr::new(10, 0, 0, 1),
                speed: 1000,
                full_duplex: Some(true),
                rx_packets: packets,
                tx_packets: packets,
                rx_errors: Some(2),
                tx_errors: Some(0),
            };
            match self.problem {
                "downshift" => link.speed = 100,
                "duplex" => link.full_duplex = None,
                "mtu" => link.mtu = 0,
                "half" => link.full_duplex = Some(false),
                "missing" => link.rx_packets = None,
                "off-link" => link.prefix = 31,
                "stalled" => link.tx_packets = Some(100),
                "reset" if i > 0 => link.rx_errors = Some(0),
                "errors" if i > 0 => link.rx_errors = Some(3),
                "swap" if i > 0 => link.identity = "2".into(),
                "reroute" if i > 0 => return Err("Route changed.".into()),
                "download" if i >= 4 => return Err("Route changed.".into()),
                _ => (),
            }
            Ok(link)
        }
        fn ping(&self, _: &Link) -> Result<Option<f64>> {
            let i = self.pings.get();
            self.pings.set(i + 1);
            Ok((self.problem != "blocked" && !(self.problem == "loss" && i == 2)).then_some(0.5))
        }
        fn iperf(&self, _: &Link, _: Ipv4Addr, reverse: bool) -> Result<Command> {
            if self.problem == "busy" {
                return Err("Server busy.".into());
            }
            let rate = if reverse { 945000000 } else { 910000000 };
            let report=json!({"end":{"sum_received":{"seconds":5,"bits_per_second":rate},"sum_sent":{"retransmits":2}}}).to_string();
            #[cfg(unix)]
            let mut cmd = Command::new("/bin/echo");
            #[cfg(windows)]
            let mut cmd = {
                let mut cmd = Command::new("powershell.exe");
                cmd.args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "[Console]::Write($env:COPPERBENCH_TEST_REPORT)",
                ]);
                cmd
            };
            #[cfg(unix)]
            cmd.arg(report);
            #[cfg(windows)]
            cmd.env("COPPERBENCH_TEST_REPORT", report);
            Ok(cmd)
        }
    }

    fn fixture(problem: &'static str, req: &Request, reference: Option<&Row>) -> Result<Row> {
        let backend = Fixture {
            problem,
            ..Default::default()
        };
        let result = Session {
            backend: &backend,
            req,
            stop: &AtomicBool::new(false),
            emit: &|_| Ok(()),
            interval: Duration::ZERO,
        }
        .run(reference);
        if matches!(
            problem,
            "downshift" | "half" | "duplex" | "missing" | "off-link"
        ) {
            assert_eq!(backend.pings.get(), 0)
        }
        result
    }

    #[test]
    fn rejects_nonprivate_self_broadcast_and_invalid_subnets() {
        let src = Ipv4Addr::new(192, 168, 1, 2);
        for (prefix, dst) in [
            (24, "192.168.1.2"),
            (24, "192.168.1.0"),
            (24, "192.168.1.255"),
            (24, "192.168.2.1"),
            (15, "192.168.1.1"),
            (32, "192.168.1.3"),
            (8, "10.0.0.1"),
        ] {
            assert!(!direct_host(src, prefix, dst.parse().unwrap()));
        }
        assert!(direct_host(src, 31, Ipv4Addr::new(192, 168, 1, 3)));
        assert!(fixture("off-link", &request(false), None).is_err());
    }

    #[test]
    fn quick_requires_verified_interface_traffic() {
        let row = fixture("", &request(false), None).unwrap();
        assert_eq!(row["status"], "PASS");
        assert_eq!(row["trace"].split(',').count(), 50);
        assert_eq!(row["avg_ms"], "0.500");
        assert_eq!(row["rx_errors"], "0");
        assert_eq!(row["upload_min_mbps"], "");
        for problem in [
            "missing",
            "mtu",
            "duplex",
            "swap",
            "blocked",
            "reset",
            "stalled",
            "reroute",
            "busy",
            "downshift",
            "half",
            "loss",
            "errors",
        ] {
            let row = fixture(problem, &request(true), None).unwrap();
            let expected = if matches!(problem, "loss" | "errors" | "downshift" | "half") {
                "CHECK"
            } else {
                "INCONCLUSIVE"
            };
            assert_eq!(row["status"], expected, "{problem}");
            assert_eq!(row["upload_mbps"], "");
        }
    }

    #[test]
    fn full_records_both_directions_and_checks_reference_and_peer() {
        let mut req = request(true);
        let mut row = fixture("", &req, None).unwrap();
        assert_eq!(row["status"], "PASS");
        assert_eq!(row["upload_mbps"], "910.0");
        assert_eq!(row["download_mbps"], "945.0");
        assert_eq!(row["download_retransmits"], "2");
        row.insert("id".into(), "7".into());
        row.insert("upload_mbps".into(), "980".into());
        req.reference_id = Some("7".into());
        let next = fixture("", &req, Some(&row)).unwrap();
        assert_eq!(next["reference_time"], row["time"]);
        assert_eq!(next["upload_min_mbps"], "882.0");
        row.insert("adapter".into(), "Other".into());
        assert!(fixture("", &req, Some(&row)).is_err());
        req.reference_id = None;
        req.peer = Some(100);
        assert_eq!(fixture("", &req, None).unwrap()["status"], "LIMITED");
        let lost = fixture("download", &req, None).unwrap();
        assert_eq!(lost["status"], "INCONCLUSIVE");
        assert_eq!(lost["download_mbps"], "");
    }

    #[test]
    fn cancel_or_closed_channel_never_saves_partial_run() {
        let backend = Fixture::default();
        let req = request(false);
        let stop = AtomicBool::new(true);
        assert_eq!(
            run(&backend, &req, None, &stop, &|_| Ok(())).unwrap_err(),
            "Cancelled"
        );
        assert_eq!(backend.snapshots.get(), 0);
        let stop = AtomicBool::new(false);
        let result = run(&backend, &req, None, &stop, &|e| {
            if e["event"] == "samples" {
                Err("closed".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(result.unwrap_err(), "closed");
        assert_eq!(backend.pings.get(), 1);
    }

    #[test]
    fn incomplete_iperf_metrics_never_count_as_success() {
        for report in [
            json!({}),
            json!({"error":"busy"}),
            json!({"end":{"sum_received":{"seconds":3,"bits_per_second":1}}}),
            json!({"end":{"sum_received":{"seconds":5,"bits_per_second":-1}}}),
        ] {
            assert!(metrics(&serde_json::to_vec(&report).unwrap()).is_err())
        }
    }

    #[cfg(unix)]
    #[test]
    fn interrupted_transfer_is_reaped() {
        let mut polls = 0;
        let result = capture(
            Command::new("/bin/sleep").arg("10"),
            Duration::from_secs(2),
            || {
                polls += 1;
                if polls > 2 {
                    Err("Route changed".into())
                } else {
                    Ok(())
                }
            },
        );
        assert_eq!(result.unwrap_err(), "Route changed");
    }
}
