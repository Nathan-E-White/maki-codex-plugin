use chrono::Utc;
use maki_codex::{
    catalog::{OPERATIONS, menu_projection},
    enrollment::{EnrollmentPlan, EnrollmentStore, observed_repository_identity},
    gate::{ProjectPolicy, audit_repository_authority, digest_repository_maki},
    ledger::{RunLedger, redact},
    model::{CapabilitySet, RunEvent},
    supervisor::RunPermitPool,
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
