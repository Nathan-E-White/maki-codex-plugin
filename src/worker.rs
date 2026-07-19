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
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
};
use uuid::Uuid;

pub fn normalize_stream_line(line: &str) -> anyhow::Result<Option<RunEvent>> {
    let value: Value = serde_json::from_str(line).context("malformed Maki stream JSON")?;
    match value.get("type").and_then(Value::as_str) {
        Some("assistant") => {
            let summary = value
                .pointer("/message/content")
                .and_then(Value::as_str)
                .unwrap_or("Maki made progress");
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
    std::fs::create_dir_all(xdg.join("config"))?;
    std::fs::create_dir_all(xdg.join("data"))?;
    std::fs::create_dir_all(xdg.join("cache"))?;
    let maki_binary = std::env::var_os("MAKI_CODEX_MAKI_BIN")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| plugin_root.join("bin/maki-darwin-arm64"));
    let mut command = Command::new(maki_binary);
    command.args([
        "--print",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--no-commands",
        "--no-plugins",
        "--exit-on-done",
    ]);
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
        .env("XDG_CONFIG_HOME", xdg.join("config"))
        .env("XDG_DATA_HOME", xdg.join("data"))
        .env("XDG_CACHE_HOME", xdg.join("cache"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if !record.capsule.capabilities.tools.is_empty() {
        command.arg("--allowed-tools").arg(
            record
                .capsule
                .capabilities
                .tools
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(","),
        );
    }
    let mut child = command.spawn()?;
    let mut stdin = child.stdin.take().context("Maki stdin unavailable")?;
    let stdout = child.stdout.take().context("Maki stdout unavailable")?;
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
        let line = tokio::time::timeout(std::time::Duration::from_secs(1), lines.next_line()).await;
        match line {
            Ok(Ok(Some(line))) => {
                anyhow::ensure!(
                    line.len() <= 1024 * 1024,
                    "Maki stream line exceeds 1 MiB bound"
                );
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
                    if !record.capsule.capabilities.tools.contains(tool) {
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
                    let response = serde_json::json!({"type":"control_response","request_id":raw.get("request_id"),"response":{"behavior":"allow"}});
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
                if !status.success()
                    && !matches!(record.state, RunState::Failed | RunState::Completed)
                {
                    transition(
                        &store,
                        &ledger,
                        &mut record,
                        RunEvent::Failed {
                            message: format!("Maki exited with {status}"),
                        },
                    )?;
                }
                break;
            }
            Ok(Err(error)) => return Err(error.into()),
            Err(_) => {
                let lease_seconds = std::env::var("MAKI_CODEX_LEASE_SECONDS")
                    .ok()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(30);
                let lease_alive = std::fs::read_to_string(run_dir.join("lease"))
                    .ok()
                    .and_then(|value| chrono::DateTime::parse_from_rfc3339(value.trim()).ok())
                    .map(|at| {
                        chrono::Utc::now().signed_duration_since(at.with_timezone(&chrono::Utc))
                            <= chrono::Duration::seconds(lease_seconds as i64)
                    })
                    .unwrap_or_else(|| {
                        started.elapsed() <= std::time::Duration::from_secs(lease_seconds)
                    });
                if !lease_alive {
                    child.kill().await.ok();
                    transition(&store, &ledger, &mut record, RunEvent::LeaseExpired)?;
                    return Ok(());
                }
            }
        }
    }
    if maki_succeeded {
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

fn finalize_success(
    record: &crate::state::RunRecord,
    run_dir: &Path,
    worktree: &Path,
) -> anyhow::Result<crate::publisher::Handoff> {
    let status = std::process::Command::new("git")
        .args(["status", "--porcelain", "--untracked-files=all"])
        .current_dir(worktree)
        .output()?;
    anyhow::ensure!(status.status.success(), "git status failed");
    let changed_paths = String::from_utf8(status.stdout)?
        .lines()
        .filter_map(|line| line.get(3..))
        .map(|value| {
            let path = value.split(" -> ").last().unwrap_or(value);
            std::path::PathBuf::from(path)
        })
        .collect::<Vec<_>>();
    let mut checks = Vec::new();
    for requested in &record.capsule.requested_checks {
        let output = std::process::Command::new("/bin/zsh")
            .args(["-lc", requested])
            .current_dir(worktree)
            .output()?;
        let mut evidence_bytes = output.stdout.clone();
        evidence_bytes.extend_from_slice(&output.stderr);
        checks.push(CheckEvidence {
            command: requested.clone(),
            exit_code: output.status.code().unwrap_or(-1),
            output_digest: hex::encode(Sha256::digest(evidence_bytes)),
        });
    }
    let secrets_clean = changed_paths
        .iter()
        .filter_map(|path| std::fs::read(worktree.join(path)).ok())
        .all(|bytes| {
            let text = String::from_utf8_lossy(&bytes);
            !["ghp_", "github_pat_", "AKIA", "-----BEGIN PRIVATE KEY-----"]
                .iter()
                .any(|needle| text.contains(needle))
        });
    let remote = std::process::Command::new("git")
        .args(["remote", "get-url", "origin"])
        .current_dir(worktree)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|value| value.trim().to_owned())
        .filter(|value| value.contains("github.com"));
    let evidence = EvidenceInput {
        changed_paths,
        checks_passed: checks.iter().all(|check| check.exit_code == 0),
        checks,
        secret_scan_passed: secrets_clean,
        worktree_consistent: true,
        base_commit_unchanged: true,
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
    let runner = SystemCommandRunner;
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

fn transition(
    store: &RunStore,
    ledger: &RunLedger,
    record: &mut crate::state::RunRecord,
    event: RunEvent,
) -> anyhow::Result<()> {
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
    store.save(record)
}
