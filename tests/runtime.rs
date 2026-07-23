use chrono::{Duration, Utc};
use maki_codex::{
    catalog::{OPERATIONS, menu_projection},
    enrollment::{EnrollmentPlan, EnrollmentStore, observed_repository_identity},
    gate::{ProjectPolicy, audit_repository_authority, digest_repository_maki},
    ledger::{RunLedger, redact},
    model::{CapabilitySet, ExecutionCapsule, RunEvent, RunState},
    state::{RunRecord, RunStore, default_state_root, ensure_hmac_key},
    supervisor::{RunPermitPool, RunSupervisor},
    worker::normalize_stream_line,
};
use std::collections::BTreeSet;
use tempfile::tempdir;
use uuid::Uuid;

fn git_init(path: &std::path::Path) {
    std::fs::create_dir_all(path).unwrap();
    std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(path)
        .status()
        .unwrap();
}

#[test]
fn state_root_honors_explicit_override() {
    let root = tempdir().unwrap();
    unsafe { std::env::set_var("MAKI_CODEX_STATE_ROOT", root.path()) };
    assert_eq!(default_state_root().unwrap(), root.path());
    unsafe { std::env::remove_var("MAKI_CODEX_STATE_ROOT") };
}

#[test]
fn hmac_key_is_private_durable_and_not_a_known_constant() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempdir().unwrap();
    let first = ensure_hmac_key(root.path()).unwrap();
    let second = ensure_hmac_key(root.path()).unwrap();
    assert_eq!(first, second);
    assert_ne!(first, [0; 32]);
    assert_ne!(first, [1; 32]);
    let metadata = std::fs::metadata(root.path().join("hmac.key")).unwrap();
    assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
}

#[test]
fn run_store_lists_and_reloads_persisted_records() {
    let root = tempdir().unwrap();
    let store = RunStore::new(root.path());
    assert!(store.list().unwrap().is_empty());

    let project = tempdir().unwrap();
    let capsule = ExecutionCapsule::fixture(project.path(), Utc::now(), Utc::now());
    let record = RunRecord::new(capsule);
    store.create(&record).unwrap();

    let listed = store.list().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, record.id);
    assert_eq!(store.load(record.id).unwrap().session_id, record.session_id);
    assert!(
        store
            .record_path(record.id)
            .starts_with(root.path().join("runs"))
    );
}

#[test]
fn enrollment_is_external_and_plan_execute_is_token_bound() {
    let project_parent = tempdir().unwrap();
    let project = project_parent.path().join("project");
    git_init(&project);
    let state = tempdir().unwrap();
    let store = EnrollmentStore::new(state.path());
    let identity = observed_repository_identity(&project).unwrap();
    let plan = EnrollmentPlan::new(&project, identity, CapabilitySet::read_only()).unwrap();
    let token = store.plan(&plan, [3; 32]).unwrap();
    assert!(!state.path().exists() || std::fs::read_dir(state.path()).unwrap().next().is_none());
    assert_eq!(std::fs::read_dir(&project).unwrap().count(), 1); // only .git
    let profile = store.execute(&token, [3; 32], Utc::now()).unwrap();
    assert!(store.profile_path(profile.id).starts_with(state.path()));
    assert!(!project.join(".maki-codex").exists());
}

#[test]
fn repository_authority_allows_only_enrolled_skills_and_mcps() {
    let project = tempdir().unwrap();
    std::fs::create_dir_all(project.path().join(".maki/skills/approved")).unwrap();
    std::fs::write(
        project.path().join(".maki/skills/approved/SKILL.md"),
        "approved",
    )
    .unwrap();
    std::fs::write(
        project.path().join(".mcp.json"),
        r#"{"mcpServers":{"github":{"command":"gh"}}}"#,
    )
    .unwrap();
    let skills = BTreeSet::from(["approved".into()]);
    let mcps = BTreeSet::from(["github".into()]);
    assert!(audit_repository_authority(project.path(), &skills, &mcps).is_ok());
    let first_digest = digest_repository_maki(project.path()).unwrap();

    std::fs::write(project.path().join(".maki/rules.md"), "broader authority").unwrap();
    assert!(audit_repository_authority(project.path(), &skills, &mcps).is_err());
    assert_ne!(
        first_digest,
        digest_repository_maki(project.path()).unwrap()
    );

    std::fs::remove_file(project.path().join(".maki/rules.md")).unwrap();
    std::fs::create_dir_all(project.path().join(".maki/skills/unapproved")).unwrap();
    std::fs::write(
        project.path().join(".maki/skills/unapproved/SKILL.md"),
        "not enrolled",
    )
    .unwrap();
    assert!(audit_repository_authority(project.path(), &skills, &mcps).is_err());
    std::fs::remove_dir_all(project.path().join(".maki/skills/unapproved")).unwrap();
    std::fs::create_dir_all(project.path().join(".maki/commands")).unwrap();
    assert!(audit_repository_authority(project.path(), &skills, &mcps).is_err());
    std::fs::remove_dir_all(project.path().join(".maki/commands")).unwrap();
    std::fs::create_dir_all(project.path().join(".maki/commands/approved")).unwrap();
    std::fs::write(
        project.path().join(".maki/commands/approved/run.md"),
        "not a skill",
    )
    .unwrap();
    assert!(audit_repository_authority(project.path(), &skills, &mcps).is_err());
    std::fs::remove_dir_all(project.path().join(".maki/commands")).unwrap();
    assert!(audit_repository_authority(project.path(), &skills, &BTreeSet::new()).is_err());
}

#[test]
fn run_pool_allows_one_per_project_and_two_global() {
    let pool = RunPermitPool::new(2);
    let a = pool.acquire("/a").unwrap();
    assert!(pool.acquire("/a").is_err());
    let b = pool.acquire("/b").unwrap();
    assert!(pool.acquire("/c").is_err());
    drop(a);
    assert!(pool.acquire("/c").is_ok());
    drop(b);
}

#[test]
fn supervisor_persists_admission_and_launches_only_admitted_runs() {
    let state = tempdir().unwrap();
    let supervisor = RunSupervisor::new(RunStore::new(state.path()));
    let now = Utc::now();
    let first = ExecutionCapsule::fixture(
        std::path::Path::new("/project-a"),
        now,
        now + Duration::minutes(5),
    );
    let duplicate = ExecutionCapsule::fixture(
        std::path::Path::new("/project-a"),
        now,
        now + Duration::minutes(5),
    );
    let second = ExecutionCapsule::fixture(
        std::path::Path::new("/project-b"),
        now,
        now + Duration::minutes(5),
    );
    let third = ExecutionCapsule::fixture(
        std::path::Path::new("/project-c"),
        now,
        now + Duration::minutes(5),
    );

    let started = supervisor.start(first, |_| Ok(41)).unwrap();
    assert_eq!(started.state, RunState::Starting);
    assert_eq!(started.worker_pid, Some(41));
    assert_eq!(
        supervisor.runs().load(started.id).unwrap().worker_pid,
        Some(41)
    );
    assert!(supervisor.start(duplicate, |_| Ok(42)).is_err());
    supervisor.start(second, |_| Ok(43)).unwrap();
    assert!(supervisor.start(third, |_| Ok(44)).is_err());
}

#[test]
fn supervisor_renews_and_expires_the_persisted_host_lease() {
    let state = tempdir().unwrap();
    let supervisor = RunSupervisor::new(RunStore::new(state.path()));
    let now = Utc::now();
    let capsule = ExecutionCapsule::fixture(
        std::path::Path::new("/project-a"),
        now,
        now + Duration::minutes(5),
    );
    let started = supervisor.start(capsule, |_| Ok(41)).unwrap();
    let mut running = supervisor.runs().load(started.id).unwrap();
    running.apply(RunEvent::WorkerStarted);
    supervisor.runs().save(&running).unwrap();

    supervisor.renew_lease(started.id, now).unwrap();
    assert!(supervisor.lease_is_alive(started.id, now + Duration::seconds(30), 30));
    assert!(supervisor.lease_has_expired(started.id, now + Duration::seconds(31), 30));
}

#[test]
fn supervisor_resume_rechecks_persisted_state_before_launching() {
    let state = tempdir().unwrap();
    let supervisor = RunSupervisor::new(RunStore::new(state.path()));
    let now = Utc::now();
    let capsule = ExecutionCapsule::fixture(
        std::path::Path::new("/project-a"),
        now,
        now + Duration::minutes(5),
    );
    let started = supervisor.start(capsule, |_| Ok(41)).unwrap();
    let mut paused = supervisor.runs().load(started.id).unwrap();
    paused.apply(RunEvent::WorkerStarted);
    paused.apply(RunEvent::LeaseExpired);
    supervisor.runs().save(&paused).unwrap();
    let stale_snapshot = paused.clone();

    supervisor
        .resume(paused.clone(), paused.capsule.clone(), |_| Ok(42))
        .unwrap();
    assert!(
        supervisor
            .resume(stale_snapshot.clone(), stale_snapshot.capsule, |_| Ok(43))
            .is_err()
    );
}

#[test]
fn supervisor_records_bounded_answer_before_returning_run_to_work() {
    let state = tempdir().unwrap();
    let supervisor = RunSupervisor::new(RunStore::new(state.path()));
    let project = tempdir().unwrap();
    let mut record = RunRecord::new(ExecutionCapsule::fixture(
        project.path(),
        Utc::now(),
        Utc::now() + Duration::minutes(5),
    ));
    record.apply(RunEvent::StartRequested);
    record.apply(RunEvent::WorkerStarted);
    record.apply(RunEvent::Attention {
        question: "Which colour should the fixture use?".into(),
    });
    let session_id = record.session_id;
    let worktree = record.capsule.worktree.clone();
    supervisor.runs().create(&record).unwrap();

    let answered = supervisor.answer(record.id, "Blue").unwrap();

    assert_eq!(answered.state, RunState::Running);
    assert_eq!(answered.attention, None);
    assert_eq!(answered.session_id, session_id);
    assert_eq!(answered.capsule.worktree, worktree);
    assert_eq!(
        std::fs::read(supervisor.runs().run_dir(record.id).join("answer.json")).unwrap(),
        br#"{"answer":"Blue"}"#
    );
    assert_eq!(
        supervisor.runs().load(record.id).unwrap().last_event,
        Some(RunEvent::Answered)
    );
}

#[test]
fn supervisor_rejects_answers_that_require_new_authority() {
    let state = tempdir().unwrap();
    let supervisor = RunSupervisor::new(RunStore::new(state.path()));
    let project = tempdir().unwrap();
    let mut record = RunRecord::new(ExecutionCapsule::fixture(
        project.path(),
        Utc::now(),
        Utc::now() + Duration::minutes(5),
    ));
    record.apply(RunEvent::StartRequested);
    record.apply(RunEvent::WorkerStarted);
    record.apply(RunEvent::Attention {
        question: "Which release should be used?".into(),
    });
    record.require_resume_capsule();
    supervisor.runs().create(&record).unwrap();

    let error = supervisor.answer(record.id, "Blue").unwrap_err();

    assert!(error.to_string().contains("new resume capsule"));
    assert_eq!(
        supervisor.runs().load(record.id).unwrap().state,
        RunState::NeedsInput
    );
    assert!(
        !supervisor
            .runs()
            .run_dir(record.id)
            .join("answer.json")
            .exists()
    );
}

#[test]
fn supervisor_resume_rejects_a_capsule_that_changes_the_worktree() {
    let state = tempdir().unwrap();
    let supervisor = RunSupervisor::new(RunStore::new(state.path()));
    let project = tempdir().unwrap();
    let mut record = RunRecord::new(ExecutionCapsule::fixture(
        project.path(),
        Utc::now(),
        Utc::now() + Duration::minutes(5),
    ));
    record.apply(RunEvent::StartRequested);
    record.apply(RunEvent::WorkerStarted);
    record.apply(RunEvent::LeaseExpired);
    supervisor.runs().create(&record).unwrap();
    let mut resume_capsule = record.capsule.clone();
    resume_capsule.worktree.path = project
        .path()
        .join("other-worktree")
        .to_string_lossy()
        .into();

    let error = supervisor
        .resume(record.clone(), resume_capsule, |_| Ok(42))
        .unwrap_err();

    assert!(error.to_string().contains("worktree"));
    assert_eq!(
        supervisor.runs().load(record.id).unwrap().state,
        RunState::PausedHostLost
    );
}

#[test]
fn stream_parser_normalizes_milestone_attention_and_terminal() {
    let milestone =
        normalize_stream_line(r#"{"type":"assistant","message":{"content":"halfway"}}"#).unwrap();
    assert!(matches!(milestone, Some(RunEvent::Milestone { .. })));
    let attention = normalize_stream_line(
        r#"{"type":"control_request","request":{"subtype":"can_use_tool","tool_name":"bash"}}"#,
    )
    .unwrap();
    assert!(matches!(attention, Some(RunEvent::Attention { .. })));
    let done =
        normalize_stream_line(r#"{"type":"result","subtype":"success","result":"done"}"#).unwrap();
    assert_eq!(done, Some(RunEvent::Completed));
    assert!(normalize_stream_line("not-json").is_err());
}

#[test]
fn operation_catalog_and_menu_have_exact_parity() {
    let menu = menu_projection();
    assert_eq!(OPERATIONS.len(), 13);
    assert_eq!(menu.len(), OPERATIONS.len());
    for operation in OPERATIONS {
        assert!(menu.iter().any(|item| item.name == operation.name));
    }
}

#[test]
fn ledger_is_append_only_and_redacts_common_tokens() {
    let dir = tempdir().unwrap();
    let ledger = RunLedger::new(dir.path().join("events.ndjson"));
    let run_id = Uuid::new_v4();
    ledger
        .append(&maki_codex::ledger::LedgerEntry {
            sequence: 1,
            run_id,
            at: Utc::now(),
            event: RunEvent::WorkerStarted,
        })
        .unwrap();
    ledger
        .append(&maki_codex::ledger::LedgerEntry {
            sequence: 2,
            run_id,
            at: Utc::now(),
            event: RunEvent::Completed,
        })
        .unwrap();
    assert_eq!(ledger.read_all().unwrap().len(), 2);
    assert_eq!(redact("token ghp_secret more"), "token [REDACTED] more");
}

#[allow(dead_code)]
fn policy(root: &std::path::Path) -> ProjectPolicy {
    ProjectPolicy {
        root: root.into(),
        repository_identity: "fixture/repo".into(),
        capability_ceiling: CapabilitySet::read_only(),
        allowed_skills: BTreeSet::new(),
        allowed_mcps: BTreeSet::new(),
        allowed_models: BTreeSet::from(["provider/model".into()]),
        repository_maki_digest: None,
    }
}
