use chrono::Utc;
use maki_codex::{
    enrollment::observed_repository_identity, gate::hash_allowlist, model::ExecutionCapsule,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet, os::unix::fs::PermissionsExt, path::Path, process::Command as StdCommand,
};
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

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = StdCommand::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

fn tool_data(response: &Value) -> Value {
    if let Some(data) = response.pointer("/result/structuredContent/data") {
        return data.clone();
    }
    let text = response
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("tool response has no data: {response:#}"));
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|value| value.get("data").cloned())
        .unwrap_or_else(|| panic!("tool text has no data: {text}"))
}

#[tokio::test]
async fn initializes_lists_exact_catalog_and_serves_dashboard() {
    let state = tempdir().unwrap();
    let project = tempdir().unwrap();
    git(project.path(), &["init", "-q"]);
    git(
        project.path(),
        &["config", "user.email", "mcp-smoke@example.invalid"],
    );
    git(project.path(), &["config", "user.name", "MCP Smoke"]);
    git(project.path(), &["config", "commit.gpgsign", "false"]);
    std::fs::write(project.path().join("README.md"), "mcp e2e\n").unwrap();
    git(project.path(), &["add", "README.md"]);
    git(project.path(), &["commit", "-q", "-m", "baseline"]);
    let identity = observed_repository_identity(project.path()).unwrap();

    let profile = tempdir().unwrap();
    let auth = profile.path().join("state/maki/auth");
    std::fs::create_dir_all(&auth).unwrap();
    let credential = auth.join("provider.json");
    std::fs::write(&credential, r#"{"api_key":"fixture"}"#).unwrap();
    std::fs::set_permissions(&credential, std::fs::Permissions::from_mode(0o600)).unwrap();
    let fake = state.path().join("fake-maki");
    std::fs::write(
        &fake,
        "#!/bin/zsh\nif [[ ${1:-} == models ]]; then print provider/model; exit 0; fi\nread -r input\ntouch generated.txt\nprint -r -- '{\"type\":\"result\",\"subtype\":\"success\",\"result\":\"done\"}'\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_maki-codex"))
        .arg("mcp")
        .env("MAKI_CODEX_STATE_ROOT", state.path())
        .env("MAKI_CODEX_MAKI_BIN", &fake)
        .env("MAKI_PROFILE", profile.path())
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
    assert_eq!(
        initialized["result"]["instructions"],
        "Guarded, capsule-bound delegation to packaged Maki over local STDIO only."
    );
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

    let check = "test -f generated.txt";
    let planned = request(
        &mut stdin,
        &mut lines,
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"maki_plan_enrollment","arguments":{
            "project_path":project.path(),
            "repository_identity":identity,
            "allowed_models":["provider/model"],
            "allowed_bash":[check],
            "allowed_network":["unrestricted-child-network"]
        }}}),
    ).await;
    let enrollment_token = tool_data(&planned)["sealed_token"]
        .as_str()
        .unwrap()
        .to_owned();
    let enrolled = request(
        &mut stdin,
        &mut lines,
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"maki_execute_enrollment","arguments":{"sealed_token":enrollment_token}}}),
    ).await;
    let enrollment_id = tool_data(&enrolled)["id"].as_str().unwrap().to_owned();

    let now = Utc::now();
    let mut capsule =
        ExecutionCapsule::fixture(project.path(), now, now + chrono::Duration::minutes(15));
    capsule.canonical_project_path = project
        .path()
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    capsule.repository_identity = observed_repository_identity(project.path()).unwrap();
    capsule.base_ref = "HEAD".into();
    capsule.base_commit = git(project.path(), &["rev-parse", "HEAD"]);
    capsule.brief = "Create generated.txt so the sealed MCP end-to-end check passes".into();
    capsule.brief_digest = hex::encode(Sha256::digest(capsule.brief.as_bytes()));
    capsule.acceptance_criteria = vec!["generated.txt exists".into()];
    capsule.requested_checks = vec![check.into()];
    capsule.requested_model = "provider/model".into();
    capsule.allowed_provider = "provider".into();
    capsule.allowed_model = "model".into();
    capsule.skills_hash = hash_allowlist(&BTreeSet::new());
    capsule.mcps_hash = hash_allowlist(&BTreeSet::new());
    capsule.capabilities.bash.insert(check.into());
    capsule.capabilities.tools.insert("Bash".into());
    capsule
        .capabilities
        .network
        .insert("unrestricted-child-network".into());
    capsule.worktree.path = state
        .path()
        .join(format!("worktrees/{}", capsule.request_id))
        .to_string_lossy()
        .into_owned();

    std::fs::write(&credential, "{}").unwrap();
    let not_ready = request(
        &mut stdin,
        &mut lines,
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"maki_plan_delegation","arguments":{"enrollment_id":enrollment_id,"capsule":capsule.clone()}}}),
    ).await;
    assert!(
        not_ready["error"]["message"]
            .as_str()
            .unwrap()
            .contains("no usable authentication material")
    );
    std::fs::write(&credential, r#"{"api_key":"fixture"}"#).unwrap();
    let delegation = request(
        &mut stdin,
        &mut lines,
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"maki_plan_delegation","arguments":{"enrollment_id":enrollment_id,"capsule":capsule}}}),
    ).await;
    let delegation_token = tool_data(&delegation)["sealed_token"]
        .as_str()
        .unwrap()
        .to_owned();
    let started = request(
        &mut stdin,
        &mut lines,
        json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"maki_start_run","arguments":{"sealed_token":delegation_token}}}),
    ).await;
    let run_id = tool_data(&started)["id"].as_str().unwrap().to_owned();
    let waited = request(
        &mut stdin,
        &mut lines,
        json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"maki_wait_run","arguments":{"run_id":run_id,"wait_seconds":10}}}),
    ).await;
    assert_eq!(tool_data(&waited)["state"], "completed", "{waited:#}");
    let handoff = request(
        &mut stdin,
        &mut lines,
        json!({"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"maki_get_handoff","arguments":{"run_id":run_id}}}),
    ).await;
    assert_eq!(tool_data(&handoff)["branch"], capsule.worktree.branch);
    child.kill().await.unwrap();
}
