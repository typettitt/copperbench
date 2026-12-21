//! Linux and Windows scoring for completed, validated Full measurements.
//! The live macOS path still calls scripts/cable_speed.py.
#[cfg(test)]
use serde::Deserialize;

pub fn minimum(target: u32, reference: Option<f64>) -> f64 {
    let baseline = f64::from(target) * 0.8;
    let floor = baseline.max(reference.unwrap_or_default() * 0.9);
    // Like Python round(floor, 1), round the binary float directly to tenths.
    // Multiplying by ten before rounding would introduce a second rounding step.
    format!("{floor:.1}").parse().unwrap()
}

pub fn assess(
    target: u32,
    peer: Option<u32>,
    measured: [f64; 2],
    minimums: [f64; 2],
) -> &'static str {
    if peer.is_some_and(|rate| rate < target) {
        "LIMITED"
    } else if measured[0] < minimums[0] || measured[1] < minimums[1] {
        "REVIEW"
    } else {
        "PASS"
    }
}

// Saved reference speeds arrive as strings in the Python results store.
#[cfg(test)]
#[derive(Deserialize)]
struct Reference {
    upload: String,
    download: String,
}

#[cfg(test)]
#[derive(Deserialize)]
struct Case {
    name: String,
    target: u32,
    peer: Option<u32>,
    reference: Option<Reference>,
    upload: f64,
    download: f64,
    up_min: f64,
    down_min: f64,
    status: String,
}

#[test]
fn shared_full_scoring() {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("../../../tests/e2e/scoring.json")).unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let reference = case.reference.as_ref();
        let up = minimum(case.target, reference.map(|r| r.upload.parse().unwrap()));
        let down = minimum(case.target, reference.map(|r| r.download.parse().unwrap()));
        assert_eq!([up, down], [case.up_min, case.down_min], "{}", case.name);
        assert_eq!(
            assess(
                case.target,
                case.peer,
                [case.upload, case.download],
                [up, down]
            ),
            case.status,
            "{}",
            case.name
        );
    }
}
