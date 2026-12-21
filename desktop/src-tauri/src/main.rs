#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(all(test, unix))]
mod binding;
mod connectivity;
mod engine;
mod links;
#[cfg(any(target_os = "linux", all(test, unix)))]
mod linux;
#[cfg(any(target_os = "linux", all(test, unix)))]
mod linux_live;
#[cfg(any(target_os = "linux", windows, test))]
mod live;
mod platform;
#[cfg(any(target_os = "linux", all(test, unix)))]
mod route;
#[cfg(any(target_os = "linux", windows, test))]
mod scoring;
mod store;
#[cfg(any(windows, test))]
mod windows_live;

use engine::{Request, Result, Row};
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tauri::{AppHandle, Manager, State, ipc::Channel};
use tauri_plugin_dialog::DialogExt;

struct AppState {
    db: Mutex<rusqlite::Connection>,
    active: Mutex<Option<Arc<AtomicBool>>>,
    root: PathBuf,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

const SIMULATION: bool = cfg!(debug_assertions);
const SMOKE: bool = cfg!(all(debug_assertions, feature = "smoke"));

// A handoff supplies editable defaults only. The normal adapter, subnet and
// route checks still run when the operator chooses to start a measurement.
#[cfg(any(target_os = "macos", test))]
fn launch_peer(args: &[std::ffi::OsString]) -> Option<Value> {
    let [flag, address, speed_flag, speed] = args else {
        return None;
    };
    if flag != "--copperbench-peer" || speed_flag != "--copperbench-peer-mbps" {
        return None;
    }
    let ip = address.to_str()?.parse::<std::net::Ipv4Addr>().ok()?;
    let rate = speed.to_str()?.parse::<u32>().ok()?;
    if !ip.is_private()
        || speed.to_str()? != rate.to_string()
        || (rate != 0 && !engine::RATES.contains(&rate))
    {
        return None;
    }
    Some(serde_json::json!({"server": ip, "peer": rate}))
}

#[tauri::command]
fn runtime_mode() -> Value {
    let mode = serde_json::json!({"simulation": SIMULATION, "platform": std::env::consts::OS});
    #[cfg(target_os = "macos")]
    if !SMOKE && let Some(peer) = launch_peer(&std::env::args_os().skip(1).collect::<Vec<_>>()) {
        let mut mode = mode;
        mode["launchPeer"] = peer;
        return mode;
    }
    mode
}

#[tauri::command]
async fn probe(app: AppHandle, force: bool, peer: String) -> Result<Value> {
    if SMOKE {
        return Ok(serde_json::json!({"ports":[],"wifi":null,"wired":null,"route":null}));
    }
    tauri::async_runtime::spawn_blocking(move || {
        links::snapshot(&app.state::<AppState>().root, force, &peer)
    })
    .await
    .map_err(err)?
}
#[tauri::command]
fn history(state: State<AppState>) -> Result<Vec<Row>> {
    let db = state.db.lock().map_err(err)?;
    store::list(&db, 200).map_err(err)
}
#[tauri::command]
fn cancel(state: State<AppState>) -> Result<()> {
    if let Some(stop) = state.active.lock().map_err(err)?.as_ref() {
        stop.store(true, Ordering::Release)
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum RunMode {
    Simulation,
    Live,
}

// The frontend may be stale or invoke start directly. Resolve dispatch before
// reserving a run, touching history, or spawning any work.
fn run_mode(request: &Request) -> Result<RunMode> {
    let mode = match request.device.as_str() {
        "demo" if !SIMULATION => return Err("Simulations are disabled in this build.".into()),
        "demo" => RunMode::Simulation,
        _ if SMOKE => return Err("Smoke tests only support simulations.".into()),
        _ => RunMode::Live,
    };
    request.validate()?;
    Ok(mode)
}

// Multiple app instances can be open after a handoff. Keep the file in
// place so every opener locks the same inode, even after a process crash.
fn lock_live(dir: &std::path::Path) -> Result<std::fs::File> {
    let file = std::fs::File::options()
        // Windows cannot lock an append-only handle.
        .read(true)
        .append(true)
        .create(true)
        .open(dir.join("live.lock"))
        .map_err(err)?;
    file.try_lock().map_err(|e| match e {
        std::fs::TryLockError::WouldBlock => {
            "Another CopperBench window is testing. Wait for it to finish.".to_owned()
        }
        std::fs::TryLockError::Error(e) => e.to_string(),
    })?;
    Ok(file)
}

#[tauri::command]
async fn start(app: AppHandle, request: Request, events: Channel<Value>) -> Result<Row> {
    let mode = run_mode(&request)?;
    let stop = Arc::new(AtomicBool::new(false));
    {
        let state = app.state::<AppState>();
        let mut active = state.active.lock().map_err(err)?;
        if active.is_some() {
            return Err("A test is already running.".into());
        }
        *active = Some(stop.clone());
    }
    let root = app.state::<AppState>().root.clone();
    let worker = app.clone();
    let token = stop.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let emit = |event| events.send(event).map_err(err);
        if mode == RunMode::Simulation {
            engine::simulate(&request, &token, &emit, Duration::from_millis(45))
        } else {
            let _live = lock_live(&worker.path().app_local_data_dir().map_err(err)?)?;
            let reference = if let Some(id) = request.reference_key()? {
                let state = worker.state::<AppState>();
                let db = state.db.lock().map_err(err)?;
                Some(store::reference(&db, id).map_err(err)?)
            } else {
                None
            };
            platform::run(&root, &request, reference.as_ref(), &token, &emit)
        }
    })
    .await;
    let state = app.state::<AppState>();
    let mut active = state.active.lock().map_err(err)?;
    *active = None;
    engine::check_stop(&stop)?;
    let mut row = result.map_err(err)??;
    let db = state.db.lock().map_err(err)?;
    let id = store::save(&db, &row).map_err(err)?;
    row.insert("id".into(), id.to_string());
    Ok(row)
}

#[tauri::command]
async fn csv_file(app: AppHandle, importing: bool) -> Result<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let picker = app.dialog().file().add_filter("CopperBench CSV", &["csv"]);
        let file = if importing {
            picker.blocking_pick_file()
        } else {
            picker
                .set_file_name("CopperBench-export.csv")
                .blocking_save_file()
        };
        let Some(file) = file else {
            return Ok(String::new());
        };
        let path = file.into_path().map_err(err)?;
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
        {
            return Err("Choose a .csv file.".into());
        }
        let state = app.state::<AppState>();
        let mut db = state.db.lock().map_err(err)?;
        if importing {
            let n = store::import(&mut db, &path).map_err(err)?;
            Ok(format!("Imported {n} runs."))
        } else {
            store::export(&db, &path).map_err(err)?;
            Ok("History exported.".into())
        }
    })
    .await
    .map_err(err)?
}

#[cfg(all(debug_assertions, feature = "smoke"))]
#[tauri::command]
fn smoke_done(app: AppHandle, error: String) {
    if error.is_empty() {
        println!("Native simulation passed");
        app.exit(0)
    } else {
        eprintln!("{error}");
        app.exit(1)
    }
}

// Only load the packaged UI or, during development, the fixed Vite origin.
fn local_navigation(url: &tauri::Url) -> bool {
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match (url.scheme(), url.host_str(), url.port()) {
        ("tauri", Some("localhost"), None) => true,
        ("http", Some("tauri.localhost"), None) => cfg!(target_os = "windows"),
        ("http", Some("127.0.0.1"), Some(1420)) => cfg!(dev),
        _ => false,
    }
}

fn main() {
    let builder = tauri::Builder::default().plugin(
        tauri::plugin::Builder::<tauri::Wry>::new("local-navigation")
            .on_navigation(|_, url| local_navigation(url))
            .build(),
    );
    #[cfg(all(debug_assertions, feature = "smoke"))]
    let builder = builder
        .on_page_load(|window, payload| {
            if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) {
                window.eval(include_str!("../../tests/native.js")).unwrap();
            }
        })
        .invoke_handler(tauri::generate_handler![
            runtime_mode,
            probe,
            history,
            start,
            cancel,
            csv_file,
            smoke_done
        ]);
    #[cfg(not(all(debug_assertions, feature = "smoke")))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        runtime_mode,
        probe,
        history,
        start,
        cancel,
        csv_file
    ]);
    builder
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            #[cfg(all(debug_assertions, feature = "smoke"))]
            let db = {
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_secs(40));
                    eprintln!("Native simulation timed out");
                    std::process::exit(1);
                });
                store::open(std::path::Path::new(":memory:"))?
            };
            #[cfg(not(all(debug_assertions, feature = "smoke")))]
            let db = {
                let dir = app.path().app_local_data_dir()?;
                std::fs::create_dir_all(&dir)?;
                store::open(&dir.join("runs.sqlite3"))?
            };
            app.manage(AppState {
                db: Mutex::new(db),
                active: Mutex::new(None),
                root: app.path().resource_dir()?,
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                if let Ok(active) = state.active.lock()
                    && let Some(stop) = active.as_ref()
                {
                    api.prevent_close();
                    stop.store(true, Ordering::Release);
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("CopperBench could not start");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_stays_in_the_app() {
        let allowed = |s| local_navigation(&tauri::Url::parse(s).unwrap());
        assert!(allowed("tauri://localhost/index.html"));
        assert_eq!(
            allowed("http://tauri.localhost/"),
            cfg!(target_os = "windows")
        );
        assert_eq!(allowed("http://127.0.0.1:1420/"), cfg!(dev));
        for other in [
            "https://example.invalid/",
            "http://127.0.0.1:8080/",
            "http://10.42.0.2/",
            "tauri://localhost.example.invalid/",
            "data:text/plain,hello",
            "file:///tmp/example",
        ] {
            assert!(!allowed(other));
        }
    }

    fn request(device: &str) -> Request {
        serde_json::from_value(serde_json::json!({
            "device":device, "label":"Test", "target":1000, "full":false,
            "scenario":"healthy", "server":"", "simulation":true
        }))
        .unwrap()
    }

    #[test]
    fn live_lock_excludes_other_openers_until_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let held = lock_live(dir.path()).unwrap();
        assert!(
            lock_live(dir.path())
                .unwrap_err()
                .contains("Another CopperBench")
        );
        drop(held);
        assert!(lock_live(dir.path()).is_ok());
    }

    #[test]
    fn launch_peer_requires_exact_private_address_and_supported_rate() {
        let args = |ip: &str, mbps: &str| {
            ["--copperbench-peer", ip, "--copperbench-peer-mbps", mbps]
                .map(std::ffi::OsString::from)
        };
        for rate in [0, 100, 1000, 2500, 5000, 10000] {
            assert_eq!(
                launch_peer(&args("10.42.0.2", &rate.to_string())),
                Some(serde_json::json!({"server":"10.42.0.2","peer":rate}))
            );
        }
        for ip in [
            "localhost",
            "0.0.0.0",
            "127.0.0.1",
            "192.0.2.1",
            "224.0.0.1",
            "10.0.0.01",
            "10.0.0.1:5201",
            "::1",
        ] {
            assert!(launch_peer(&args(ip, "1000")).is_none());
        }
        for rate in ["", "01000", "+1000", "-1", "1001", "1000;"] {
            assert!(launch_peer(&args("10.42.0.2", rate)).is_none());
        }
        let mut extra = args("172.16.1.2", "1000").to_vec();
        assert!(launch_peer(&extra[..3]).is_none());
        extra.push("--start".into());
        assert!(launch_peer(&extra).is_none());
    }

    #[test]
    fn runtime_mode_reports_native_platform_and_build_policy() {
        assert_eq!(
            runtime_mode(),
            serde_json::json!({
                "platform": std::env::consts::OS, "simulation": cfg!(debug_assertions)
            })
        );
    }

    #[test]
    fn smoke_is_the_only_mode_that_rejects_a_live_request_at_dispatch() {
        let selected = run_mode(&request("en7"));
        if cfg!(all(debug_assertions, feature = "smoke")) {
            assert!(selected.is_err());
        } else {
            assert_eq!(selected.unwrap(), RunMode::Live);
        }
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn release_blocks_direct_demo_requests_even_if_smoke_feature_is_enabled() {
        for full in [false, true] {
            let mut req = request("demo");
            req.full = full;
            assert!(req.validate().is_ok());
            assert_eq!(
                run_mode(&req).unwrap_err(),
                "Simulations are disabled in this build."
            );
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn debug_accepts_only_valid_simulations() {
        let mut req = request("demo");
        assert_eq!(run_mode(&req).unwrap(), RunMode::Simulation);
        req.scenario = "invalid".into();
        assert!(run_mode(&req).is_err());
    }
}
