use crate::evidence::{EvidenceGate, EvidenceInput, VerifiedEvidence};
use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::{path::Path, process::Command};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Handoff {
    pub branch: String,
    pub commit: String,
    pub draft_pr_url: Option<String>,
    pub summary: String,
    pub evidence: VerifiedEvidence,
}

pub trait CommandRunner {
    fn run(&self, cwd: &Path, program: &str, args: &[&str]) -> anyhow::Result<String>;
}

pub struct SystemCommandRunner;
impl CommandRunner for SystemCommandRunner {
    fn run(&self, cwd: &Path, program: &str, args: &[&str]) -> anyhow::Result<String> {
        let output = Command::new(program).args(args).current_dir(cwd).output()?;
        anyhow::ensure!(
            output.status.success(),
            "{program} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(String::from_utf8(output.stdout)?.trim().into())
    }
}

pub fn commit_verified(
    runner: &dyn CommandRunner,
    worktree: &Path,
    branch: &str,
    title: &str,
    evidence_input: &EvidenceInput,
) -> anyhow::Result<Handoff> {
    let evidence = EvidenceGate::verify(evidence_input)?;
    runner.run(worktree, "git", &["add", "--all"])?;
    runner.run(worktree, "git", &["commit", "-m", title])?;
    let commit = runner.run(worktree, "git", &["rev-parse", "HEAD"])?;
    anyhow::ensure!(
        runner
            .run(worktree, "git", &["status", "--porcelain"])?
            .is_empty(),
        "worktree is dirty after harness commit"
    );
    Ok(Handoff {
        branch: branch.into(),
        commit,
        draft_pr_url: None,
        summary: title.into(),
        evidence,
    })
}

pub fn publish_draft(
    runner: &dyn CommandRunner,
    worktree: &Path,
    branch: &str,
    title: &str,
    body_file: &Path,
    evidence_input: &EvidenceInput,
) -> anyhow::Result<Handoff> {
    let mut handoff = commit_verified(runner, worktree, branch, title, evidence_input)?;
    anyhow::ensure!(
        handoff.evidence.publish_ready,
        "GitHub remote is not ready for publishing"
    );
    runner.run(
        worktree,
        "git",
        &["push", "--set-upstream", "origin", branch],
    )?;
    let body = body_file.to_str().context("body file path is not UTF-8")?;
    let url = runner.run(
        worktree,
        "gh",
        &[
            "pr",
            "create",
            "--draft",
            "--title",
            title,
            "--body-file",
            body,
            "--head",
            branch,
        ],
    )?;
    handoff.draft_pr_url = Some(url);
    Ok(handoff)
}
