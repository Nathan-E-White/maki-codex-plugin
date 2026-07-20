use chrono::{Duration, Utc};
use maki_codex::{
    capsule::{CapsuleCodec, ReplayGuard},
    evidence::{EvidenceGate, EvidenceInput},
    gate::{
        ProjectPolicy, audit_repository_maki, canonical_project_root, digest_repository_maki,
        hash_allowlist, validate_child_network_authority, validate_delegation,
    },
    model::{CapabilitySet, ExecutionCapsule, RunEvent, RunState},
    supervisor::{Lease, reduce_state},
};
use std::collections::BTreeSet;
use tempfile::tempdir;

fn capsule(root: &std::path::Path) -> ExecutionCapsule {
    let now = Utc::now();
    ExecutionCapsule::fixture(root, now, now + Duration::minutes(15))
}

#[test]
fn capsule_is_canonical_signed_single_use_and_expiring() {
    let dir = tempdir().unwrap();
    let codec = CapsuleCodec::new([7; 32]);
    let token = codec.seal(&capsule(dir.path())).unwrap();
    assert_eq!(
        token,
        codec.seal(&capsule_from_token(&codec, &token)).unwrap()
    );
    let mut replay = ReplayGuard::in_memory();
    codec.open(&token, Utc::now(), &mut replay).unwrap();
    assert!(codec.open(&token, Utc::now(), &mut replay).is_err());

    let expired = ExecutionCapsule::fixture(
        dir.path(),
        Utc::now() - Duration::minutes(15),
        Utc::now() - Duration::seconds(1),
    );
    let expired_token = codec.seal(&expired).unwrap();
    assert!(
        codec
            .open(&expired_token, Utc::now(), &mut ReplayGuard::in_memory())
            .is_err()
    );
}

#[test]
fn capsule_rejects_oversized_start_windows_and_budgets() {
    let dir = tempdir().unwrap();
    let now = Utc::now();
    let codec = CapsuleCodec::new([9; 32]);
    let too_late = ExecutionCapsule::fixture(dir.path(), now, now + Duration::minutes(16));
    assert!(codec.seal(&too_late).is_err());
    let mut too_expensive = capsule(dir.path());
    too_expensive.max_seconds = 45 * 60 + 1;
    assert!(codec.seal(&too_expensive).is_err());
}

fn capsule_from_token(codec: &CapsuleCodec, token: &str) -> ExecutionCapsule {
    codec
        .open(token, Utc::now(), &mut ReplayGuard::in_memory())
        .unwrap()
}

#[test]
fn capability_subset_rejects_escalation() {
    let dir = tempdir().unwrap();
    let mut requested = capsule(dir.path());
    requested.capabilities = CapabilitySet::read_write_no_network();
    let ceiling = CapabilitySet::read_only();
    assert!(requested.validate_capability_subset(&ceiling).is_err());
}

#[test]
fn subprocess_tools_require_honest_unrestricted_network_authority() {
    let safe = CapabilitySet::read_write_no_network();
    assert!(validate_child_network_authority(&safe).is_ok());

    let mut cases = Vec::new();
    let mut bash = safe.clone();
    bash.bash.insert("cargo test".into());
    cases.push(bash);
    let mut mcp = safe.clone();
    mcp.mcps.insert("github".into());
    cases.push(mcp);
    for tool in [
        "Bash",
        "CodeExecution",
        "code_execution",
        "Task",
        "mcp__github__read",
    ] {
        let mut tools = safe.clone();
        tools.tools.insert(tool.into());
        cases.push(tools);
    }

    for mut capabilities in cases {
        assert!(validate_child_network_authority(&capabilities).is_err());
        capabilities
            .network
            .insert("unrestricted-child-network".into());
        assert!(validate_child_network_authority(&capabilities).is_ok());
    }
}

#[test]
fn delegation_gate_cannot_be_bypassed_wholesale() {
    let repo = tempdir().unwrap();
    std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(repo.path())
        .status()
        .unwrap();
    let mut capsule = capsule(repo.path());
    capsule.canonical_project_path = repo
        .path()
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    capsule.repository_identity = "fixture/repository".into();
    capsule.requested_checks = vec!["cargo test".into()];
    capsule.capabilities.bash.insert("cargo test".into());
    capsule
        .capabilities
        .network
        .insert("unrestricted-child-network".into());
    capsule.worktree.branch = "codex/maki/test-run".into();
    let policy = ProjectPolicy {
        root: repo.path().canonicalize().unwrap(),
        repository_identity: capsule.repository_identity.clone(),
        capability_ceiling: capsule.capabilities.clone(),
        allowed_skills: Default::default(),
        allowed_mcps: Default::default(),
        allowed_models: [capsule.requested_model.clone()].into_iter().collect(),
        repository_maki_digest: None,
    };
    assert!(validate_delegation(&capsule, &policy).is_ok());
    capsule.brief = "tiny".into();
    assert!(validate_delegation(&capsule, &policy).is_err());
}

#[test]
fn project_root_rejects_symlink_escape() {
    let outer = tempdir().unwrap();
    let enrolled = outer.path().join("repo");
    std::fs::create_dir(&enrolled).unwrap();
    let elsewhere = tempdir().unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(elsewhere.path(), enrolled.join("escape")).unwrap();
    assert!(canonical_project_root(&enrolled.join("escape"), Some(&enrolled)).is_err());
}

#[test]
fn project_root_requires_git_metadata_and_accepts_worktree_marker() {
    let plain = tempdir().unwrap();
    assert!(canonical_project_root(plain.path(), None).is_err());
    std::fs::write(plain.path().join(".git"), "gitdir: /tmp/example\n").unwrap();
    assert!(canonical_project_root(plain.path(), None).is_ok());
}

#[test]
fn lease_expiry_pauses_host_lost_without_model_work() {
    let started = Utc::now();
    let mut lease = Lease::new(started, Duration::seconds(30));
    assert!(!lease.expired(started + Duration::seconds(29)));
    assert!(!lease.expired(started + Duration::seconds(30)));
    assert!(lease.expired(started + Duration::seconds(31)));
    lease.renew(started + Duration::seconds(20));
    assert!(!lease.expired(started + Duration::seconds(50)));
    assert!(lease.expired(started + Duration::seconds(51)));
    assert_eq!(
        reduce_state(RunState::Running, &RunEvent::LeaseExpired),
        RunState::PausedHostLost
    );
}

#[test]
fn budget_pause_and_milestones_have_exact_state_semantics() {
    assert_eq!(
        reduce_state(RunState::Running, &RunEvent::BudgetPaused),
        RunState::PausedBudget
    );
    for state in [
        RunState::Planned,
        RunState::Running,
        RunState::NeedsInput,
        RunState::Completed,
    ] {
        assert_eq!(
            reduce_state(
                state,
                &RunEvent::Milestone {
                    summary: "checkpoint".into(),
                }
            ),
            state
        );
    }
}

#[test]
fn evidence_gate_blocks_publish_on_scope_or_test_failure() {
    let good = EvidenceInput::fixture();
    assert!(EvidenceGate::verify(&good).is_ok());
    let mut bad = good;
    bad.changed_paths.push("../outside".into());
    bad.checks_passed = false;
    assert!(EvidenceGate::verify(&bad).is_err());
}

#[test]
fn evidence_gate_rejects_path_escape_without_other_failures() {
    let mut evidence = EvidenceInput::fixture();
    evidence.changed_paths = vec!["../outside".into()];
    assert!(EvidenceGate::verify(&evidence).is_err());
    evidence.changed_paths = vec![std::path::PathBuf::from("/absolute")];
    assert!(EvidenceGate::verify(&evidence).is_err());
}

#[test]
fn repository_config_digest_distinguishes_absent_maki_and_mcp_inputs() {
    let root = tempdir().unwrap();
    assert_eq!(digest_repository_maki(root.path()).unwrap(), None);
    std::fs::create_dir(root.path().join(".maki")).unwrap();
    std::fs::write(root.path().join(".maki/marker"), "one").unwrap();
    let maki_only = digest_repository_maki(root.path()).unwrap();
    assert!(maki_only.is_some());
    audit_repository_maki(root.path(), maki_only.as_deref()).unwrap();
    std::fs::write(root.path().join(".maki/marker"), "two").unwrap();
    assert!(audit_repository_maki(root.path(), maki_only.as_deref()).is_err());

    std::fs::remove_dir_all(root.path().join(".maki")).unwrap();
    std::fs::write(root.path().join(".mcp.json"), r#"{"mcpServers":{}}"#).unwrap();
    assert!(digest_repository_maki(root.path()).unwrap().is_some());
}

#[test]
fn allowlist_hash_is_order_stable_nonempty_and_content_bound() {
    let first = BTreeSet::from(["alpha".into(), "beta".into()]);
    let reversed = BTreeSet::from(["beta".into(), "alpha".into()]);
    let different = BTreeSet::from(["alpha".into(), "gamma".into()]);
    let digest = hash_allowlist(&first);
    assert_eq!(digest.len(), 64);
    assert_eq!(digest, hash_allowlist(&reversed));
    assert_ne!(digest, hash_allowlist(&different));
    assert_ne!(digest, hash_allowlist(&BTreeSet::new()));
}
