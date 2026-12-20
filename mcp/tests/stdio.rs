#[cfg(any(debug_assertions, target_os = "linux", target_os = "macos"))]
use rmcp::model::CallToolRequestParams;
use rmcp::{ServiceExt, transport::TokioChildProcess};
#[cfg(any(debug_assertions, target_os = "linux"))]
use serde_json::json;
use tokio::process::Command;

#[tokio::test]
async fn agent_session() {
    tokio::time::timeout(std::time::Duration::from_secs(30), exercise())
        .await
        .expect("stdio deadline");
}

async fn exercise() {
    let folder = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_copperbench-mcp"));
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    command.arg("--allow-inventory");
    #[cfg(target_os = "linux")]
    command.arg("--allow-route");
    // A host-provided temporary root can be missing or controlled by a different
    // principal. The embedded Mac probe must never stage executable code there.
    #[cfg(target_os = "macos")]
    command.env("TMPDIR", folder.path().join("missing"));
    command.current_dir(folder.path());
    let server = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
    let tools = server.list_all_tools().await.unwrap();
    assert_eq!(
        tools.len(),
        usize::from(cfg!(debug_assertions))
            + usize::from(cfg!(any(target_os = "linux", target_os = "macos")))
            + usize::from(cfg!(target_os = "linux"))
    );
    assert_eq!(
        tools.iter().any(|t| t.name == "simulate"),
        cfg!(debug_assertions)
    );
    assert_eq!(
        tools.iter().any(|t| t.name == "check_route"),
        cfg!(target_os = "linux")
    );
    #[cfg(debug_assertions)]
    {
        let schema = &tools
            .iter()
            .find(|t| t.name == "simulate")
            .unwrap()
            .input_schema;
        assert!(schema.get("required").is_none_or(|r| r == &json!([])));
        assert!(
            tools
                .iter()
                .all(|t| t.annotations.as_ref().unwrap().read_only_hint == Some(true))
        );
        for (args, expected) in [
            (json!({}), "PASS"),
            (json!({"mode":"quick","scenario":"loss"}), "CHECK"),
            (json!({"scenario":"slow"}), "REVIEW"),
            (json!({"scenario":"busy"}), "INCONCLUSIVE"),
            (json!({"target_mbps":2500,"peer_mbps":1000}), "LIMITED"),
            (json!({"scenario":"downshift"}), "CHECK"),
        ] {
            let result = server
                .call_tool(
                    CallToolRequestParams::new("simulate")
                        .with_arguments(args.as_object().unwrap().clone()),
                )
                .await
                .unwrap();
            let value = result.structured_content.unwrap();
            assert_eq!(value["simulated"], true);
            assert_eq!(value["result"]["status"], expected);
            assert_eq!(value["result"]["device"], "demo");
        }
        for bad in [
            json!({"target_mbps":42}),
            json!({"target_mbps":null}),
            json!({"mode":"quick","scenario":"busy"}),
            json!({"device":"en0"}),
            json!({"server":"example.org"}),
        ] {
            let rejected = server
                .call_tool(
                    CallToolRequestParams::new("simulate")
                        .with_arguments(bad.as_object().unwrap().clone()),
                )
                .await;
            if let Ok(result) = rejected {
                assert_eq!(result.is_error, Some(true));
            }
        }
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let inventory = server
            .call_tool(CallToolRequestParams::new("list_adapters"))
            .await
            .unwrap();
        let data = inventory.structured_content.unwrap();
        assert_eq!(data["platform"], std::env::consts::OS);
        assert!(data["adapters"].is_array());
    }
    #[cfg(target_os = "linux")]
    {
        // These cases stop before spawning ip. Even on a host with no NIC,
        // validate the MCP error envelope and never accept a different adapter.
        for (destination, reason) in [
            ("192.0.2.1", "Supply two distinct private IPv4 addresses."),
            ("10.42.0.3", "Supply two distinct private IPv4 addresses."),
            ("10.42.0.2", "Unknown wired adapter."),
        ] {
            let arguments = json!({
                "device": "absent/adapter",
                "source": "10.42.0.3",
                "destination": destination
            });
            let result = server
                .call_tool(
                    CallToolRequestParams::new("check_route")
                        .with_arguments(arguments.as_object().unwrap().clone()),
                )
                .await
                .unwrap();
            assert_eq!(result.is_error, Some(true));
            assert_eq!(
                result.structured_content.unwrap(),
                json!({"matches": false, "error": reason})
            );
        }
    }
    server.cancel().await.unwrap();
    assert_eq!(folder.path().read_dir().unwrap().count(), 0);
}
