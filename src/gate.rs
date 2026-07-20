use crate::model::{CapabilitySet, ExecutionCapsule};
use anyhow::Context;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

pub fn canonical_project_root(
    candidate: &Path,
    enrolled_root: Option<&Path>,
) -> anyhow::Result<PathBuf> {
    let canonical = candidate
        .canonicalize()
        .context("project path does not exist")?;
    if let Some(root) = enrolled_root {
        let canonical_root = root.canonicalize()?;
        anyhow::ensure!(
            canonical == canonical_root || canonical.starts_with(&canonical_root),
            "path escapes enrolled project"
        );
    }
    anyhow::ensure!(
        canonical.join(".git").exists(),
        "project is not a git repository"
    );
    Ok(canonical)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectPolicy {
    pub root: PathBuf,
    pub repository_identity: String,
    pub capability_ceiling: CapabilitySet,
    pub allowed_skills: BTreeSet<String>,
    pub allowed_mcps: BTreeSet<String>,
    pub allowed_models: BTreeSet<String>,
    pub repository_maki_digest: Option<String>,
}

pub fn validate_delegation(
    capsule: &ExecutionCapsule,
    policy: &ProjectPolicy,
) -> anyhow::Result<()> {
    let root = canonical_project_root(
        Path::new(&capsule.canonical_project_path),
        Some(&policy.root),
    )?;
    anyhow::ensure!(
        Path::new(&capsule.canonical_project_path) == root,
        "capsule project path is not canonical"
    );
    anyhow::ensure!(
        root == policy.root.canonicalize()?,
        "capsule project differs from enrollment"
    );
    anyhow::ensure!(
        capsule.repository_identity == policy.repository_identity,
        "repository identity changed"
    );
    anyhow::ensure!(
        capsule.max_seconds <= 45 * 60 && capsule.max_turns <= 30,
        "run budget exceeds v1 limits"
    );
    anyhow::ensure!(
        capsule.brief.trim().len() >= 12,
        "delegation brief is not specific enough"
    );
    anyhow::ensure!(
        !capsule.acceptance_criteria.is_empty(),
        "delegation requires acceptance criteria"
    );
    anyhow::ensure!(
        !capsule.requested_checks.is_empty(),
        "delegation requires deterministic checks"
    );
    anyhow::ensure!(
        capsule
            .requested_checks
            .iter()
            .all(|check| capsule.capabilities.bash.contains(check)),
        "a requested check is outside the capsule bash allowlist"
    );
    anyhow::ensure!(
        capsule.brief_digest == hex::encode(Sha256::digest(capsule.brief.as_bytes())),
        "brief digest mismatch"
    );
    anyhow::ensure!(
        capsule.base_commit.len() == 40
            && capsule
                .base_commit
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit()),
        "base commit must be a full SHA-1 object ID"
    );
    anyhow::ensure!(
        capsule.worktree.branch.starts_with("codex/maki/"),
        "branch is outside the managed namespace"
    );
    anyhow::ensure!(
        capsule.requested_model
            == format!("{}/{}", capsule.allowed_provider, capsule.allowed_model),
        "model substitution is forbidden"
    );
    anyhow::ensure!(
        policy.allowed_models.contains(&capsule.requested_model),
        "requested model is not enrolled or ready"
    );
    capsule.validate_capability_subset(&policy.capability_ceiling)?;
    validate_child_network_authority(&capsule.capabilities)?;
    Ok(())
}

pub fn validate_child_network_authority(capabilities: &CapabilitySet) -> anyhow::Result<()> {
    let needs_unrestricted = !capabilities.bash.is_empty()
        || !capabilities.mcps.is_empty()
        || capabilities.tools.iter().any(|tool| {
            tool.eq_ignore_ascii_case("bash")
                || tool.eq_ignore_ascii_case("codeexecution")
                || tool.eq_ignore_ascii_case("code_execution")
                || tool.eq_ignore_ascii_case("task")
                || tool.starts_with("mcp__")
        });
    anyhow::ensure!(
        !needs_unrestricted || capabilities.network.contains("unrestricted-child-network"),
        "Bash, code execution, task, and MCP subprocesses require explicit unrestricted-child-network authority"
    );
    Ok(())
}

pub fn digest_repository_maki(root: &Path) -> anyhow::Result<Option<String>> {
    let maki = root.join(".maki");
    let mcp = root.join(".mcp.json");
    if !maki.exists() && !mcp.exists() {
        return Ok(None);
    }
    let mut hasher = Sha256::new();
    if maki.exists() {
        let mut entries = WalkDir::new(&maki)
            .follow_links(false)
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(|entry| entry.path().to_path_buf());
        for entry in entries {
            anyhow::ensure!(
                !entry.file_type().is_symlink(),
                "repository .maki contains a symlink"
            );
            if entry.file_type().is_file() {
                hasher.update(
                    entry
                        .path()
                        .strip_prefix(root)?
                        .to_string_lossy()
                        .as_bytes(),
                );
                hasher.update(std::fs::read(entry.path())?);
            }
        }
    }
    if mcp.exists() {
        anyhow::ensure!(
            !mcp.symlink_metadata()?.file_type().is_symlink(),
            ".mcp.json is a symlink"
        );
        hasher.update(b".mcp.json");
        hasher.update(std::fs::read(mcp)?);
    }
    Ok(Some(hex::encode(hasher.finalize())))
}

pub fn audit_repository_maki(root: &Path, allowed_digest: Option<&str>) -> anyhow::Result<()> {
    anyhow::ensure!(
        digest_repository_maki(root)?.as_deref() == allowed_digest,
        "repository .maki configuration changed or broadens authority"
    );
    Ok(())
}

pub fn audit_repository_authority(
    root: &Path,
    allowed_skills: &BTreeSet<String>,
    allowed_mcps: &BTreeSet<String>,
) -> anyhow::Result<()> {
    let maki = root.join(".maki");
    if maki.exists() {
        for entry in WalkDir::new(&maki).follow_links(false) {
            let entry = entry?;
            anyhow::ensure!(
                !entry.file_type().is_symlink(),
                "repository .maki contains a symlink"
            );
            if entry.path() == maki {
                continue;
            }
            let relative = entry.path().strip_prefix(&maki)?;
            if entry.file_type().is_dir() && relative == Path::new("skills") {
                continue;
            }
            let mut parts = relative.components();
            let section = parts.next().and_then(|part| part.as_os_str().to_str());
            let skill = parts.next().and_then(|part| part.as_os_str().to_str());
            anyhow::ensure!(
                section == Some("skills")
                    && skill.is_some_and(|name| allowed_skills.contains(name)),
                "repository .maki entry is not an explicitly enrolled skill: {}",
                relative.display()
            );
        }
    }
    let mcp = root.join(".mcp.json");
    let configured = if mcp.exists() {
        anyhow::ensure!(
            !mcp.symlink_metadata()?.file_type().is_symlink(),
            ".mcp.json is a symlink"
        );
        let value: serde_json::Value = serde_json::from_slice(&std::fs::read(mcp)?)?;
        value
            .get("mcpServers")
            .and_then(serde_json::Value::as_object)
            .context(".mcp.json must contain an mcpServers object")?
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>()
    } else {
        BTreeSet::new()
    };
    anyhow::ensure!(
        configured.is_subset(allowed_mcps),
        "repository MCP configuration exceeds the enrolled allowlist"
    );
    Ok(())
}

pub fn hash_allowlist(values: &BTreeSet<String>) -> String {
    let mut hasher = Sha256::new();
    for value in values {
        hasher.update(value.as_bytes());
        hasher.update([0]);
    }
    hex::encode(hasher.finalize())
}
