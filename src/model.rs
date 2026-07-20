use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, path::Path};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct CapabilitySet {
    pub tools: BTreeSet<String>,
    pub bash: BTreeSet<String>,
    pub network: BTreeSet<String>,
    pub mcps: BTreeSet<String>,
    pub may_publish_draft_pr: bool,
}

impl CapabilitySet {
    pub fn read_only() -> Self {
        Self {
            tools: BTreeSet::from(["Read".into(), "Glob".into(), "Grep".into()]),
            ..Self::default()
        }
    }

    pub fn read_write_no_network() -> Self {
        Self {
            tools: BTreeSet::from([
                "Read".into(),
                "Glob".into(),
                "Grep".into(),
                "Edit".into(),
                "MultiEdit".into(),
                "Write".into(),
            ]),
            ..Self::default()
        }
    }

    pub fn is_subset_of(&self, ceiling: &Self) -> bool {
        self.tools.is_subset(&ceiling.tools)
            && self.bash.is_subset(&ceiling.bash)
            && self.network.is_subset(&ceiling.network)
            && self.mcps.is_subset(&ceiling.mcps)
            && (!self.may_publish_draft_pr || ceiling.may_publish_draft_pr)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WorktreePlan {
    pub branch: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ExecutionCapsule {
    pub version: u32,
    pub request_id: Uuid,
    pub nonce: Uuid,
    pub created_at: DateTime<Utc>,
    pub start_expires_at: DateTime<Utc>,
    pub canonical_project_path: String,
    pub repository_identity: String,
    pub base_ref: String,
    pub base_commit: String,
    pub issue_url: Option<String>,
    pub brief: String,
    pub brief_digest: String,
    pub acceptance_criteria: Vec<String>,
    pub requested_checks: Vec<String>,
    pub caller_model: String,
    pub requested_model: String,
    pub allowed_provider: String,
    pub allowed_model: String,
    pub skills_hash: String,
    pub mcps_hash: String,
    pub capabilities: CapabilitySet,
    pub worktree: WorktreePlan,
    pub max_seconds: u64,
    pub max_turns: u32,
}

impl ExecutionCapsule {
    pub fn fixture(
        root: &Path,
        created_at: DateTime<Utc>,
        start_expires_at: DateTime<Utc>,
    ) -> Self {
        let request_id = Uuid::new_v4();
        Self {
            version: 1,
            request_id,
            nonce: Uuid::new_v4(),
            created_at,
            start_expires_at,
            canonical_project_path: root.to_string_lossy().into_owned(),
            repository_identity: "fixture/repository".into(),
            base_ref: "main".into(),
            base_commit: "0000000000000000000000000000000000000000".into(),
            issue_url: None,
            brief: "Make the fixture pass".into(),
            brief_digest: hex::encode(Sha256::digest(b"Make the fixture pass")),
            acceptance_criteria: vec!["tests pass".into()],
            requested_checks: vec!["cargo test".into()],
            caller_model: "codex".into(),
            requested_model: "provider/model".into(),
            allowed_provider: "provider".into(),
            allowed_model: "model".into(),
            skills_hash: "fixture-skills".into(),
            mcps_hash: "fixture-mcps".into(),
            capabilities: CapabilitySet::read_only(),
            worktree: WorktreePlan {
                branch: format!("codex/maki/fixture-{request_id}"),
                path: root.join("worktree").to_string_lossy().into_owned(),
            },
            max_seconds: 45 * 60,
            max_turns: 30,
        }
    }

    pub fn with_start_expiry(mut self, expiry: DateTime<Utc>) -> Self {
        self.start_expires_at = expiry;
        self
    }

    pub fn validate_capability_subset(&self, ceiling: &CapabilitySet) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.capabilities.is_subset_of(ceiling),
            "capsule exceeds enrolled capability ceiling"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Planned,
    Starting,
    Running,
    NeedsInput,
    PausedHostLost,
    PausedBudget,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RunEvent {
    StartRequested,
    WorkerStarted,
    Attention { question: String },
    Answered,
    LeaseExpired,
    BudgetPaused,
    Resumed,
    Completed,
    Failed { message: String },
    Cancelled,
    Milestone { summary: String },
}
