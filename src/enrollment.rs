use crate::{
    gate::{ProjectPolicy, audit_repository_authority, digest_repository_maki},
    model::CapabilitySet,
};
use anyhow::Context;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Duration, Utc};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
use subtle::ConstantTimeEq;
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnrollmentPlan {
    pub id: Uuid,
    pub project_root: PathBuf,
    pub repository_identity: String,
    pub capability_ceiling: CapabilitySet,
    pub expires_at: DateTime<Utc>,
    pub allowed_skills: BTreeSet<String>,
    pub allowed_mcps: BTreeSet<String>,
    pub allowed_models: BTreeSet<String>,
    pub repository_maki_digest: Option<String>,
}

impl EnrollmentPlan {
    pub fn new(
        project: &Path,
        repository_identity: impl Into<String>,
        ceiling: CapabilitySet,
    ) -> anyhow::Result<Self> {
        let root = project
            .canonicalize()
            .context("project path does not exist")?;
        anyhow::ensure!(
            root.join(".git").exists(),
            "project is not a git repository"
        );
        let repository_maki_digest = digest_repository_maki(&root)?;
        let repository_identity = repository_identity.into().to_ascii_lowercase();
        anyhow::ensure!(
            repository_identity == observed_repository_identity(&root)?,
            "repository identity does not match the canonical git repository"
        );
        Ok(Self {
            id: Uuid::new_v4(),
            project_root: root,
            repository_identity,
            capability_ceiling: ceiling,
            expires_at: Utc::now() + Duration::minutes(15),
            allowed_skills: BTreeSet::new(),
            allowed_mcps: BTreeSet::new(),
            allowed_models: BTreeSet::new(),
            repository_maki_digest,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnrollmentProfile {
    pub id: Uuid,
    pub enrolled_at: DateTime<Utc>,
    pub policy: ProjectPolicy,
}

pub struct EnrollmentStore {
    root: PathBuf,
}

impl EnrollmentStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
    fn profiles_dir(&self) -> PathBuf {
        self.root.join("projects")
    }
    pub fn profile_path(&self, id: Uuid) -> PathBuf {
        self.profiles_dir().join(format!("{id}.json"))
    }

    pub fn load_profile(&self, id: Uuid) -> anyhow::Result<EnrollmentProfile> {
        Ok(serde_json::from_slice(&std::fs::read(
            self.profile_path(id),
        )?)?)
    }

    pub fn list_profiles(&self) -> anyhow::Result<Vec<EnrollmentProfile>> {
        if !self.profiles_dir().exists() {
            return Ok(Vec::new());
        }
        std::fs::read_dir(self.profiles_dir())?
            .map(|entry| {
                let path = entry?.path();
                Ok(serde_json::from_slice(&std::fs::read(path)?)?)
            })
            .collect()
    }

    pub fn plan(&self, plan: &EnrollmentPlan, key: [u8; 32]) -> anyhow::Result<String> {
        let bytes = serde_json::to_vec(plan)?;
        let mut mac = HmacSha256::new_from_slice(&key)?;
        mac.update(&bytes);
        Ok(format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(bytes),
            URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
        ))
    }

    pub fn execute(
        &self,
        token: &str,
        key: [u8; 32],
        now: DateTime<Utc>,
    ) -> anyhow::Result<EnrollmentProfile> {
        let (payload, signature) = token
            .split_once('.')
            .context("malformed enrollment token")?;
        let bytes = URL_SAFE_NO_PAD.decode(payload)?;
        let supplied = URL_SAFE_NO_PAD.decode(signature)?;
        let mut mac = HmacSha256::new_from_slice(&key)?;
        mac.update(&bytes);
        let expected = mac.finalize().into_bytes();
        let matches: bool = expected.as_slice().ct_eq(&supplied).into();
        anyhow::ensure!(matches, "invalid enrollment token");
        let plan: EnrollmentPlan = serde_json::from_slice(&bytes)?;
        let id = plan.id;
        anyhow::ensure!(now <= plan.expires_at, "enrollment token expired");
        anyhow::ensure!(
            plan.project_root.canonicalize()? == plan.project_root,
            "project identity changed"
        );
        anyhow::ensure!(
            digest_repository_maki(&plan.project_root)? == plan.repository_maki_digest,
            "repository Maki/MCP configuration changed after planning"
        );
        anyhow::ensure!(
            observed_repository_identity(&plan.project_root)? == plan.repository_identity,
            "repository identity changed after planning"
        );
        audit_repository_authority(&plan.project_root, &plan.allowed_skills, &plan.allowed_mcps)?;
        let profile = EnrollmentProfile {
            id,
            enrolled_at: now,
            policy: ProjectPolicy {
                root: plan.project_root,
                repository_identity: plan.repository_identity,
                capability_ceiling: plan.capability_ceiling,
                allowed_skills: plan.allowed_skills,
                allowed_mcps: plan.allowed_mcps,
                allowed_models: plan.allowed_models,
                repository_maki_digest: plan.repository_maki_digest,
            },
        };
        std::fs::create_dir_all(self.profiles_dir())?;
        write_new(
            &self.profile_path(id),
            &serde_json::to_vec_pretty(&profile)?,
        )?;
        Ok(profile)
    }
}

fn normalize_github_remote(remote: &str) -> Option<String> {
    let trimmed = remote.trim().trim_end_matches(".git");
    let repository = trimmed
        .strip_prefix("git@github.com:")
        .or_else(|| trimmed.strip_prefix("ssh://git@github.com/"))
        .or_else(|| trimmed.strip_prefix("https://github.com/"))?;
    Some(repository.trim_matches('/').to_ascii_lowercase())
}

pub fn observed_repository_identity(root: &Path) -> anyhow::Result<String> {
    let remote = std::process::Command::new("git")
        .args(["remote", "get-url", "origin"])
        .current_dir(root)
        .output()?;
    if remote.status.success() {
        let remote = String::from_utf8(remote.stdout)?;
        if let Some(identity) = normalize_github_remote(&remote) {
            return Ok(identity);
        }
        return Ok(format!(
            "remote:{}",
            hex::encode(Sha256::digest(remote.trim().as_bytes()))
        ));
    }
    let common = std::process::Command::new("git")
        .args(["rev-parse", "--git-common-dir"])
        .current_dir(root)
        .output()?;
    anyhow::ensure!(
        common.status.success(),
        "cannot resolve git repository identity"
    );
    let raw = PathBuf::from(String::from_utf8(common.stdout)?.trim());
    let common = if raw.is_absolute() {
        raw
    } else {
        root.join(raw)
    }
    .canonicalize()?;
    Ok(format!(
        "local:{}",
        hex::encode(Sha256::digest(common.to_string_lossy().as_bytes()))
    ))
}

fn write_new(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}
