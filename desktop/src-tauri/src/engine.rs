use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub type Row = BTreeMap<String, String>;
pub type Result<T> = std::result::Result<T, String>;
pub const FIELDS: &str = "time device adapter cable mode started_at target_mbps mbps gateway sent received avg_ms max_ms jitter_ms rx_errors tx_errors status reason server peer_mbps upload_mbps download_mbps upload_min_mbps download_min_mbps reference_time schema_version";
pub(crate) const RATES: [u32; 5] = [100, 1000, 2500, 5000, 10000];
#[derive(Deserialize, Serialize, Clone)]
pub struct Request {
    pub device: String,
    pub label: String,
    pub target: u32,
    pub full: bool,
    pub peer: Option<u32>,
    pub server: String,
    pub scenario: String,
    #[serde(rename = "referenceId")]
    pub reference_id: Option<String>,
}

impl Request {
    pub fn reference_key(&self) -> Result<Option<i64>> {
        let Some(id) = self.reference_id.as_deref() else {
            return Ok(None);
        };
        if self.device == "demo" || !self.full {
            return Err("Reference runs require a live Full test.".into());
        }
        id.parse::<i64>()
            .ok()
            .filter(|n| *n > 0 && n.to_string() == id)
            .map(Some)
            .ok_or_else(|| "Choose a saved reference run.".into())
    }

    pub fn validate(&self) -> Result<()> {
        self.reference_key()?;
        if self.label.trim().is_empty()
            || self.label.len() > 512
            || self.label.contains(['\n', '\r', '\0'])
        {
            return Err("Enter a cable label up to 512 bytes.".into());
        }
        if !RATES.contains(&self.target) || self.peer.is_some_and(|v| !RATES.contains(&v)) {
            return Err("Unsupported link speed".into());
        }
        if !self.full && (self.peer.is_some() || !self.server.is_empty()) {
            return Err("Server settings require a Full test.".into());
        }
        if self.device != "demo" && !matches!(self.scenario.as_str(), "" | "healthy") {
            return Err("Simulation scenarios require the demo adapter.".into());
        }
        if self.device == "demo" {
            if !self.server.is_empty() {
                return Err("Simulations do not use a server address.".into());
            }
            if !self.full && matches!(self.scenario.as_str(), "busy" | "slow") {
                return Err("Use Full mode for slow downloads or a busy server.".into());
            }
            if self.target == 100 && self.scenario == "downshift" {
                return Err("A simulated 100 Mbps downshift requires a higher target.".into());
            }
            if !matches!(
                self.scenario.as_str(),
                "healthy" | "slow" | "downshift" | "loss" | "busy"
            ) {
                return Err("Unknown simulation".into());
            }
        } else if self.full
            && !self
                .server
                .parse::<std::net::Ipv4Addr>()
                .is_ok_and(|ip| ip.is_private())
        {
            return Err("Use a private IPv4 address on the Ethernet subnet.".into());
        }
        Ok(())
    }
}

pub fn check_stop(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Acquire) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}

fn assess(
    target: u32,
    link: u32,
    peer: Option<u32>,
    up: Option<f64>,
    down: Option<f64>,
) -> (&'static str, &'static str) {
    if link < target {
        return ("CHECK", "Link negotiated below the selected target.");
    }
    let (Some(up), Some(down)) = (up, down) else {
        return (
            "INCONCLUSIVE",
            "Transfer unavailable. Check the server and retry.",
        );
    };
    if peer.is_some_and(|p| p < target) {
        return (
            "LIMITED",
            "The server link is below target. Repeat with a faster peer.",
        );
    }
    if up.min(down) < target as f64 * 0.8 {
        return (
            "REVIEW",
            "Throughput fell below 80% of target. Compare with an idle peer.",
        );
    }
    (
        "PASS",
        "Clean link, no loss and both transfers met the target.",
    )
}

pub fn simulate(
    req: &Request,
    stop: &AtomicBool,
    emit: &dyn Fn(Value) -> Result<()>,
    delay: Duration,
) -> Result<Row> {
    req.validate()?;
    let mut row: Row = FIELDS
        .split_whitespace()
        .map(|k| (k.into(), String::new()))
        .collect();
    let link = if req.scenario == "downshift" {
        100
    } else {
        req.target
    };
    let now = || {
        OffsetDateTime::now_utc()
            .format(&Rfc3339)
            .map_err(|_| "Invalid system time.".to_string())
    };
    for (key, value) in [
        ("schema_version", "1".into()),
        ("device", "demo".into()),
        ("adapter", "Simulated Ethernet".into()),
        ("cable", req.label.trim().into()),
        ("mode", if req.full { "Full" } else { "Quick" }.into()),
        ("started_at", now()?),
        ("target_mbps", req.target.to_string()),
        ("mbps", link.to_string()),
        ("scenario", req.scenario.clone()),
    ] {
        row.insert(key.into(), value);
    }
    if req.full {
        row.insert("server".into(), "10.42.0.2".into());
        row.insert(
            "peer_mbps".into(),
            req.peer.map(|v| v.to_string()).unwrap_or_default(),
        );
        for dir in ["upload", "download"] {
            row.insert(
                format!("{dir}_min_mbps"),
                format!("{:.1}", req.target as f64 * 0.8),
            );
        }
    }
    let pause = || {
        thread::sleep(delay);
        check_stop(stop)
    };
    let stage = |name: &str, row: &Row| emit(json!({"event":name,"data":row}));
    stage("link", &row)?;
    pause()?;
    let (status, reason) = if link < req.target {
        assess(req.target, link, req.peer, None, None)
    } else {
        row.insert("gateway".into(), "10.42.0.1".into());
        stage("ping", &row)?;
        let mut trace = Vec::new();
        for i in 0..50 {
            pause()?;
            if req.scenario == "loss" && i % 10 == 4 {
                continue;
            }
            trace.push(
                [
                    0.62, 0.69, 0.54, 0.68, 0.75, 0.58, 0.61, 0.79, 0.63, 1.12, 0.83, 0.57, 0.59,
                    0.66, 0.61,
                ][i % 15],
            );
            // Keep the simulated WebView traffic near the physical ping cadence.
            if i % 5 == 0 || i == 49 {
                emit(json!({"event":"samples","data":{"values":trace}}))?;
            }
        }
        let n = trace.len() as f64;
        let avg = trace.iter().sum::<f64>() / n;
        let jitter = (trace.iter().map(|x| (x - avg).powi(2)).sum::<f64>() / n).sqrt();
        row.insert(
            "trace".into(),
            trace
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(","),
        );
        for (key, value) in [
            ("avg_ms", format!("{avg:.2}")),
            (
                "max_ms",
                format!("{:.2}", trace.iter().copied().fold(0., f64::max)),
            ),
            ("jitter_ms", format!("{jitter:.2}")),
            ("sent", "50".into()),
            ("received", trace.len().to_string()),
            ("rx_errors", "0".into()),
            ("tx_errors", "0".into()),
        ] {
            row.insert(key.into(), value);
        }
        if trace.len() < 50 {
            (
                "CHECK",
                "Packet loss detected. Repeat with a known-good cable.",
            )
        } else if !req.full {
            ("PASS", "Clean link and all gateway replies received.")
        } else {
            let cap = req.peer.unwrap_or(link).min(link) as f64;
            let up = cap * 0.936;
            let down = cap * if req.scenario == "slow" { 0.53 } else { 0.948 };
            for (direction, rate) in [("upload", up), ("download", down)] {
                stage(direction, &row)?;
                for _ in 0..32 {
                    pause()?
                }
                if req.scenario == "busy" {
                    break;
                }
                row.insert(format!("{direction}_mbps"), format!("{rate:.1}"));
            }
            if req.scenario == "busy" {
                (
                    "INCONCLUSIVE",
                    "Server is busy. Retry when the peer is idle.",
                )
            } else {
                assess(req.target, link, req.peer, Some(up), Some(down))
            }
        }
    };
    row.insert("time".into(), now()?);
    row.insert("status".into(), status.into());
    row.insert("reason".into(), reason.into());
    Ok(row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_combinations_fail_before_measurement_but_mismatched_speeds_are_valid() {
        let mut req: Request = serde_json::from_value(json!({
            "device":"demo", "label":"A", "full":true, "target":1000,
            "server":"", "scenario":"healthy", "peer":10000
        }))
        .unwrap();
        assert!(req.validate().is_ok());
        req.peer = Some(100);
        assert!(req.validate().is_ok());
        req.full = false;
        assert!(req.validate().is_err());
        req.peer = None;
        assert!(req.validate().is_ok());
        for scenario in ["busy", "slow"] {
            req.scenario = scenario.into();
            assert!(req.validate().is_err());
        }
        req.scenario = "downshift".into();
        req.target = 100;
        assert!(req.validate().is_err());
        req.target = 1000;
        assert!(req.validate().is_ok());
        req.device = "en7".into();
        assert!(req.validate().is_err());
        req.scenario = "healthy".into();
        req.server = "10.42.0.2".into();
        assert!(req.validate().is_err());
        req.full = true;
        assert!(req.validate().is_ok());
        req.device = "demo".into();
        assert!(req.validate().is_err());
    }

    #[test]
    fn references_require_a_live_full_request_and_exact_row_id() {
        let mut req: Request = serde_json::from_value(json!({
            "device":"en7", "label":"A", "full":true, "target":1000,
            "server":"10.42.0.2", "scenario":"healthy", "referenceId":"13"
        }))
        .unwrap();
        assert_eq!(req.reference_key().unwrap(), Some(13));
        assert!(req.validate().is_ok());
        req.full = false;
        assert!(req.validate().is_err());
        req.full = true;
        req.device = "demo".into();
        assert!(req.validate().is_err());
        req.device = "en7".into();
        for id in [
            "",
            "0",
            "01",
            "+1",
            "-1",
            "1 OR 1=1",
            "1.0",
            "9223372036854775808",
        ] {
            req.reference_id = Some(id.into());
            assert!(req.validate().is_err(), "{id}");
        }
    }

    #[derive(Deserialize)]
    struct Case {
        name: String,
        target: u32,
        link: u32,
        peer: Option<u32>,
        upload: Option<f64>,
        download: Option<f64>,
        status: String,
    }
    #[test]
    fn shared_rates() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../../../tests/e2e/rates.json")).unwrap();
        for c in cases {
            assert_eq!(
                assess(c.target, c.link, c.peer, c.upload, c.download).0,
                c.status,
                "{}",
                c.name
            )
        }
    }
    #[test]
    fn progress_preserves_samples_without_transfer_ticks() {
        let req = Request {
            label: "Desk".into(),
            reference_id: None,
            device: "demo".into(),
            target: 1000,
            full: true,
            peer: None,
            server: String::new(),
            scenario: "healthy".into(),
        };
        let events = std::cell::RefCell::new(Vec::new());
        let row = simulate(
            &req,
            &AtomicBool::new(false),
            &|v| {
                events.borrow_mut().push(v);
                Ok(())
            },
            Duration::ZERO,
        )
        .unwrap();
        let events = events.into_inner();
        let names: Vec<_> = events
            .iter()
            .map(|v| v["event"].as_str().unwrap())
            .collect();
        assert_eq!(&names[..2], ["link", "ping"]);
        assert!(names.len() <= 15);
        assert_eq!(&names[names.len() - 2..], ["upload", "download"]);
        assert_eq!(row["trace"].split(',').count(), 50);
        assert_eq!(
            events[events.len() - 3]["data"]["values"]
                .as_array()
                .unwrap()
                .len(),
            50
        );
    }

    #[test]
    fn cancellation_at_each_phase() {
        let req = Request {
            label: "Jack".into(),
            reference_id: None,
            device: "demo".into(),
            target: 1000,
            full: true,
            peer: None,
            server: String::new(),
            scenario: "healthy".into(),
        };
        for step in ["link", "ping", "upload", "download"] {
            let stop = AtomicBool::new(false);
            let result = simulate(
                &req,
                &stop,
                &|v| {
                    if v["event"] == step {
                        stop.store(true, Ordering::Release)
                    }
                    Ok(())
                },
                Duration::ZERO,
            );
            assert_eq!(result.unwrap_err(), "Cancelled");
        }
    }
}
