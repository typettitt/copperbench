//! Process-level policy checks. Send raw MCP messages so no SDK client can
//! prefilter hidden tools, invalid arguments or oversized frames for us.
use serde_json::{Value, json};
use std::{process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
    time::timeout,
};

const VERSION: &str = "2026-07-28";
const DEADLINE: Duration = Duration::from_secs(10);
const PRIVATE: &str = "private-device-10.42.0.7";

fn binary() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_copperbench-mcp"));
    command.kill_on_drop(true);
    command
}

fn request(id: u32, method: &str, mut params: Value) -> String {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": VERSION,
        "io.modelcontextprotocol/clientInfo": {"name": PRIVATE, "version":"1"},
        "io.modelcontextprotocol/clientCapabilities": {}
    });
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string()
}

fn call(id: u32, tool: &str, arguments: Value) -> String {
    request(id, "tools/call", json!({"name":tool,"arguments":arguments}))
}

// Pipeline the whole batch. Drain both pipes while writing to avoid blocking
// when the child replies faster than the platform's pipe buffer can hold.
async fn session(flags: &[&str], frames: Vec<String>) -> (Vec<Value>, String) {
    timeout(DEADLINE, async {
        let mut child = binary()
            .args(flags)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut stderr = child.stderr.take().unwrap();
        let mut audit = String::new();
        let count = frames.len();
        let exchange = async {
            let send = async {
                for line in frames {
                    input.write_all(line.as_bytes()).await.unwrap();
                    input.write_all(b"\n").await.unwrap();
                }
            };
            let receive = async {
                let mut replies = Vec::new();
                for _ in 0..count {
                    let line = output.next_line().await.unwrap().expect("response");
                    let value: Value = serde_json::from_str(&line).expect("JSON-RPC stdout only");
                    assert_eq!(value["jsonrpc"], "2.0");
                    replies.push(value);
                }
                replies.sort_by_key(|v| v["id"].as_u64());
                for (index, reply) in replies.iter().enumerate() {
                    assert_eq!(reply["id"], index + 1);
                }
                replies
            };
            let (_, replies) = tokio::join!(send, receive);
            drop(input);
            assert!(output.next_line().await.unwrap().is_none());
            assert!(child.wait().await.unwrap().success());
            replies
        };
        let (replies, read) = tokio::join!(exchange, stderr.read_to_string(&mut audit));
        read.unwrap();
        (replies, audit)
    })
    .await
    .expect("bounded stdio session")
}

async fn catalog(flags: &[&str], expected: &[&str]) {
    let (replies, audit) = session(
        flags,
        vec![
            request(1, "server/discover", json!({})),
            request(2, "tools/list", json!({})),
        ],
    )
    .await;
    assert!(audit.is_empty());
    let info = &replies[0]["result"];
    assert!(info["capabilities"]["tools"].is_object());
    assert_eq!(
        info["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        env!("CARGO_PKG_NAME")
    );
    let tools = replies[1]["result"]["tools"].as_array().unwrap();
    let expected: Vec<_> = expected
        .iter()
        .copied()
        .filter(|name| cfg!(debug_assertions) || *name != "simulate")
        .collect();
    assert_eq!(tools.len(), expected.len());
    let contract: Value = serde_json::from_str(include_str!("../tool-contract.json")).unwrap();
    for name in &expected {
        let tool = tools.iter().find(|tool| tool["name"] == *name).unwrap();
        assert_eq!(
            tool, &contract[*name],
            "Review changes to the MCP contract for {name}"
        );
        let action = matches!(*name, "prepare_peer" | "launch_desktop");
        assert_eq!(tool["annotations"]["readOnlyHint"], !action);
        assert_eq!(tool["annotations"]["openWorldHint"], action);
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    }
}

#[tokio::test]
async fn startup_selects_exact_tool_set() {
    catalog(&[], &["simulate"]).await;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    catalog(&["--allow-inventory"], &["simulate", "list_adapters"]).await;
    #[cfg(target_os = "linux")]
    {
        catalog(&["--allow-route"], &["simulate", "check_route"]).await;
        catalog(
            &["--allow-inventory", "--allow-route"],
            &["simulate", "list_adapters", "check_route"],
        )
        .await;
    }
}

#[tokio::test]
async fn unknown_and_unsupported_options_fail_before_serving() {
    for options in [
        &["--allow-unknown"][..],
        &["--existing-peer=-option,10.0.0.1"],
        &["--allow-peer-start=peer,8.8.8.8"],
        &["--allow-launch=/bin/sh"],
        &[
            "--existing-peer=peer,10.0.0.1",
            "--allow-peer-start=peer,10.0.0.1",
        ],
        &["--existing-peer=a;whoami,10.0.0.1"],
        &["--audit", "--audit"],
        #[cfg(not(target_os = "linux"))]
        &["--allow-route"],
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        &["--allow-inventory"],
    ] {
        let output = timeout(
            DEADLINE,
            binary().args(options).stdin(Stdio::null()).output(),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("option"));
    }
}

#[tokio::test]
async fn default_rejects_direct_calls_to_hidden_tools() {
    let (replies, audit) = session(
        &[],
        vec![
            call(1, "list_adapters", json!({})),
            call(
                2,
                "check_route",
                json!({"device":PRIVATE,"source":"10.42.0.7","destination":"10.42.0.8"}),
            ),
            call(3, "simulate", json!({})),
            call(4, "prepare_peer", json!({})),
            call(5, "launch_desktop", json!({})),
        ],
    )
    .await;
    for reply in replies.iter().take(2).chain(&replies[3..]) {
        assert!(reply["error"]["code"].is_number());
        assert!(reply.get("result").is_none());
    }
    if cfg!(debug_assertions) {
        assert_eq!(replies[2]["result"]["structuredContent"]["simulated"], true);
    } else {
        assert!(replies[2]["error"]["code"].is_number());
        assert!(replies[2].get("result").is_none());
    }
    assert!(audit.is_empty());
}

#[cfg(debug_assertions)]
#[tokio::test]
async fn audit_excludes_client_metadata_arguments_results_and_unknown_names() {
    let (replies, audit) = session(
        &["--audit"],
        vec![
            call(1, "simulate", json!({})),
            call(2, "simulate", json!({"mode":"quick","scenario":"busy"})),
            call(3, "simulate", json!({"scenario":PRIVATE})),
            call(4, PRIVATE, json!({})),
        ],
    )
    .await;
    assert_eq!(replies[0]["result"]["isError"], false);
    assert_eq!(replies[1]["result"]["isError"], true);
    assert!(replies[2].get("error").is_some() || replies[2]["result"]["isError"] == true);
    assert!(replies[3].get("error").is_some());
    assert!(
        !replies
            .iter()
            .any(|reply| reply.to_string().contains(PRIVATE))
    );
    assert!(!audit.contains(PRIVATE));
    let mut outcomes = Vec::new();
    for line in audit.lines() {
        let event: Value = serde_json::from_str(line).expect("one JSON object per audit line");
        let tool = event["tool"].as_str().unwrap();
        let outcome = event["outcome"].as_str().unwrap();
        assert_eq!(event.as_object().unwrap().len(), 3);
        assert!(event["timestamp_ms"].is_u64());
        outcomes.push(format!("{tool}/{outcome}"));
    }
    outcomes.sort();
    assert_eq!(
        outcomes,
        [
            "simulate/error",
            "simulate/invalid",
            "simulate/ok",
            "unknown/denied"
        ]
    );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn inventory_accepts_no_arguments_and_does_not_grant_route_access() {
    let (replies, _) = session(
        &["--allow-inventory"],
        vec![
            call(1, "list_adapters", json!({"device":PRIVATE})),
            call(
                2,
                "check_route",
                json!({"device":PRIVATE,"source":"10.42.0.7","destination":"10.42.0.8"}),
            ),
        ],
    )
    .await;
    assert_eq!(replies[0]["result"]["isError"], true);
    assert!(
        replies[0]["result"]["structuredContent"]["error"]
            .as_str()
            .unwrap()
            .contains("no arguments")
    );
    assert!(replies[1]["error"]["code"].is_number());
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn rejected_inspection_attempts_count_against_the_probe_budget() {
    // Invalid parameters exercise the inspection gate without reading any hardware.
    let mut calls: Vec<_> = (1..=6)
        .map(|id| call(id, "list_adapters", json!({"unexpected":PRIVATE})))
        .collect();
    calls.push(call(7, PRIVATE, json!({})));
    let (replies, audit) = session(&["--audit", "--allow-inventory"], calls).await;
    let mut limited = 0;
    for reply in &replies[..6] {
        let result = &reply["result"];
        assert_eq!(result["isError"], true);
        match result["structuredContent"]["error"].as_str().unwrap() {
            "Rate limit reached. Retry after one second." => limited += 1,
            "This tool takes no arguments." => (),
            other => panic!("unexpected denial: {other}"),
        }
    }
    assert_eq!(limited, 1);
    // The general attempt budget remains independent.
    assert!(replies[6]["error"]["code"].is_number());
    assert!(!audit.contains(PRIVATE));
    assert!(!replies.iter().any(|r| r.to_string().contains(PRIVATE)));
    let events: Vec<Value> = audit
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(events.len(), 7);
    assert_eq!(
        events
            .iter()
            .filter(|e| e["tool"] == "list_adapters" && e["outcome"] == "rate_limited")
            .count(),
        1
    );
}

#[tokio::test]
async fn burst_is_limited_without_losing_rpc_responses() {
    let calls = (1..=48).map(|id| call(id, "simulate", json!({}))).collect();
    let (replies, audit) = session(&[], calls).await;
    assert!(audit.is_empty());
    let mut limited = 0;
    for reply in &replies {
        let result = &reply["result"];
        if result["isError"] == true {
            assert!(
                result["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("Rate limit")
            );
            limited += 1;
        } else if cfg!(debug_assertions) {
            assert_eq!(result["structuredContent"]["simulated"], true);
        } else {
            assert!(reply["error"]["code"].is_number());
        }
    }
    assert!(limited > 0 && limited < replies.len());
}

#[tokio::test]
async fn oversized_request_is_rejected_and_the_next_frame_survives() {
    // Whitespace keeps this a valid request that would otherwise succeed.
    let mut oversized = request(1, "tools/list", json!({}));
    oversized.push_str(&" ".repeat(64 * 1024));
    let (replies, _) = session(&[], vec![oversized, request(2, "tools/list", json!({}))]).await;
    assert!(replies[0]["error"]["code"].is_number());
    assert!(replies[1]["result"]["tools"].is_array());
}

#[cfg(not(debug_assertions))]
#[tokio::test]
async fn release_denies_simulation_even_with_all_grants() {
    let flags = [
        "--audit",
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        "--allow-inventory",
        #[cfg(target_os = "linux")]
        "--allow-route",
    ];
    let (response, audit) = session(&flags, vec![call(1, "simulate", json!({}))]).await;
    assert!(response[0]["error"]["code"].is_number());
    assert!(!response[0].to_string().contains("simulate"));
    assert_eq!(
        serde_json::from_str::<Value>(&audit).unwrap()["outcome"],
        "denied"
    );
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn fixed_peer_and_launch_require_grants_and_preparation() {
    let home = tempfile::tempdir().unwrap();
    let bundle = home.path().join("CopperBench.app");
    std::fs::create_dir(&bundle).unwrap();
    let launch = format!(
        "--allow-launch={}",
        bundle.canonicalize().unwrap().display()
    );
    let peer = "--existing-peer=peer,10.42.0.2";
    catalog(&[peer], &["simulate", "prepare_peer"]).await;
    catalog(
        &["--allow-peer-start=peer,10.42.0.2", &launch],
        &["simulate", "prepare_peer", "launch_desktop"],
    )
    .await;
    for (name, args, expected) in [
        (
            "prepare_peer",
            json!({"host":PRIVATE}),
            "This tool takes no arguments.",
        ),
        (
            "launch_desktop",
            json!({"path":PRIVATE}),
            "This tool takes no arguments.",
        ),
        ("launch_desktop", json!({}), "Run prepare_peer first."),
    ] {
        let (replies, audit) =
            session(&[peer, &launch, "--audit"], vec![call(1, name, args)]).await;
        assert_eq!(replies[0]["result"]["structuredContent"]["error"], expected);
        assert!(
            !audit.contains(PRIVATE)
                && !audit.contains("10.42")
                && !audit.contains("CopperBench.app")
        );
    }
}
