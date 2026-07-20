use chrono::Utc;
use maki_codex::{
    model::{ExecutionCapsule, RunEvent, RunState},
    state::{RunRecord, RunStore},
    worker::run_detached,
};
use sha2::{Digest, Sha256};
use std::{path::Path, process::Command};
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

#[tokio::test]
#[ignore = "spends real provider credit; run only for release acceptance"]
async fn real_provider_completes_through_guarded_worker_and_evidence_gate() {
    assert_eq!(std::env::var("MAKI_PROVIDER_SMOKE").as_deref(), Ok("1"));
    let model = std::env::var("MAKI_RELEASE_MODEL").expect("MAKI_RELEASE_MODEL");
    let profile = std::env::var("MAKI_PROFILE").expect("MAKI_PROFILE");
    assert!(Path::new(&profile).is_absolute());

    let repo = tempdir().unwrap();
    command(repo.path(), "git", &["init", "-q"]);
    command(
        repo.path(),
        "git",
        &["config", "user.email", "smoke@example.invalid"],
    );
    command(
        repo.path(),
        "git",
        &["config", "user.name", "Maki Harness Smoke"],
    );
    command(repo.path(), "git", &["config", "commit.gpgsign", "false"]);
    std::fs::write(repo.path().join("README.md"), "guarded worker smoke\n").unwrap();
    command(repo.path(), "git", &["add", "README.md"]);
    command(repo.path(), "git", &["commit", "-q", "-m", "baseline"]);

    let state = tempdir().unwrap();
    let now = Utc::now();
    let mut capsule =
        ExecutionCapsule::fixture(repo.path(), now, now + chrono::Duration::minutes(15));
    let (provider, model_name) = model.split_once('/').expect("provider/model");
    capsule.base_commit = command(repo.path(), "git", &["rev-parse", "HEAD"]);
    capsule.base_ref = "HEAD".into();
    capsule.brief = "Create smoke.txt containing exactly: guarded maki harness smoke ok".into();
    capsule.brief_digest = hex::encode(Sha256::digest(capsule.brief.as_bytes()));
    capsule.acceptance_criteria = vec!["smoke.txt has the exact requested content".into()];
    capsule.requested_checks =
        vec!["test \"$(cat smoke.txt)\" = \"guarded maki harness smoke ok\"".into()];
    capsule.requested_model = model.clone();
    capsule.allowed_provider = provider.into();
    capsule.allowed_model = model_name.into();
    capsule.capabilities.tools = ["Read".into(), "Write".into(), "Edit".into()]
        .into_iter()
        .collect();
    capsule.capabilities.bash = capsule.requested_checks.iter().cloned().collect();
    capsule
        .capabilities
        .network
        .insert("unrestricted-child-network".into());
    capsule.worktree.path = state
        .path()
        .join("worktrees/provider-smoke")
        .to_string_lossy()
        .into_owned();
    capsule.worktree.branch = format!("codex/maki/provider-smoke-{}", capsule.request_id);
    capsule.max_seconds = 180;
    capsule.max_turns = 6;

    let mut record = RunRecord::new(capsule);
    record.apply(RunEvent::StartRequested);
    let store = RunStore::new(state.path());
    store.create(&record).unwrap();
    unsafe { std::env::set_var("MAKI_PROFILE", profile) };
    run_detached(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        state.path(),
        record.id,
    )
    .await
    .unwrap();

    let completed = store.load(record.id).unwrap();
    if completed.state != RunState::Completed {
        eprintln!(
            "ledger:\n{}",
            std::fs::read_to_string(store.run_dir(record.id).join("events.ndjson"))
                .unwrap_or_default()
        );
        eprintln!(
            "stream:\n{}",
            std::fs::read_to_string(store.run_dir(record.id).join("stream.ndjson"))
                .unwrap_or_default()
        );
        eprintln!(
            "worktree status:\n{}",
            command(
                Path::new(&completed.capsule.worktree.path),
                "git",
                &["status", "--short"]
            )
        );
    }
    assert_eq!(completed.state, RunState::Completed, "{completed:#?}");
    let worktree = Path::new(&completed.capsule.worktree.path);
    assert_eq!(
        std::fs::read_to_string(worktree.join("smoke.txt")).unwrap(),
        "guarded maki harness smoke ok"
    );
    assert!(completed.handoff.is_some());
}
