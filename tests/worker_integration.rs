use chrono::Utc;
use maki_codex::{
    model::{ExecutionCapsule, RunEvent, RunState},
    state::{RunRecord, RunStore},
    supervisor::RunSupervisor,
    worker::run_detached,
};
use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::tempdir;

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
        &["config", "user.email", "maki@example.invalid"],
    );
    command(repo.path(), "git", &["config", "user.name", "Maki Harness"]);
    command(repo.path(), "git", &["config", "commit.gpgsign", "false"]);
    std::fs::write(repo.path().join("README.md"), "fixture\n").unwrap();
    command(repo.path(), "git", &["add", "README.md"]);
    command(repo.path(), "git", &["commit", "-q", "-m", "fixture"]);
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
async fn fake_maki_covers_completion_malformed_stream_and_host_loss() {
    let plugin_root = tempdir().unwrap();

    let repo = repository();
    let state = tempdir().unwrap();
    let successful = fake(
        &state.path().join("fake-success"),
        "read -r input\nprint -r -- '{\"type\":\"assistant\",\"message\":{\"content\":\"editing\"}}'\ntouch generated.txt\nprint -r -- '{\"type\":\"result\",\"subtype\":\"success\",\"result\":\"done\"}'\nsleep 4",
    );
    let store = RunStore::new(state.path());
    let success_record = record(repo.path(), state.path(), "success");
    store.create(&success_record).unwrap();
    unsafe {
        std::env::set_var("MAKI_CODEX_MAKI_BIN", &successful);
    }
    run_detached(plugin_root.path(), state.path(), success_record.id)
        .await
        .unwrap();
    let completed = store.load(success_record.id).unwrap();
    assert_eq!(completed.state, RunState::Completed);
    assert!(completed.handoff.unwrap().draft_pr_url.is_none());

    let repo = repository();
    let state = tempdir().unwrap();
    let malformed = fake(
        &state.path().join("fake-malformed"),
        "read -r input\nprint -r -- 'not-json'",
    );
    let store = RunStore::new(state.path());
    let malformed_record = record(repo.path(), state.path(), "malformed");
    store.create(&malformed_record).unwrap();
    unsafe {
        std::env::set_var("MAKI_CODEX_MAKI_BIN", &malformed);
    }
    run_detached(plugin_root.path(), state.path(), malformed_record.id)
        .await
        .unwrap();
    assert_eq!(
        store.load(malformed_record.id).unwrap().state,
        RunState::Failed
    );

    let repo = repository();
    let state = tempdir().unwrap();
    let sleeping = fake(
        &state.path().join("fake-chatty"),
        "read -r input\nfor n in {1..50}; do print -r -- '{\"type\":\"assistant\",\"message\":{\"content\":\"still working\"}}'; sleep 0.1; done",
    );
    let store = RunStore::new(state.path());
    let host_loss_record = record(repo.path(), state.path(), "host-loss");
    store.create(&host_loss_record).unwrap();
    unsafe {
        std::env::set_var("MAKI_CODEX_MAKI_BIN", &sleeping);
        std::env::set_var("MAKI_CODEX_LEASE_SECONDS", "1");
    }
    run_detached(plugin_root.path(), state.path(), host_loss_record.id)
        .await
        .unwrap();
    assert_eq!(
        store.load(host_loss_record.id).unwrap().state,
        RunState::PausedHostLost
    );

    let resumed = fake(
        &state.path().join("fake-resume"),
        "read -r input\ntouch generated.txt\nprint -r -- '{\"type\":\"result\",\"subtype\":\"success\",\"result\":\"done\"}'",
    );
    let mut resumed_record = store.load(host_loss_record.id).unwrap();
    resumed_record.apply(RunEvent::Resumed);
    store.save(&resumed_record).unwrap();
    unsafe {
        std::env::set_var("MAKI_CODEX_MAKI_BIN", &resumed);
        std::env::remove_var("MAKI_CODEX_LEASE_SECONDS");
    }
    run_detached(plugin_root.path(), state.path(), host_loss_record.id)
        .await
        .unwrap();
    assert_eq!(
        store.load(host_loss_record.id).unwrap().state,
        RunState::Completed
    );

    let repo = repository();
    let state = tempdir().unwrap();
    let questioning = fake(
        &state.path().join("fake-question"),
        "read -r input\nprint -r -- '{\"type\":\"control_request\",\"request_id\":\"q1\",\"request\":{\"subtype\":\"can_use_tool\",\"tool_name\":\"Question\",\"input\":{\"questions\":[{\"question\":\"Which color?\"}]}}}'\nread -r response\n[[ \"$response\" == *\"Blue\"* ]]\ntouch generated.txt\nprint -r -- '{\"type\":\"result\",\"subtype\":\"success\",\"result\":\"done\"}'",
    );
    let store = RunStore::new(state.path());
    let mut question_record = record(repo.path(), state.path(), "question");
    question_record
        .capsule
        .capabilities
        .tools
        .insert("Question".into());
    store.create(&question_record).unwrap();
    unsafe {
        std::env::set_var("MAKI_CODEX_MAKI_BIN", &questioning);
    }
    let run = tokio::spawn({
        let root = plugin_root.path().to_path_buf();
        let state = state.path().to_path_buf();
        async move { run_detached(&root, &state, question_record.id).await }
    });
    for _ in 0..40 {
        if store.load(question_record.id).unwrap().state == RunState::NeedsInput {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let waiting = store.load(question_record.id).unwrap();
    assert_eq!(waiting.state, RunState::NeedsInput);
    let answered = RunSupervisor::new(store.clone())
        .answer(question_record.id, "Blue")
        .unwrap();
    assert_eq!(answered.state, RunState::Running);
    assert_eq!(answered.session_id, waiting.session_id);
    assert_eq!(answered.capsule.worktree, waiting.capsule.worktree);
    run.await.unwrap().unwrap();
    assert_eq!(
        store.load(question_record.id).unwrap().state,
        RunState::Completed
    );

    let repo = repository();
    let state = tempdir().unwrap();
    let cancelled = fake(
        &state.path().join("fake-cancel"),
        "read -r input\ntouch generated.txt\nsleep 5",
    );
    let store = RunStore::new(state.path());
    let cancel_record = record(repo.path(), state.path(), "cancelled");
    store.create(&cancel_record).unwrap();
    unsafe {
        std::env::set_var("MAKI_CODEX_MAKI_BIN", &cancelled);
    }
    let run = tokio::spawn({
        let root = plugin_root.path().to_path_buf();
        let state = state.path().to_path_buf();
        async move { run_detached(&root, &state, cancel_record.id).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    std::fs::write(store.run_dir(cancel_record.id).join("cancel"), b"cancel").unwrap();
    run.await.unwrap().unwrap();
    let cancelled_record = store.load(cancel_record.id).unwrap();
    assert_eq!(cancelled_record.state, RunState::Cancelled);
    assert!(cancelled_record.handoff.is_none());

    let repo = repository();
    let state = tempdir().unwrap();
    let crashed = fake(&state.path().join("fake-crash"), "read -r input\nexit 7");
    let store = RunStore::new(state.path());
    let crash_record = record(repo.path(), state.path(), "crash");
    store.create(&crash_record).unwrap();
    unsafe {
        std::env::set_var("MAKI_CODEX_MAKI_BIN", &crashed);
    }
    run_detached(plugin_root.path(), state.path(), crash_record.id)
        .await
        .unwrap();
    assert_eq!(store.load(crash_record.id).unwrap().state, RunState::Failed);

    let repo = repository();
    let state = tempdir().unwrap();
    let clean_eof = fake(
        &state.path().join("fake-clean-eof"),
        "read -r input\nprint -u2 -- 'missing terminal result'\nexit 0",
    );
    let store = RunStore::new(state.path());
    let clean_eof_record = record(repo.path(), state.path(), "clean-eof");
    store.create(&clean_eof_record).unwrap();
    unsafe {
        std::env::set_var("MAKI_CODEX_MAKI_BIN", &clean_eof);
    }
    run_detached(plugin_root.path(), state.path(), clean_eof_record.id)
        .await
        .unwrap();
    let failed = store.load(clean_eof_record.id).unwrap();
    assert_eq!(failed.state, RunState::Failed);
    assert!(matches!(
        failed.last_event,
        Some(RunEvent::Failed { message }) if message.contains("missing terminal result")
    ));
    unsafe {
        std::env::remove_var("MAKI_CODEX_MAKI_BIN");
        std::env::remove_var("MAKI_CODEX_LEASE_SECONDS");
    }
}
