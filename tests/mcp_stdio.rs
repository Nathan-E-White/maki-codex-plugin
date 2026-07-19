use serde_json::{Value, json};
use tempfile::tempdir;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
};

async fn request(
    stdin: &mut tokio::process::ChildStdin,
    lines: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    value: Value,
) -> Value {
    stdin
        .write_all(serde_json::to_string(&value).unwrap().as_bytes())
        .await
        .unwrap();
    stdin.write_all(b"\n").await.unwrap();
    stdin.flush().await.unwrap();
    loop {
        let line = tokio::time::timeout(std::time::Duration::from_secs(5), lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();
        if response.get("id") == value.get("id") {
            return response;
        }
    }
}

#[tokio::test]
async fn initializes_lists_exact_catalog_and_serves_dashboard() {
    let state = tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_maki-codex"))
        .arg("mcp")
        .env("MAKI_CODEX_STATE_ROOT", state.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();

    let initialized = request(&mut stdin, &mut lines, json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}})).await;
    assert_eq!(initialized["result"]["capabilities"]["tools"], json!({}));
    assert_eq!(initialized["result"]["serverInfo"]["name"], "maki-codex");
    stdin
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
        .await
        .unwrap();

    let tools = request(
        &mut stdin,
        &mut lines,
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}),
    )
    .await;
    let names = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(names.len(), 13);
    for operation in maki_codex::catalog::OPERATIONS {
        assert!(names.contains(&operation.name));
    }
    for tool in tools["result"]["tools"].as_array().unwrap() {
        assert!(tool["annotations"].is_object());
        assert_eq!(tool["outputSchema"]["type"], "object");
        assert_eq!(tool["_meta"]["ui/outputTemplate"], "ui://maki/run-console");
    }
    let enrollment = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "maki_plan_enrollment")
        .unwrap();
    assert!(enrollment["inputSchema"]["properties"]["allowed_tools"].is_object());

    let resources = request(
        &mut stdin,
        &mut lines,
        json!({"jsonrpc":"2.0","id":3,"method":"resources/list","params":{}}),
    )
    .await;
    assert_eq!(
        resources["result"]["resources"][0]["uri"],
        "ui://maki/run-console"
    );
    let dashboard = request(&mut stdin, &mut lines, json!({"jsonrpc":"2.0","id":4,"method":"resources/read","params":{"uri":"ui://maki/run-console"}})).await;
    assert!(
        dashboard["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Maki Run Console")
    );
    child.kill().await.unwrap();
}
