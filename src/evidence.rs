use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckEvidence {
    pub command: String,
    pub exit_code: i32,
    pub output_digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceInput {
    pub changed_paths: Vec<PathBuf>,
    pub checks_passed: bool,
    pub checks: Vec<CheckEvidence>,
    pub secret_scan_passed: bool,
    pub worktree_consistent: bool,
    pub base_commit_unchanged: bool,
    pub github_remote: Option<String>,
}

impl EvidenceInput {
    pub fn fixture() -> Self {
        Self {
            changed_paths: vec!["src/lib.rs".into()],
            checks_passed: true,
            checks: vec![CheckEvidence {
                command: "cargo test".into(),
                exit_code: 0,
                output_digest: "fixture".into(),
            }],
            secret_scan_passed: true,
            worktree_consistent: true,
            base_commit_unchanged: true,
            github_remote: Some("git@github.com:fixture/repository.git".into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifiedEvidence {
    pub check_count: usize,
    pub changed_path_count: usize,
    pub publish_ready: bool,
}

pub struct EvidenceGate;

impl EvidenceGate {
    pub fn verify(input: &EvidenceInput) -> anyhow::Result<VerifiedEvidence> {
        anyhow::ensure!(!input.changed_paths.is_empty(), "run made no changes");
        for path in &input.changed_paths {
            ensure_relative_contained(path)
                .with_context(|| format!("changed path is outside worktree: {}", path.display()))?;
        }
        anyhow::ensure!(
            input.checks_passed && input.checks.iter().all(|check| check.exit_code == 0),
            "requested checks failed"
        );
        anyhow::ensure!(!input.checks.is_empty(), "no deterministic check evidence");
        anyhow::ensure!(input.secret_scan_passed, "secret scan failed");
        anyhow::ensure!(
            input.base_commit_unchanged,
            "base identity changed during run"
        );
        anyhow::ensure!(
            input.worktree_consistent,
            "worktree state is inconsistent with captured changes"
        );
        Ok(VerifiedEvidence {
            check_count: input.checks.len(),
            changed_path_count: input.changed_paths.len(),
            publish_ready: input.github_remote.is_some(),
        })
    }
}

fn ensure_relative_contained(path: &Path) -> anyhow::Result<()> {
    anyhow::ensure!(!path.is_absolute(), "absolute path");
    anyhow::ensure!(
        !path.components().any(|part| matches!(
            part,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )),
        "path traversal"
    );
    Ok(())
}
