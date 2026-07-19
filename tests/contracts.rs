use chrono::{Duration, Utc};
use maki_codex::{
    capsule::{CapsuleCodec, ReplayGuard},
    evidence::{EvidenceGate, EvidenceInput},
    gate::{canonical_project_root, validate_child_network_authority},
    model::{CapabilitySet, ExecutionCapsule, RunEvent, RunState},
    supervisor::{Lease, reduce_state},
};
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
    let mut capabilities = CapabilitySet::read_write_no_network();
    capabilities.tools.insert("Bash".into());
    capabilities.bash.insert("cargo test".into());
    assert!(validate_child_network_authority(&capabilities).is_err());
    capabilities
        .network
        .insert("unrestricted-child-network".into());
    assert!(validate_child_network_authority(&capabilities).is_ok());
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
fn lease_expiry_pauses_host_lost_without_model_work() {
    let started = Utc::now();
    let lease = Lease::new(started, Duration::seconds(30));
    assert!(!lease.expired(started + Duration::seconds(29)));
    assert!(lease.expired(started + Duration::seconds(31)));
    assert_eq!(
        reduce_state(RunState::Running, &RunEvent::LeaseExpired),
        RunState::PausedHostLost
    );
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
