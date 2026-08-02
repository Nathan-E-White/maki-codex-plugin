use chrono::Utc;
use maki_codex::{
    ledger::RunLedger,
    model::{ExecutionCapsule, RunEvent, RunState},
    state::{RunRecord, RunStore},
    supervisor::RunSupervisor,
    worker::run_detached,
};
use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};
use tempfile::tempdir;

async fn environment_lock() -> tokio::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await
}

fn command(cwd: &Path, program: &str, args: &[&str]) -> String {
    let output = Command::new(program)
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

fn repository() -> tempfile::TempDir {
    let repo = tempdir().unwrap();
    command(repo.path(), "git", &["init", "-q"]);
    command(
        repo.path(),
        "git",
        &["config", "user.email", "chaos@example.invalid"],
    );
    command(repo.path(), "git", &["config", "user.name", "Maki Chaos"]);
    command(repo.path(), "git", &["config", "commit.gpgsign", "false"]);
    std::fs::write(repo.path().join("README.md"), "baseline\n").unwrap();
    command(repo.path(), "git", &["add", "README.md"]);
    command(repo.path(), "git", &["commit", "-q", "-m", "baseline"]);
    repo
}

fn fake(path: &Path, body: &str) -> PathBuf {
    std::fs::write(path, format!("#!/bin/zsh\nset -eu\n{body}\n")).unwrap();
    let mut permissions = std::fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions).unwrap();
    path.into()
}

fn record(repo: &Path, state: &Path, slug: &str) -> RunRecord {
    let now = Utc::now();
    let mut capsule = ExecutionCapsule::fixture(repo, now, now + chrono::Duration::minutes(15));
    capsule.base_commit = command(repo, "git", &["rev-parse", "HEAD"]);
    capsule.worktree.path = state
        .join("worktrees")
        .join(slug)
        .to_string_lossy()
        .into_owned();
    capsule.worktree.branch = format!("codex/maki/{slug}-{}", capsule.request_id);
    capsule.requested_checks = vec!["test -f generated.txt".into()];
    let mut record = RunRecord::new(capsule);
    record.apply(RunEvent::StartRequested);
    record
}

#[tokio::test]
async fn malformed_stream_fails_closed() {
    let _guard = environment_lock().await;
    let plugin = tempdir().unwrap();
    let repo = repository();
    let state = tempdir().unwrap();
    let binary = fake(
        &state.path().join("malformed"),
        "read -r input\nprint not-json",
    );
    let store = RunStore::new(state.path());
    let record = record(repo.path(), state.path(), "malformed");
    store.create(&record).unwrap();
    unsafe { std::env::set_var("MAKI_CODEX_MAKI_BIN", binary) };
    run_detached(plugin.path(), state.path(), record.id)
        .await
        .unwrap();
    let result = store.load(record.id).unwrap();
    assert_eq!(result.state, RunState::Failed);
    assert!(result.handoff.is_none());
    unsafe { std::env::remove_var("MAKI_CODEX_MAKI_BIN") };
}

#[tokio::test]
async fn host_loss_stops_credit_work_and_resume_recovers() {
    let _guard = environment_lock().await;
    let plugin = tempdir().unwrap();
    let repo = repository();
    let state = tempdir().unwrap();
    let chatty = fake(
        &state.path().join("chatty"),
        "read -r input\nfor n in {1..40}; do print -r -- '{\"type\":\"assistant\",\"message\":{\"content\":\"working\"}}'; sleep 0.1; done",
    );
    let store = RunStore::new(state.path());
    let record = record(repo.path(), state.path(), "host-loss");
    store.create(&record).unwrap();
    unsafe {
        std::env::set_var("MAKI_CODEX_MAKI_BIN", chatty);
        std::env::set_var("MAKI_CODEX_LEASE_SECONDS", "1");
    }
    run_detached(plugin.path(), state.path(), record.id)
        .await
        .unwrap();
    let mut paused = store.load(record.id).unwrap();
    assert_eq!(paused.state, RunState::PausedHostLost);
    assert!(
        RunLedger::new(store.run_dir(record.id).join("events.ndjson"))
            .read_all()
            .unwrap()
            .iter()
            .any(|entry| entry.event == RunEvent::LeaseExpired)
    );

    let resumed = fake(
        &state.path().join("resumed"),
        "read -r input\ntouch generated.txt\nprint -r -- '{\"type\":\"result\",\"subtype\":\"success\"}'",
    );
    paused.apply(RunEvent::Resumed);
    store.save(&paused).unwrap();
    RunSupervisor::new(store.clone())
        .renew_lease(record.id, Utc::now())
        .unwrap();
    unsafe {
        std::env::set_var("MAKI_CODEX_MAKI_BIN", resumed);
        std::env::remove_var("MAKI_CODEX_LEASE_SECONDS");
    }
    run_detached(plugin.path(), state.path(), record.id)
        .await
        .unwrap();
    assert_eq!(store.load(record.id).unwrap().state, RunState::Completed);
    unsafe { std::env::remove_var("MAKI_CODEX_MAKI_BIN") };
}

#[tokio::test]
async fn cancellation_prevents_handoff_and_publish() {
    let _guard = environment_lock().await;
    let plugin = tempdir().unwrap();
    let repo = repository();
    let state = tempdir().unwrap();
    let slow = fake(
        &state.path().join("slow"),
        "read -r input\ntouch generated.txt\nsleep 5\nprint -r -- '{\"type\":\"result\",\"subtype\":\"success\"}'",
    );
    let store = RunStore::new(state.path());
    let record = record(repo.path(), state.path(), "cancel");
    store.create(&record).unwrap();
    unsafe { std::env::set_var("MAKI_CODEX_MAKI_BIN", slow) };
    let worker = tokio::spawn({
        let plugin = plugin.path().to_path_buf();
        let state = state.path().to_path_buf();
        async move { run_detached(&plugin, &state, record.id).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    std::fs::write(store.run_dir(record.id).join("cancel"), b"cancel").unwrap();
    worker.await.unwrap().unwrap();
    let result = store.load(record.id).unwrap();
    assert_eq!(result.state, RunState::Cancelled);
    assert!(result.handoff.is_none());
    unsafe { std::env::remove_var("MAKI_CODEX_MAKI_BIN") };
}
