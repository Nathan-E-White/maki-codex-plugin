use crate::{
    evidence::{CheckEvidence, EvidenceInput},
    ledger::{LedgerEntry, RunLedger},
    model::{RunEvent, RunState},
    publisher::{SystemCommandRunner, commit_verified, publish_draft},
    state::RunStore,
};
use anyhow::Context;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{path::Path, process::Stdio};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
};
use uuid::Uuid;

const MAKI_CORE_TOOLS: &[&str] = &[
    "Bash",
    "Batch",
    "CodeExecution",
    "Edit",
    "MultiEdit",
    "Glob",
    "Grep",
    "Index",
    "Memory",
    "Question",
    "Read",
    "Skill",
    "Task",
    "TodoWrite",
    "ViewImage",
    "WebFetch",
    "WebSearch",
    "Write",
];

const PREAPPROVABLE_CORE_TOOLS: &[&str] = &[
    "Edit",
    "MultiEdit",
    "Glob",
    "Grep",
    "Index",
    "Read",
    "TodoWrite",
    "ViewImage",
    "Write",
];

pub fn normalize_stream_line(line: &str) -> anyhow::Result<Option<RunEvent>> {
    let value: Value = serde_json::from_str(line).context("malformed Maki stream JSON")?;
    match value.get("type").and_then(Value::as_str) {
        Some("assistant") => {
            let content = value.pointer("/message/content").unwrap_or(&Value::Null);
            let summary = content
                .as_str()
                .map(str::to_owned)
                .or_else(|| {
                    content.as_array().and_then(|blocks| {
                        blocks.iter().find_map(|block| {
                            block.get("text").and_then(Value::as_str).map(str::to_owned)
                        })
                    })
                })
                .or_else(|| {
                    content.as_array().and_then(|blocks| {
                        let tools = blocks
                            .iter()
                            .filter_map(|block| block.get("name").and_then(Value::as_str))
                            .collect::<Vec<_>>();
                        (!tools.is_empty()).then(|| format!("Maki invoked {}", tools.join(", ")))
                    })
                })
                .unwrap_or_else(|| "Maki made progress".into());
            Ok(Some(RunEvent::Milestone {
                summary: summary.chars().take(500).collect(),
            }))
        }
        Some("control_request") => {
            let tool = value
                .pointer("/request/tool_name")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            Ok(Some(RunEvent::Attention {
                question: format!("Maki requests permission for {tool}"),
            }))
        }
        Some("result") => match value.get("subtype").and_then(Value::as_str) {
            Some("success") => Ok(Some(RunEvent::Completed)),
            other => Ok(Some(RunEvent::Failed {
                message: format!("Maki terminal result: {}", other.unwrap_or("unknown")),
            })),
        },
        Some("system") | Some("user") => Ok(None),
        Some(other) => Ok(Some(RunEvent::Milestone {
            summary: format!("Maki event: {other}"),
        })),
        None => anyhow::bail!("Maki event has no type"),
    }
}

pub async fn run_detached(
    plugin_root: &Path,
    state_root: &Path,
    run_id: Uuid,
) -> anyhow::Result<()> {
    let store = RunStore::new(state_root);
    let mut record = store.load(run_id)?;
    let run_dir = store.run_dir(run_id);
    let ledger = RunLedger::new(run_dir.join("events.ndjson"));
    let resuming = matches!(record.last_event, Some(RunEvent::Resumed));
    transition(&store, &ledger, &mut record, RunEvent::WorkerStarted)?;

    let worktree_path = std::path::PathBuf::from(&record.capsule.worktree.path);
    let worktree = worktree_path.as_path();
    let allowed_worktrees = state_root.join("worktrees");
    std::fs::create_dir_all(&allowed_worktrees)?;
    let worktree_parent = worktree.parent().context("worktree path has no parent")?;
    std::fs::create_dir_all(worktree_parent)?;
    let canonical_parent = worktree_parent.canonicalize()?;
    anyhow::ensure!(
        canonical_parent.starts_with(allowed_worktrees.canonicalize()?),
        "worktree plan escapes managed state root"
    );
    if !resuming {
        anyhow::ensure!(!worktree.exists(), "planned worktree already exists");
        let git = std::process::Command::new("git")
            .args(["worktree", "add", "-b", &record.capsule.worktree.branch])
            .arg(worktree)
            .arg(&record.capsule.base_commit)
            .current_dir(&record.capsule.canonical_project_path)
            .output()?;
        anyhow::ensure!(
            git.status.success(),
            "git worktree add failed: {}",
            String::from_utf8_lossy(&git.stderr)
        );
    } else {
        anyhow::ensure!(worktree.is_dir(), "resume worktree is missing");
    }

    let xdg = run_dir.join("xdg");
    #[cfg(debug_assertions)]
    let fake_binary = std::env::var_os("MAKI_CODEX_MAKI_BIN").map(std::path::PathBuf::from);
    #[cfg(not(debug_assertions))]
    let fake_binary: Option<std::path::PathBuf> = None;
    if fake_binary.is_some() {
        for directory in ["config", "data", "state", "cache"] {
            std::fs::create_dir_all(xdg.join(directory))?;
        }
    } else {
        prepare_profile(&xdg, resuming)?;
        write_permission_profile(&xdg, &record.capsule)?;
    }
    let is_fake = fake_binary.is_some();
    let maki_binary = fake_binary.unwrap_or_else(|| plugin_root.join("bin/maki-darwin-arm64"));
    let sandbox_profile = sandbox_profile(
        worktree,
        &run_dir,
        record
            .capsule
            .capabilities
            .network
            .contains("unrestricted-child-network"),
        Some(&maki_binary),
    )?;
    std::fs::create_dir_all(run_dir.join("tmp"))?;
    let mut command = if is_fake {
        Command::new(maki_binary)
    } else {
        let mut command = Command::new("/usr/bin/sandbox-exec");
        command.args(["-p", &sandbox_profile]);
        command.arg(maki_binary);
        command
    };
    command.args([
        "--print",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--no-commands",
        "--exit-on-done",
    ]);
    let disallowed_tools = disallowed_core_tools(&record.capsule.capabilities.tools);
    if !disallowed_tools.is_empty() {
        command.args(["--disallowed-tools", &disallowed_tools]);
    }
    let preapproved_tools = preapproved_core_tools(&record.capsule.capabilities.tools);
    if !preapproved_tools.is_empty() {
        command.args(["--allowed-tools", &preapproved_tools]);
    }
    if resuming {
        command.args(["--session", &record.session_id.to_string()]);
    } else {
        command.args(["--session-id", &record.session_id.to_string()]);
    }
    command
        .args([
            "--max-turns",
            &record.capsule.max_turns.to_string(),
            "--model",
            &record.capsule.requested_model,
        ])
        .current_dir(worktree)
        .env_clear()
        .env(
            "PATH",
            "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin",
        )
        .env("HOME", run_dir.join("home"))
        .env("LANG", "C.UTF-8")
        .env("TERM", "dumb")
        .env("TMPDIR", run_dir.join("tmp"))
        .env("XDG_CONFIG_HOME", xdg.join("config"))
        .env("XDG_DATA_HOME", xdg.join("data"))
        .env("XDG_STATE_HOME", xdg.join("state"))
        .env("XDG_CACHE_HOME", xdg.join("cache"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn()?;
    let mut stdin = child.stdin.take().context("Maki stdin unavailable")?;
    let stdout = child.stdout.take().context("Maki stdout unavailable")?;
    let stderr = child.stderr.take().context("Maki stderr unavailable")?;
    let mut stderr_task = Some(tokio::spawn(async move {
        let mut bytes = Vec::new();
        stderr
            .take(1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .await
            .map(|_| bytes)
    }));
    let prompt = serde_json::json!({
        "type": "user",
        "message": { "role": "user", "content": format!("Brief:\n{}\n\nAcceptance criteria:\n{}\n\nRequired checks:\n{}", record.capsule.brief, record.capsule.acceptance_criteria.join("\n- "), record.capsule.requested_checks.join("\n- ")) }
    });
    stdin
        .write_all(serde_json::to_string(&prompt)?.as_bytes())
        .await?;
    stdin.write_all(b"\n").await?;
    stdin.flush().await?;

    let started = std::time::Instant::now();
    let deadline = started + std::time::Duration::from_secs(record.capsule.max_seconds);
    let mut lines = BufReader::new(stdout).lines();
    let mut maki_succeeded = false;
    let mut stream_bytes = 0usize;
    loop {
        if run_dir.join("cancel").exists() {
            child.kill().await.ok();
            transition(&store, &ledger, &mut record, RunEvent::Cancelled)?;
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            child.kill().await.ok();
            transition(&store, &ledger, &mut record, RunEvent::BudgetPaused)?;
            return Ok(());
        }
        if !lease_is_alive(&run_dir, started) {
            child.kill().await.ok();
            transition(&store, &ledger, &mut record, RunEvent::LeaseExpired)?;
            return Ok(());
        }
        let line = tokio::time::timeout(std::time::Duration::from_secs(1), lines.next_line()).await;
        match line {
            Ok(Ok(Some(line))) => {
                stream_bytes = stream_bytes.saturating_add(line.len());
                anyhow::ensure!(
                    line.len() <= 1024 * 1024,
                    "Maki stream line exceeds 1 MiB bound"
                );
                anyhow::ensure!(
                    stream_bytes <= 8 * 1024 * 1024,
                    "Maki stream exceeds 8 MiB aggregate bound"
                );
                append_redacted_stream_line(&run_dir.join("stream.ndjson"), &line)?;
                let raw: Value = match serde_json::from_str(&line) {
                    Ok(value) => value,
                    Err(error) => {
                        transition(
                            &store,
                            &ledger,
                            &mut record,
                            RunEvent::Failed {
                                message: format!("malformed Maki stream: {error}"),
                            },
                        )?;
                        child.kill().await.ok();
                        return Ok(());
                    }
                };
                if raw.get("type").and_then(Value::as_str) == Some("control_request") {
                    let tool = raw
                        .pointer("/request/tool_name")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown");
                    let input = raw.pointer("/request/input").unwrap_or(&Value::Null);
                    if !permission_allowed(&record.capsule, worktree, tool, input) {
                        transition(
                            &store,
                            &ledger,
                            &mut record,
                            RunEvent::Attention {
                                question: format!(
                                    "Maki requested non-capsule tool {tool}; a new resume capsule is required"
                                ),
                            },
                        )?;
                        child.kill().await.ok();
                        return Ok(());
                    }
                    let request_id = raw
                        .get("request_id")
                        .and_then(Value::as_str)
                        .context("control request has no request_id")?;
                    if tool.eq_ignore_ascii_case("question") {
                        transition(
                            &store,
                            &ledger,
                            &mut record,
                            RunEvent::Attention {
                                question: question_text(input),
                            },
                        )?;
                        let answer_path = run_dir.join("answer.json");
                        loop {
                            if run_dir.join("cancel").exists() {
                                child.kill().await.ok();
                                transition(&store, &ledger, &mut record, RunEvent::Cancelled)?;
                                return Ok(());
                            }
                            if std::time::Instant::now() >= deadline {
                                child.kill().await.ok();
                                transition(&store, &ledger, &mut record, RunEvent::BudgetPaused)?;
                                return Ok(());
                            }
                            if !lease_is_alive(&run_dir, started) {
                                child.kill().await.ok();
                                transition(&store, &ledger, &mut record, RunEvent::LeaseExpired)?;
                                return Ok(());
                            }
                            if answer_path.exists() {
                                let value: Value =
                                    serde_json::from_slice(&std::fs::read(&answer_path)?)?;
                                let answer = value
                                    .get("answer")
                                    .and_then(Value::as_str)
                                    .context("answer file has no answer")?;
                                anyhow::ensure!(
                                    answer.len() <= 16 * 1024,
                                    "answer exceeds 16 KiB bound"
                                );
                                let response = serde_json::json!({
                                    "type":"control_response",
                                    "response": {
                                        "subtype":"success",
                                        "request_id":request_id,
                                        "response":{
                                            "behavior":"deny",
                                            "message":format!("User answered: {answer}. Use this answer and continue without invoking Question again.")
                                        }
                                    }
                                });
                                stdin
                                    .write_all(serde_json::to_string(&response)?.as_bytes())
                                    .await?;
                                stdin.write_all(b"\n").await?;
                                stdin.flush().await?;
                                std::fs::remove_file(&answer_path)?;
                                record = store.load(record.id)?;
                                break;
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                        }
                        continue;
                    }
                    let response = serde_json::json!({
                        "type":"control_response",
                        "response": {
                            "subtype":"success",
                            "request_id":request_id,
                            "response":{"behavior":"allow"}
                        }
                    });
                    stdin
                        .write_all(serde_json::to_string(&response)?.as_bytes())
                        .await?;
                    stdin.write_all(b"\n").await?;
                    stdin.flush().await?;
                    continue;
                }
                if let Some(event) = normalize_stream_line(&line)? {
                    match event {
                        RunEvent::Completed => {
                            maki_succeeded = true;
                            break;
                        }
                        RunEvent::Failed { .. } => {
                            transition(&store, &ledger, &mut record, event)?;
                            break;
                        }
                        other => transition(&store, &ledger, &mut record, other)?,
                    }
                }
            }
            Ok(Ok(None)) => {
                let status = child.wait().await?;
                let stderr = stderr_task
                    .take()
                    .context("stderr drain task missing")?
                    .await
                    .context("stderr drain task failed")??;
                anyhow::ensure!(
                    stderr.len() <= 1024 * 1024,
                    "Maki stderr exceeds 1 MiB bound"
                );
                if !matches!(record.state, RunState::Failed | RunState::Completed) {
                    let diagnostic = String::from_utf8_lossy(&stderr);
                    transition(
                        &store,
                        &ledger,
                        &mut record,
                        RunEvent::Failed {
                            message: if status.success() {
                                format!("Maki exited without a terminal result: {diagnostic}")
                            } else {
                                format!("Maki exited with {status}: {diagnostic}")
                            },
                        },
                    )?;
                }
                break;
            }
            Ok(Err(error)) => return Err(error.into()),
            Err(_) => {}
        }
    }
    if maki_succeeded {
        drop(stdin);
        drop(lines);
        let status =
            match tokio::time::timeout(std::time::Duration::from_secs(3), child.wait()).await {
                Ok(status) => Some(status?),
                Err(_) => {
                    child.kill().await.ok();
                    child.wait().await.ok();
                    None
                }
            };
        let stderr = stderr_task
            .take()
            .context("stderr drain task missing")?
            .await
            .context("stderr drain task failed")??;
        anyhow::ensure!(
            stderr.len() <= 1024 * 1024,
            "Maki stderr exceeds 1 MiB bound"
        );
        if let Some(status) = status
            && !status.success()
        {
            transition(
                &store,
                &ledger,
                &mut record,
                RunEvent::Failed {
                    message: format!("Maki exited with {status} after reporting success"),
                },
            )?;
            return Ok(());
        }
        match finalize_success(&record, &run_dir, worktree) {
            Ok(handoff) => {
                record.handoff = Some(handoff);
                transition(&store, &ledger, &mut record, RunEvent::Completed)?;
            }
            Err(error) => transition(
                &store,
                &ledger,
                &mut record,
                RunEvent::Failed {
                    message: format!("evidence gate failed: {error:#}"),
                },
            )?,
        }
    }
    Ok(())
}

fn sandbox_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

fn append_redacted_stream_line(path: &Path, line: &str) -> anyhow::Result<()> {
    use std::io::Write;

    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    writeln!(file, "{}", crate::ledger::redact(line))?;
    Ok(())
}

fn sandbox_profile(
    worktree: &Path,
    run_dir: &Path,
    allow_network: bool,
    executable: Option<&Path>,
) -> anyhow::Result<String> {
    let worktree = worktree.canonicalize()?;
    let run_dir = run_dir.canonicalize()?;
    let executable_rule = executable
        .map(Path::canonicalize)
        .transpose()?
        .map(|path| format!(" (literal \"{}\")", sandbox_path(&path)))
        .unwrap_or_default();
    Ok(format!(
        "(version 1) (deny default) (import \"system.sb\") (allow file-read* (subpath \"{}\") (subpath \"{}\"){} (subpath \"/System\") (subpath \"/usr\") (subpath \"/bin\") (subpath \"/sbin\") (subpath \"/Library\") (subpath \"/private/etc\") (subpath \"/dev\") (subpath \"/opt/homebrew\")) (allow process*) (allow sysctl-read) (allow mach-lookup) {} (allow file-write* (subpath \"{}\") (subpath \"{}\"))",
        sandbox_path(&worktree),
        sandbox_path(&run_dir),
        executable_rule,
        if allow_network {
            "(allow network-outbound)"
        } else {
            "(deny network*)"
        },
        sandbox_path(&worktree),
        sandbox_path(&run_dir)
    ))
}

fn question_text(input: &Value) -> String {
    input
        .get("questions")
        .and_then(Value::as_array)
        .and_then(|questions| questions.first())
        .and_then(|question| question.get("question"))
        .and_then(Value::as_str)
        .unwrap_or("Maki needs a bounded user decision")
        .chars()
        .take(500)
        .collect()
}

fn disallowed_core_tools(allowed: &std::collections::BTreeSet<String>) -> String {
    MAKI_CORE_TOOLS
        .iter()
        .filter(|tool| {
            !allowed
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(tool))
        })
        .copied()
        .collect::<Vec<_>>()
        .join(",")
}

fn preapproved_core_tools(allowed: &std::collections::BTreeSet<String>) -> String {
    PREAPPROVABLE_CORE_TOOLS
        .iter()
        .filter(|tool| {
            allowed
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(tool))
        })
        .copied()
        .collect::<Vec<_>>()
        .join(",")
}

fn write_permission_profile(
    xdg: &Path,
    capsule: &crate::model::ExecutionCapsule,
) -> anyhow::Result<()> {
    std::fs::create_dir_all(xdg.join("config/maki"))?;
    let mut permissions = String::from("default = \"prompt\"\n");
    if capsule
        .capabilities
        .tools
        .iter()
        .any(|tool| tool.eq_ignore_ascii_case("Bash"))
    {
        permissions.push_str("\n[bash]\ndefault = \"prompt\"\nallow = [");
        for (index, command) in capsule.capabilities.bash.iter().enumerate() {
            if index > 0 {
                permissions.push_str(", ");
            }
            permissions.push_str(&serde_json::to_string(command)?);
        }
        permissions.push_str("]\n");
    }
    if capsule
        .capabilities
        .tools
        .iter()
        .any(|tool| tool.eq_ignore_ascii_case("Question"))
    {
        permissions.push_str("\n[question]\ndefault = \"prompt\"\n");
    }
    std::fs::write(xdg.join("config/maki/permissions.toml"), permissions)
        .context("write isolated Maki permission profile")?;
    Ok(())
}

fn lease_is_alive(run_dir: &Path, started: std::time::Instant) -> bool {
    #[cfg(debug_assertions)]
    let lease_seconds = std::env::var("MAKI_CODEX_LEASE_SECONDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(30);
    #[cfg(not(debug_assertions))]
    let lease_seconds = 30;
    std::fs::read_to_string(run_dir.join("lease"))
        .ok()
        .and_then(|value| chrono::DateTime::parse_from_rfc3339(value.trim()).ok())
        .map(|at| {
            chrono::Utc::now().signed_duration_since(at.with_timezone(&chrono::Utc))
                <= chrono::Duration::seconds(lease_seconds as i64)
        })
        .unwrap_or_else(|| started.elapsed() <= std::time::Duration::from_secs(lease_seconds))
}

fn prepare_profile(xdg: &Path, resuming: bool) -> anyhow::Result<()> {
    if resuming {
        anyhow::ensure!(
            xdg.join("data").is_dir() && xdg.join("state").is_dir(),
            "persisted Maki profile is missing"
        );
        return Ok(());
    }
    let source = std::env::var_os("MAKI_PROFILE")
        .map(std::path::PathBuf::from)
        .context("MAKI_PROFILE must be an absolute independent Maki profile directory")?;
    anyhow::ensure!(
        source.is_absolute() && source.is_dir(),
        "MAKI_PROFILE is not an absolute directory"
    );
    std::fs::create_dir_all(xdg)?;
    std::fs::create_dir_all(xdg.join("config"))?;
    for directory in ["data", "state", "cache"] {
        let from = source.join(directory);
        let to = xdg.join(directory);
        std::fs::create_dir_all(&to)?;
        if from.is_dir() {
            copy_tree_no_symlinks(&from, &to)?;
        }
    }
    Ok(())
}

fn copy_tree_no_symlinks(source: &Path, target: &Path) -> anyhow::Result<()> {
    for entry in walkdir::WalkDir::new(source).follow_links(false) {
        let entry = entry?;
        anyhow::ensure!(
            !entry.file_type().is_symlink(),
            "Maki profile contains a symlink"
        );
        let relative = entry.path().strip_prefix(source)?;
        let destination = target.join(relative);
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(destination)?;
        } else if entry.file_type().is_file() {
            std::fs::copy(entry.path(), destination)?;
        }
    }
    Ok(())
}

fn permission_allowed(
    capsule: &crate::model::ExecutionCapsule,
    worktree: &Path,
    tool: &str,
    input: &Value,
) -> bool {
    let named = capsule
        .capabilities
        .tools
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(tool));
    if !named {
        return false;
    }
    let unconfined_child = capsule
        .capabilities
        .network
        .contains("unrestricted-child-network");
    if tool.eq_ignore_ascii_case("bash") {
        return unconfined_child
            && input
                .get("command")
                .and_then(Value::as_str)
                .is_some_and(|command| capsule.capabilities.bash.contains(command));
    }
    if tool.starts_with("mcp__") {
        let server = tool
            .trim_start_matches("mcp__")
            .split("__")
            .next()
            .unwrap_or("");
        return unconfined_child && capsule.capabilities.mcps.contains(server);
    }
    if tool.eq_ignore_ascii_case("codeexecution")
        || tool.eq_ignore_ascii_case("code_execution")
        || tool.eq_ignore_ascii_case("task")
    {
        return unconfined_child && input_paths(input).all(|path| path_is_within(worktree, path));
    }
    if tool.eq_ignore_ascii_case("webfetch") {
        let Some(host) = input
            .get("url")
            .and_then(Value::as_str)
            .and_then(|value| url::Url::parse(value).ok())
            .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
        else {
            return false;
        };
        return capsule.capabilities.network.iter().any(|destination| {
            let destination = destination.to_ascii_lowercase();
            host == destination || host.ends_with(&format!(".{destination}"))
        });
    }
    if tool.eq_ignore_ascii_case("websearch") {
        return capsule.capabilities.network.contains("web-search");
    }
    input_paths(input).all(|path| path_is_within(worktree, path))
}

fn input_paths(value: &Value) -> impl Iterator<Item = &str> {
    fn collect<'a>(value: &'a Value, output: &mut Vec<&'a str>) {
        match value {
            Value::Object(map) => {
                for (key, value) in map {
                    if matches!(
                        key.as_str(),
                        "path" | "file_path" | "notebook_path" | "directory"
                    ) {
                        if let Some(path) = value.as_str() {
                            output.push(path);
                        }
                    } else {
                        collect(value, output);
                    }
                }
            }
            Value::Array(values) => values.iter().for_each(|value| collect(value, output)),
            _ => {}
        }
    }
    let mut paths = Vec::new();
    collect(value, &mut paths);
    paths.into_iter()
}

fn path_is_within(worktree: &Path, requested: &str) -> bool {
    let requested = Path::new(requested);
    let candidate = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        worktree.join(requested)
    };
    let mut existing = candidate.as_path();
    while !existing.exists() {
        let Some(parent) = existing.parent() else {
            return false;
        };
        existing = parent;
    }
    let Ok(existing) = existing.canonicalize() else {
        return false;
    };
    let Ok(root) = worktree.canonicalize() else {
        return false;
    };
    existing == root || existing.starts_with(root)
}

fn finalize_success(
    record: &crate::state::RunRecord,
    run_dir: &Path,
    worktree: &Path,
) -> anyhow::Result<crate::publisher::Handoff> {
    anyhow::ensure!(!run_dir.join("cancel").exists(), "run was cancelled");
    let head = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(worktree)
        .output()?;
    let base_commit_unchanged = head.status.success()
        && String::from_utf8_lossy(&head.stdout).trim() == record.capsule.base_commit;
    let mut changed_paths = git_nul_paths(worktree, &["diff", "--name-only", "-z", "HEAD"])?;
    changed_paths.extend(git_nul_paths(
        worktree,
        &["ls-files", "--others", "--exclude-standard", "-z"],
    )?);
    changed_paths.sort();
    changed_paths.dedup();
    let worktree_consistent = changed_paths.iter().all(|path| {
        let absolute = worktree.join(path);
        !absolute.is_symlink() && path_is_within(worktree, path.to_string_lossy().as_ref())
    });
    let mut checks = Vec::new();
    for requested in &record.capsule.requested_checks {
        let profile = sandbox_profile(worktree, run_dir, false, None)?;
        #[cfg(debug_assertions)]
        let injected_fake = std::env::var_os("MAKI_CODEX_MAKI_BIN").is_some();
        #[cfg(not(debug_assertions))]
        let injected_fake = false;
        let mut command = if injected_fake {
            std::process::Command::new("/bin/zsh")
        } else {
            let mut command = std::process::Command::new("/usr/bin/sandbox-exec");
            command.args(["-p", &profile]).arg("/bin/zsh");
            command
        };
        let output = command
            .args(["-lc", requested])
            .current_dir(worktree)
            .env_clear()
            .env(
                "PATH",
                "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin",
            )
            .env("HOME", run_dir.join("home"))
            .env("LANG", "C.UTF-8")
            .env("TERM", "dumb")
            .env("TMPDIR", run_dir.join("tmp"))
            .output()?;
        let mut evidence_bytes = output.stdout.clone();
        evidence_bytes.extend_from_slice(&output.stderr);
        anyhow::ensure!(
            evidence_bytes.len() <= 4 * 1024 * 1024,
            "check output exceeds 4 MiB bound"
        );
        checks.push(CheckEvidence {
            command: requested.clone(),
            exit_code: output.status.code().unwrap_or(1),
            output_digest: hex::encode(Sha256::digest(evidence_bytes)),
        });
    }
    let secrets_clean = changed_paths.iter().all(|path| {
        let absolute = worktree.join(path);
        if !absolute.exists() || absolute.is_dir() {
            return true;
        }
        std::fs::read(absolute).is_ok_and(|bytes| {
            let text = String::from_utf8_lossy(&bytes);
            !["ghp_", "github_pat_", "AKIA", "-----BEGIN PRIVATE KEY-----"]
                .iter()
                .any(|needle| text.contains(needle))
        })
    });
    let remote = matching_github_remote(worktree, &record.capsule.repository_identity);
    if record.capsule.capabilities.may_publish_draft_pr {
        let auth = std::process::Command::new("gh")
            .args(["auth", "status"])
            .current_dir(worktree)
            .output()?;
        anyhow::ensure!(
            auth.status.success(),
            "GitHub CLI authentication is not ready"
        );
    }
    let evidence = EvidenceInput {
        changed_paths,
        checks_passed: checks.iter().all(|check| check.exit_code == 0),
        checks,
        secret_scan_passed: secrets_clean,
        worktree_consistent,
        base_commit_unchanged,
        github_remote: remote,
    };
    let title = format!(
        "maki: {}",
        record
            .capsule
            .brief
            .lines()
            .next()
            .unwrap_or("delegated change")
            .chars()
            .take(60)
            .collect::<String>()
    );
    let runner = CancelAwareRunner {
        inner: SystemCommandRunner,
        cancel_path: run_dir.join("cancel"),
        lock_path: run_dir.join("state.lock"),
    };
    if record.capsule.capabilities.may_publish_draft_pr {
        let body = run_dir.join("draft-pr.md");
        std::fs::write(
            &body,
            format!(
                "Delegated by Maki Codex harness.\n\nAcceptance criteria:\n- {}\n",
                record.capsule.acceptance_criteria.join("\n- ")
            ),
        )?;
        publish_draft(
            &runner,
            worktree,
            &record.capsule.worktree.branch,
            &title,
            &body,
            &evidence,
        )
    } else {
        commit_verified(
            &runner,
            worktree,
            &record.capsule.worktree.branch,
            &title,
            &evidence,
        )
    }
}

fn matching_github_remote(worktree: &Path, repository_identity: &str) -> Option<String> {
    std::process::Command::new("git")
        .args(["remote", "get-url", "origin"])
        .current_dir(worktree)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|value| value.trim().to_owned())
        .filter(|value| normalize_github_remote(value).as_deref() == Some(repository_identity))
}

fn git_nul_paths(worktree: &Path, args: &[&str]) -> anyhow::Result<Vec<std::path::PathBuf>> {
    use std::os::unix::ffi::OsStringExt;
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(worktree)
        .output()?;
    anyhow::ensure!(output.status.success(), "git path inventory failed");
    Ok(output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|bytes| !bytes.is_empty())
        .map(|bytes| std::path::PathBuf::from(std::ffi::OsString::from_vec(bytes.to_vec())))
        .collect())
}

struct CancelAwareRunner {
    inner: SystemCommandRunner,
    cancel_path: std::path::PathBuf,
    lock_path: std::path::PathBuf,
}

impl crate::publisher::CommandRunner for CancelAwareRunner {
    fn run(&self, cwd: &Path, program: &str, args: &[&str]) -> anyhow::Result<String> {
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&self.lock_path)?;
        fs2::FileExt::lock_exclusive(&lock)?;
        anyhow::ensure!(
            !self.cancel_path.exists(),
            "run was cancelled before {program}"
        );
        let result = self.inner.run(cwd, program, args);
        let cancelled = self.cancel_path.exists();
        fs2::FileExt::unlock(&lock)?;
        anyhow::ensure!(!cancelled, "run was cancelled during {program}");
        result
    }
}

fn normalize_github_remote(remote: &str) -> Option<String> {
    let trimmed = remote.trim().trim_end_matches(".git");
    let repository = trimmed
        .strip_prefix("git@github.com:")
        .or_else(|| trimmed.strip_prefix("ssh://git@github.com/"))
        .or_else(|| trimmed.strip_prefix("https://github.com/"))?;
    Some(repository.trim_matches('/').to_ascii_lowercase())
}

fn transition(
    store: &RunStore,
    ledger: &RunLedger,
    record: &mut crate::state::RunRecord,
    event: RunEvent,
) -> anyhow::Result<()> {
    let lock = store.lock_run(record.id)?;
    if let Ok(persisted) = store.load(record.id)
        && persisted.state == RunState::Cancelled
    {
        *record = persisted;
        fs2::FileExt::unlock(&lock)?;
        return Ok(());
    }
    let event = if matches!(event, RunEvent::Completed)
        && store.run_dir(record.id).join("cancel").exists()
    {
        RunEvent::Cancelled
    } else {
        event
    };
    let event = match event {
        RunEvent::Attention { question } => RunEvent::Attention {
            question: crate::ledger::redact(&question),
        },
        RunEvent::Milestone { summary } => RunEvent::Milestone {
            summary: crate::ledger::redact(&summary),
        },
        RunEvent::Failed { message } => RunEvent::Failed {
            message: crate::ledger::redact(&message),
        },
        other => other,
    };
    let sequence = ledger
        .read_all()?
        .last()
        .map(|entry| entry.sequence + 1)
        .unwrap_or(1);
    ledger.append(&LedgerEntry {
        sequence,
        run_id: record.id,
        at: chrono::Utc::now(),
        event: event.clone(),
    })?;
    record.apply(event);
    store.save(record)?;
    fs2::FileExt::unlock(&lock)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use std::sync::Mutex;
    use tempfile::tempdir;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn git_test(cwd: &Path, args: &[&str]) -> String {
        let output = std::process::Command::new("git")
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

    fn finalization_record(repo: &Path, run_dir: &Path) -> crate::state::RunRecord {
        let now = Utc::now();
        let mut capsule =
            crate::model::ExecutionCapsule::fixture(repo, now, now + chrono::Duration::minutes(15));
        capsule.base_commit = git_test(repo, &["rev-parse", "HEAD"]);
        capsule.requested_checks = vec!["true".into()];
        capsule.worktree.path = repo.to_string_lossy().into_owned();
        capsule.worktree.branch = "codex/maki/finalization-test".into();
        std::fs::create_dir_all(run_dir.join("tmp")).unwrap();
        crate::state::RunRecord::new(capsule)
    }

    fn finalization_repo() -> tempfile::TempDir {
        let repo = tempdir().unwrap();
        git_test(repo.path(), &["init", "-q"]);
        git_test(
            repo.path(),
            &["config", "user.email", "finalize@example.invalid"],
        );
        git_test(repo.path(), &["config", "user.name", "Finalize Test"]);
        git_test(repo.path(), &["config", "commit.gpgsign", "false"]);
        std::fs::write(repo.path().join("README.md"), "base\n").unwrap();
        git_test(repo.path(), &["add", "README.md"]);
        git_test(repo.path(), &["commit", "-q", "-m", "base"]);
        repo
    }

    #[test]
    fn permission_gate_checks_arguments_not_only_tool_names() {
        let worktree = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let now = Utc::now();
        let mut capsule = crate::model::ExecutionCapsule::fixture(
            worktree.path(),
            now,
            now + chrono::Duration::minutes(15),
        );
        capsule.capabilities.tools = [
            "Edit".into(),
            "Bash".into(),
            "WebFetch".into(),
            "mcp__github__issue_read".into(),
        ]
        .into_iter()
        .collect();
        capsule.capabilities.bash = ["cargo test".into()].into_iter().collect();
        capsule.capabilities.network = ["docs.rs".into()].into_iter().collect();
        capsule
            .capabilities
            .network
            .insert("unrestricted-child-network".into());
        capsule.capabilities.mcps = ["github".into()].into_iter().collect();

        assert!(permission_allowed(
            &capsule,
            worktree.path(),
            "Edit",
            &serde_json::json!({"file_path":"src/lib.rs"})
        ));
        assert!(!permission_allowed(
            &capsule,
            worktree.path(),
            "Edit",
            &serde_json::json!({"file_path":outside.path().join("escape").to_string_lossy()})
        ));
        assert!(permission_allowed(
            &capsule,
            worktree.path(),
            "Bash",
            &serde_json::json!({"command":"cargo test"})
        ));
        assert!(!permission_allowed(
            &capsule,
            worktree.path(),
            "Bash",
            &serde_json::json!({"command":"cargo test; curl evil.invalid"})
        ));
        assert!(permission_allowed(
            &capsule,
            worktree.path(),
            "WebFetch",
            &serde_json::json!({"url":"https://docs.rs/rmcp"})
        ));
        assert!(!permission_allowed(
            &capsule,
            worktree.path(),
            "WebFetch",
            &serde_json::json!({"url":"https://evil.invalid/?next=https://docs.rs"})
        ));
        assert!(!permission_allowed(
            &capsule,
            worktree.path(),
            "WebFetch",
            &serde_json::json!({"url":"https://docs.rs.evil.invalid/"})
        ));
        assert!(permission_allowed(
            &capsule,
            worktree.path(),
            "mcp__github__issue_read",
            &serde_json::json!({"issue":7})
        ));
        let mut confined = capsule.clone();
        confined
            .capabilities
            .network
            .remove("unrestricted-child-network");
        assert!(!permission_allowed(
            &confined,
            worktree.path(),
            "mcp__github__issue_read",
            &serde_json::json!({"issue":7})
        ));
        for tool in ["CodeExecution", "code_execution", "Task"] {
            capsule.capabilities.tools.insert(tool.into());
            confined.capabilities.tools.insert(tool.into());
            assert!(permission_allowed(
                &capsule,
                worktree.path(),
                tool,
                &serde_json::json!({"path":"src/lib.rs"})
            ));
            assert!(!permission_allowed(
                &capsule,
                worktree.path(),
                tool,
                &serde_json::json!({"path":outside.path()})
            ));
            assert!(!permission_allowed(
                &confined,
                worktree.path(),
                tool,
                &serde_json::json!({"path":"src/lib.rs"})
            ));
        }
    }

    #[test]
    fn disabled_tool_projection_is_the_exact_core_complement() {
        let allowed = ["read".into(), "WRITE".into()].into_iter().collect();
        let disabled = disallowed_core_tools(&allowed);
        let names = disabled
            .split(',')
            .collect::<std::collections::BTreeSet<_>>();
        assert!(!names.contains("Read"));
        assert!(!names.contains("Write"));
        assert!(names.contains("Bash"));
        assert!(names.contains("Task"));
        assert_eq!(names.len(), MAKI_CORE_TOOLS.len() - 2);
        assert_eq!(preapproved_core_tools(&allowed), "Read,Write");
    }

    #[test]
    fn permission_profile_keeps_shell_exact_and_questions_interactive() {
        let xdg = tempdir().unwrap();
        std::fs::create_dir_all(xdg.path().join("config/maki")).unwrap();
        let now = Utc::now();
        let mut capsule = crate::model::ExecutionCapsule::fixture(
            xdg.path(),
            now,
            now + chrono::Duration::minutes(15),
        );
        capsule.capabilities.tools = ["Bash".into(), "Question".into()].into_iter().collect();
        capsule.capabilities.bash = ["cargo test --all".into(), "cargo clippy".into()]
            .into_iter()
            .collect();
        write_permission_profile(xdg.path(), &capsule).unwrap();
        let profile =
            std::fs::read_to_string(xdg.path().join("config/maki/permissions.toml")).unwrap();
        assert!(profile.starts_with("default = \"prompt\""));
        assert!(profile.contains("allow = [\"cargo clippy\", \"cargo test --all\"]"));
        assert!(profile.contains("[question]\ndefault = \"prompt\""));
        assert!(!preapproved_core_tools(&capsule.capabilities.tools).contains("Bash"));
    }

    #[test]
    fn sandbox_policy_uses_canonical_roots_and_explicit_network_authority() {
        let worktree = tempdir().unwrap();
        let run_dir = tempdir().unwrap();
        let offline = sandbox_profile(worktree.path(), run_dir.path(), false, None).unwrap();
        assert!(offline.contains(&sandbox_path(&worktree.path().canonicalize().unwrap())));
        assert!(offline.contains(&sandbox_path(&run_dir.path().canonicalize().unwrap())));
        assert!(offline.contains("(deny network*)"));
        let online = sandbox_profile(worktree.path(), run_dir.path(), true, None).unwrap();
        assert!(online.contains("(allow network-outbound)"));
    }

    #[test]
    fn profile_copy_isolated_complete_and_required_for_resume() {
        let _guard = ENV_LOCK.lock().unwrap();
        let source = tempdir().unwrap();
        for directory in ["data", "state", "cache"] {
            std::fs::create_dir_all(source.path().join(directory)).unwrap();
            std::fs::write(source.path().join(directory).join("marker"), directory).unwrap();
        }
        let target = tempdir().unwrap();
        let xdg = target.path().join("xdg");
        unsafe { std::env::set_var("MAKI_PROFILE", source.path()) };
        prepare_profile(&xdg, false).unwrap();
        unsafe { std::env::remove_var("MAKI_PROFILE") };
        for directory in ["data", "state", "cache"] {
            assert_eq!(
                std::fs::read_to_string(xdg.join(directory).join("marker")).unwrap(),
                directory
            );
        }
        prepare_profile(&xdg, true).unwrap();
        std::fs::remove_dir_all(xdg.join("state")).unwrap();
        assert!(prepare_profile(&xdg, true).is_err());
    }

    #[test]
    fn finalization_rejects_base_drift_symlinks_and_secrets_but_allows_deletion() {
        let _guard = ENV_LOCK.lock().unwrap();
        unsafe { std::env::set_var("MAKI_CODEX_MAKI_BIN", "test") };

        let repo = finalization_repo();
        let run_dir = tempdir().unwrap();
        let mut record = finalization_record(repo.path(), run_dir.path());
        std::fs::write(repo.path().join("change.txt"), "safe\n").unwrap();
        record.capsule.base_commit = "0000000000000000000000000000000000000000".into();
        assert!(finalize_success(&record, run_dir.path(), repo.path()).is_err());

        let repo = finalization_repo();
        let run_dir = tempdir().unwrap();
        let record = finalization_record(repo.path(), run_dir.path());
        std::os::unix::fs::symlink(repo.path().join("README.md"), repo.path().join("escape"))
            .unwrap();
        assert!(finalize_success(&record, run_dir.path(), repo.path()).is_err());

        let repo = finalization_repo();
        std::fs::write(repo.path().join("victim.txt"), "remove me\n").unwrap();
        git_test(repo.path(), &["add", "victim.txt"]);
        git_test(repo.path(), &["commit", "-q", "-m", "victim"]);
        let run_dir = tempdir().unwrap();
        let record = finalization_record(repo.path(), run_dir.path());
        std::fs::remove_file(repo.path().join("victim.txt")).unwrap();
        assert!(finalize_success(&record, run_dir.path(), repo.path()).is_ok());

        let repo = finalization_repo();
        let run_dir = tempdir().unwrap();
        let record = finalization_record(repo.path(), run_dir.path());
        std::fs::write(repo.path().join("secret.txt"), "ghp_not-a-real-secret\n").unwrap();
        assert!(finalize_success(&record, run_dir.path(), repo.path()).is_err());
        unsafe { std::env::remove_var("MAKI_CODEX_MAKI_BIN") };
    }

    #[test]
    fn github_remote_must_match_repository_identity_exactly() {
        let repo = finalization_repo();
        git_test(
            repo.path(),
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/Owner/Repo.git",
            ],
        );
        assert_eq!(
            matching_github_remote(repo.path(), "owner/repo").as_deref(),
            Some("https://github.com/Owner/Repo.git")
        );
        assert!(matching_github_remote(repo.path(), "owner/other").is_none());
    }

    #[test]
    fn real_sdk_assistant_blocks_produce_useful_bounded_milestones() {
        let event = normalize_stream_line(
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Write","input":{"path":"secret"}}]}}"#,
        )
        .unwrap();
        assert_eq!(
            event,
            Some(RunEvent::Milestone {
                summary: "Maki invoked Write".into()
            })
        );
        let event = normalize_stream_line(
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"finished safely"}]}}"#,
        )
        .unwrap();
        assert_eq!(
            event,
            Some(RunEvent::Milestone {
                summary: "finished safely".into()
            })
        );
    }
}
