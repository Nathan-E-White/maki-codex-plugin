use crate::{
    capsule::{CapsuleCodec, ReplayGuard},
    catalog::{DASHBOARD_URI, menu_projection},
    doctor,
    enrollment::{
        EnrollmentPlan, EnrollmentProfile, EnrollmentStore, observed_repository_identity,
    },
    gate::{
        audit_repository_authority, audit_repository_maki, hash_allowlist,
        validate_child_network_authority, validate_delegation,
    },
    model::{CapabilitySet, ExecutionCapsule, RunEvent, RunState},
    state::{RunRecord, RunStore},
};
use chrono::Utc;
use fs2::FileExt;
use rmcp::{
    ErrorData as McpError, Json, RoleServer, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{
        Annotated, Implementation, ListResourcesResult, Meta, RawResource,
        ReadResourceRequestParams, ReadResourceResult, ResourceContents, ServerCapabilities,
        ServerInfo,
    },
    schemars,
    service::RequestContext,
    tool, tool_handler, tool_router,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs::OpenOptions,
    path::PathBuf,
    process::{Command, Stdio},
};
use uuid::Uuid;

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct DashboardOutput {
    pub data: serde_json::Value,
    #[serde(rename = "_meta")]
    pub meta: std::collections::BTreeMap<String, String>,
}

#[derive(Clone)]
pub struct MakiServer {
    tool_router: ToolRouter<Self>,
    pub plugin_root: PathBuf,
    pub state_root: PathBuf,
    pub key: [u8; 32],
    pub runs: RunStore,
}

impl MakiServer {
    pub fn new(plugin_root: PathBuf, state_root: PathBuf, key: [u8; 32]) -> Self {
        Self {
            tool_router: Self::tool_router(),
            plugin_root,
            runs: RunStore::new(&state_root),
            state_root,
            key,
        }
    }

    fn output<T: Serialize>(&self, value: T) -> Result<Json<DashboardOutput>, McpError> {
        let data = serde_json::to_value(value)
            .map_err(|error| McpError::internal_error(error.to_string(), None))?;
        Ok(Json(DashboardOutput {
            data,
            meta: std::collections::BTreeMap::from([(
                "ui/resourceUri".into(),
                DASHBOARD_URI.into(),
            )]),
        }))
    }

    fn fail(error: impl std::fmt::Display) -> McpError {
        McpError::invalid_params(error.to_string(), None)
    }

    fn dashboard_meta() -> Meta {
        Meta(serde_json::Map::from_iter([
            ("ui/outputTemplate".into(), json!(DASHBOARD_URI)),
            ("ui/resourceUri".into(), json!(DASHBOARD_URI)),
        ]))
    }

    fn spawn_worker(&self, run_id: Uuid) -> anyhow::Result<u32> {
        let executable = std::env::current_exe()?;
        let child = Command::new(executable)
            .arg("worker")
            .arg("--run-id")
            .arg(run_id.to_string())
            .env("MAKI_CODEX_STATE_ROOT", &self.state_root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(child.id())
    }

    fn start_lock(
        &self,
        project: &str,
        exclude_run: Option<Uuid>,
    ) -> anyhow::Result<std::fs::File> {
        std::fs::create_dir_all(&self.state_root)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.state_root.join("start.lock"))?;
        lock.lock_exclusive()?;
        let active = self
            .runs
            .list()?
            .into_iter()
            .filter(|run| Some(run.id) != exclude_run)
            .filter(|run| {
                matches!(
                    run.state,
                    RunState::Starting | RunState::Running | RunState::NeedsInput
                )
            })
            .collect::<Vec<_>>();
        anyhow::ensure!(active.len() < 2, "global active run limit reached");
        anyhow::ensure!(
            !active
                .iter()
                .any(|run| run.capsule.canonical_project_path == project),
            "project already has an active run"
        );
        Ok(lock)
    }

    fn verify_ready(
        &self,
        capsule: &ExecutionCapsule,
        profile: &EnrollmentProfile,
        worktree_must_be_new: bool,
    ) -> anyhow::Result<()> {
        validate_delegation(capsule, &profile.policy)?;
        anyhow::ensure!(
            observed_repository_identity(&profile.policy.root)?
                == profile.policy.repository_identity,
            "live repository identity differs from enrollment"
        );
        audit_repository_maki(
            &profile.policy.root,
            profile.policy.repository_maki_digest.as_deref(),
        )?;
        audit_repository_authority(
            &profile.policy.root,
            &profile.policy.allowed_skills,
            &profile.policy.allowed_mcps,
        )?;
        anyhow::ensure!(
            capsule.skills_hash == hash_allowlist(&profile.policy.allowed_skills)
                && capsule.mcps_hash == hash_allowlist(&profile.policy.allowed_mcps),
            "skills or MCP allowlist hash differs from enrollment"
        );
        self.verify_model_ready(&capsule.requested_model)?;
        let status = Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(&profile.policy.root)
            .output()?;
        anyhow::ensure!(
            status.status.success() && status.stdout.is_empty(),
            "project baseline is not clean"
        );
        let head = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&profile.policy.root)
            .output()?;
        anyhow::ensure!(
            String::from_utf8_lossy(&head.stdout).trim() == capsule.base_commit,
            "capsule base commit does not match project HEAD"
        );
        let base_ref = Command::new("git")
            .args(["rev-parse", &capsule.base_ref])
            .current_dir(&profile.policy.root)
            .output()?;
        anyhow::ensure!(
            base_ref.status.success()
                && String::from_utf8_lossy(&base_ref.stdout).trim() == capsule.base_commit,
            "capsule base ref does not resolve to the sealed commit"
        );
        let planned_worktree = std::path::Path::new(&capsule.worktree.path);
        anyhow::ensure!(
            planned_worktree.is_absolute()
                && planned_worktree.starts_with(self.state_root.join("worktrees"))
                && if worktree_must_be_new {
                    !planned_worktree.exists()
                } else {
                    planned_worktree.is_dir()
                },
            "worktree does not match the managed run lifecycle"
        );
        Ok(())
    }

    fn verify_model_ready(&self, requested_model: &str) -> anyhow::Result<()> {
        let profile = std::env::var_os("MAKI_PROFILE")
            .map(PathBuf::from)
            .ok_or_else(|| anyhow::anyhow!("MAKI_PROFILE is not configured"))?;
        anyhow::ensure!(
            profile.is_absolute() && profile.is_dir(),
            "MAKI_PROFILE must be an absolute directory"
        );
        #[cfg(debug_assertions)]
        let maki = std::env::var_os("MAKI_CODEX_MAKI_BIN")
            .map(PathBuf::from)
            .unwrap_or_else(|| self.plugin_root.join("bin/maki-darwin-arm64"));
        #[cfg(not(debug_assertions))]
        let maki = self.plugin_root.join("bin/maki-darwin-arm64");
        let provider = requested_model
            .split_once('/')
            .map(|(provider, _)| provider)
            .ok_or_else(|| anyhow::anyhow!("requested model must include provider/model"))?;
        crate::profile::validate_provider_credential(&profile, provider)?;
        let mut models_command = Command::new(&maki);
        models_command.arg("models");
        crate::profile::configure_command(&mut models_command, &profile);
        let models = models_command.output()?;
        anyhow::ensure!(
            models.status.success()
                && String::from_utf8_lossy(&models.stdout)
                    .lines()
                    .any(|model| model.trim() == requested_model),
            "requested model is unavailable in the selected Maki profile"
        );
        Ok(())
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ProjectParams {
    pub project_path: String,
    pub repository_identity: String,
    pub allowed_models: Vec<String>,
    #[serde(default)]
    pub allowed_skills: Vec<String>,
    #[serde(default)]
    pub allowed_mcps: Vec<String>,
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    #[serde(default)]
    pub allowed_bash: Vec<String>,
    #[serde(default)]
    pub allowed_network: Vec<String>,
    #[serde(default)]
    pub publish_draft_pr: bool,
}
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct TokenParams {
    pub sealed_token: String,
}
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CapsuleParams {
    pub enrollment_id: Uuid,
    pub capsule: ExecutionCapsule,
}
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RunParams {
    pub run_id: Uuid,
}
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct WaitParams {
    pub run_id: Uuid,
    #[serde(default = "default_wait")]
    pub wait_seconds: u64,
}
fn default_wait() -> u64 {
    20
}
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct AnswerParams {
    pub run_id: Uuid,
    pub answer: String,
}
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ResumePlanParams {
    pub run_id: Uuid,
    pub capsule: ExecutionCapsule,
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for MakiServer {
    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .build(),
        )
        .with_server_info(
            Implementation::new("maki-codex", env!("CARGO_PKG_VERSION"))
                .with_title("Maki Codex Delegation Harness")
                .with_description("Guarded local delegation to packaged Maki")
                .with_website_url("https://github.com/tontinton/maki"),
        )
        .with_instructions(
            "Guarded, capsule-bound delegation to packaged Maki over local STDIO only.",
        )
    }

    async fn list_resources(
        &self,
        _request: Option<rmcp::model::PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        let mut raw = RawResource::new(DASHBOARD_URI, "Maki Run Console");
        raw.title = Some("Maki Run Console".into());
        raw.description = Some("Enrollment, active run, milestone, attention, budget, evidence, and publishing dashboard.".into());
        raw.mime_type = Some("text/html;profile=mcp-app".into());
        Ok(ListResourcesResult::with_all_items(vec![Annotated::new(
            raw, None,
        )]))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResult, McpError> {
        if request.uri != DASHBOARD_URI {
            return Err(McpError::invalid_params("unknown resource", None));
        }
        Ok(ReadResourceResult::new(vec![
            ResourceContents::TextResourceContents {
                uri: DASHBOARD_URI.into(),
                mime_type: Some("text/html;profile=mcp-app".into()),
                text: include_str!("../ui/run-console.html").replace(
                    "__MAKI_MENU__",
                    &serde_json::to_string(&menu_projection())
                        .map_err(|error| McpError::internal_error(error.to_string(), None))?,
                ),
                meta: None,
            },
        ]))
    }
}

#[tool_router(router = tool_router)]
impl MakiServer {
    #[tool(
        meta = Self::dashboard_meta(),
        description = "Check packaged binaries, auth, git, GitHub, provider profile, and state readiness.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    fn maki_doctor(&self) -> Result<Json<DashboardOutput>, McpError> {
        self.output(doctor::run(&self.plugin_root, &self.state_root))
    }

    #[tool(
        meta = Self::dashboard_meta(),
        input_schema = rmcp::handler::server::common::schema_for_type::<ProjectParams>(),
        description = "Create a read-only, sealed plan for external project enrollment.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    fn maki_plan_enrollment(
        &self,
        Parameters(input): Parameters<ProjectParams>,
    ) -> Result<Json<DashboardOutput>, McpError> {
        let mut ceiling = CapabilitySet::read_write_no_network();
        ceiling.tools.extend(input.allowed_tools);
        ceiling.bash = input.allowed_bash.into_iter().collect();
        ceiling.network = input.allowed_network.into_iter().collect();
        ceiling.mcps = input.allowed_mcps.iter().cloned().collect();
        if !ceiling.bash.is_empty() {
            ceiling.tools.insert("Bash".into());
        }
        if ceiling.network.contains("web-search") {
            ceiling.tools.insert("WebSearch".into());
        }
        if ceiling
            .network
            .iter()
            .any(|entry| entry != "web-search" && entry != "unrestricted-child-network")
        {
            ceiling.tools.insert("WebFetch".into());
        }
        ceiling.may_publish_draft_pr = input.publish_draft_pr;
        validate_child_network_authority(&ceiling).map_err(Self::fail)?;
        let mut plan = EnrollmentPlan::new(
            std::path::Path::new(&input.project_path),
            input.repository_identity,
            ceiling,
        )
        .map_err(Self::fail)?;
        plan.allowed_models = input.allowed_models.into_iter().collect();
        plan.allowed_skills = input.allowed_skills.into_iter().collect();
        plan.allowed_mcps = input.allowed_mcps.into_iter().collect();
        audit_repository_authority(&plan.project_root, &plan.allowed_skills, &plan.allowed_mcps)
            .map_err(Self::fail)?;
        if plan.allowed_models.is_empty() {
            return Err(Self::fail(
                "at least one exact provider/model must be enrolled",
            ));
        }
        let token = EnrollmentStore::new(&self.state_root)
            .plan(&plan, self.key)
            .map_err(Self::fail)?;
        self.output(json!({ "plan": plan, "sealed_token": token }))
    }

    #[tool(
        meta = Self::dashboard_meta(),
        input_schema = rmcp::handler::server::common::schema_for_type::<TokenParams>(),
        description = "Execute an exact sealed project enrollment plan outside the target repository.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    fn maki_execute_enrollment(
        &self,
        Parameters(input): Parameters<TokenParams>,
    ) -> Result<Json<DashboardOutput>, McpError> {
        let profile = EnrollmentStore::new(&self.state_root)
            .execute(&input.sealed_token, self.key, Utc::now())
            .map_err(Self::fail)?;
        self.output(profile)
    }

    #[tool(
        meta = Self::dashboard_meta(),
        input_schema = rmcp::handler::server::common::schema_for_type::<CapsuleParams>(),
        description = "Validate and seal an immutable delegation capsule without starting work.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    fn maki_plan_delegation(
        &self,
        Parameters(input): Parameters<CapsuleParams>,
    ) -> Result<Json<DashboardOutput>, McpError> {
        let profile = EnrollmentStore::new(&self.state_root)
            .load_profile(input.enrollment_id)
            .map_err(Self::fail)?;
        self.verify_ready(&input.capsule, &profile, true)
            .map_err(Self::fail)?;
        let token = CapsuleCodec::new(self.key)
            .seal(&input.capsule)
            .map_err(Self::fail)?;
        self.output(json!({ "capsule": input.capsule, "sealed_token": token }))
    }

    #[tool(
        meta = Self::dashboard_meta(),
        input_schema = rmcp::handler::server::common::schema_for_type::<TokenParams>(),
        description = "Consume a sealed delegation capsule once and start an isolated detached worker.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    fn maki_start_run(
        &self,
        Parameters(input): Parameters<TokenParams>,
    ) -> Result<Json<DashboardOutput>, McpError> {
        let mut replay =
            ReplayGuard::persisted(self.state_root.join("consumed-nonces")).map_err(Self::fail)?;
        let capsule = CapsuleCodec::new(self.key)
            .open(&input.sealed_token, Utc::now(), &mut replay)
            .map_err(Self::fail)?;
        let profile = EnrollmentStore::new(&self.state_root)
            .list_profiles()
            .map_err(Self::fail)?
            .into_iter()
            .find(|profile| {
                profile.policy.root.to_string_lossy() == capsule.canonical_project_path
                    && profile.policy.repository_identity == capsule.repository_identity
            })
            .ok_or_else(|| Self::fail("matching project enrollment is missing"))?;
        self.verify_ready(&capsule, &profile, true)
            .map_err(Self::fail)?;
        let lock = self
            .start_lock(&capsule.canonical_project_path, None)
            .map_err(Self::fail)?;
        let mut record = RunRecord::new(capsule);
        record.apply(RunEvent::StartRequested);
        self.runs.create(&record).map_err(Self::fail)?;
        record.worker_pid = Some(self.spawn_worker(record.id).map_err(Self::fail)?);
        self.runs.save(&record).map_err(Self::fail)?;
        FileExt::unlock(&lock).map_err(Self::fail)?;
        self.output(record)
    }

    #[tool(
        meta = Self::dashboard_meta(),
        description = "List persisted delegation runs without waking a model.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    fn maki_list_runs(&self) -> Result<Json<DashboardOutput>, McpError> {
        self.output(self.runs.list().map_err(Self::fail)?)
    }

    #[tool(
        meta = Self::dashboard_meta(),
        input_schema = rmcp::handler::server::common::schema_for_type::<RunParams>(),
        description = "Read one delegation run and its current attention state.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    fn maki_get_run(
        &self,
        Parameters(input): Parameters<RunParams>,
    ) -> Result<Json<DashboardOutput>, McpError> {
        self.output(self.runs.load(input.run_id).map_err(Self::fail)?)
    }

    #[tool(
        meta = Self::dashboard_meta(),
        input_schema = rmcp::handler::server::common::schema_for_type::<WaitParams>(),
        description = "Renew the local host lease and wait for attention or terminal state without invoking a model.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn maki_wait_run(
        &self,
        Parameters(input): Parameters<WaitParams>,
    ) -> Result<Json<DashboardOutput>, McpError> {
        let deadline =
            std::time::Instant::now() + std::time::Duration::from_secs(input.wait_seconds.min(60));
        loop {
            let record = self.runs.load(input.run_id).map_err(Self::fail)?;
            let lease = self.runs.run_dir(input.run_id).join("lease");
            std::fs::write(lease, Utc::now().to_rfc3339()).map_err(Self::fail)?;
            if matches!(
                record.state,
                RunState::NeedsInput
                    | RunState::PausedHostLost
                    | RunState::PausedBudget
                    | RunState::Completed
                    | RunState::Failed
                    | RunState::Cancelled
            ) || std::time::Instant::now() >= deadline
            {
                return self.output(record);
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    }

    #[tool(
        meta = Self::dashboard_meta(),
        input_schema = rmcp::handler::server::common::schema_for_type::<AnswerParams>(),
        description = "Answer an existing bounded Maki question; cannot approve authority outside the capsule.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    fn maki_answer_run(
        &self,
        Parameters(input): Parameters<AnswerParams>,
    ) -> Result<Json<DashboardOutput>, McpError> {
        let lock = self.runs.lock_run(input.run_id).map_err(Self::fail)?;
        let mut record = self.runs.load(input.run_id).map_err(Self::fail)?;
        if record.state != RunState::NeedsInput {
            return Err(Self::fail("run is not waiting for input"));
        }
        if record
            .attention
            .as_deref()
            .is_some_and(|attention| attention.contains("resume capsule"))
            || input.answer.contains("approve new permission")
        {
            return Err(Self::fail(
                "permission expansion requires a new resume capsule",
            ));
        }
        std::fs::write(
            self.runs.run_dir(input.run_id).join("answer.json"),
            serde_json::to_vec(&json!({"answer": input.answer})).map_err(Self::fail)?,
        )
        .map_err(Self::fail)?;
        record.apply(RunEvent::Answered);
        self.runs.save(&record).map_err(Self::fail)?;
        FileExt::unlock(&lock).map_err(Self::fail)?;
        self.output(record)
    }

    #[tool(
        meta = Self::dashboard_meta(),
        input_schema = rmcp::handler::server::common::schema_for_type::<ResumePlanParams>(),
        description = "Read a paused run and describe the exact authority needed for a resume capsule.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    fn maki_plan_resume(
        &self,
        Parameters(input): Parameters<ResumePlanParams>,
    ) -> Result<Json<DashboardOutput>, McpError> {
        let record = self.runs.load(input.run_id).map_err(Self::fail)?;
        if !matches!(
            record.state,
            RunState::PausedHostLost | RunState::PausedBudget | RunState::NeedsInput
        ) {
            return Err(Self::fail("run is not resumable"));
        }
        if input.capsule.request_id != record.id
            || input.capsule.repository_identity != record.capsule.repository_identity
            || input.capsule.base_commit != record.capsule.base_commit
            || input.capsule.worktree != record.capsule.worktree
        {
            return Err(Self::fail(
                "resume capsule changes the run identity or worktree",
            ));
        }
        let profile = EnrollmentStore::new(&self.state_root)
            .list_profiles()
            .map_err(Self::fail)?
            .into_iter()
            .find(|profile| {
                profile.policy.root.to_string_lossy() == input.capsule.canonical_project_path
            })
            .ok_or_else(|| Self::fail("matching project enrollment is missing"))?;
        self.verify_ready(&input.capsule, &profile, false)
            .map_err(Self::fail)?;
        let token = CapsuleCodec::new(self.key)
            .seal(&input.capsule)
            .map_err(Self::fail)?;
        self.output(json!({ "run": record, "capsule": input.capsule, "sealed_token": token }))
    }

    #[tool(
        meta = Self::dashboard_meta(),
        input_schema = rmcp::handler::server::common::schema_for_type::<TokenParams>(),
        description = "Consume a new sealed capsule and resume the same persisted Maki session.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    fn maki_resume_run(
        &self,
        Parameters(input): Parameters<TokenParams>,
    ) -> Result<Json<DashboardOutput>, McpError> {
        let mut replay =
            ReplayGuard::persisted(self.state_root.join("consumed-nonces")).map_err(Self::fail)?;
        let capsule = CapsuleCodec::new(self.key)
            .open(&input.sealed_token, Utc::now(), &mut replay)
            .map_err(Self::fail)?;
        let lock = self
            .start_lock(&capsule.canonical_project_path, Some(capsule.request_id))
            .map_err(Self::fail)?;
        let mut record = self.runs.load(capsule.request_id).map_err(Self::fail)?;
        if !matches!(
            record.state,
            RunState::PausedHostLost | RunState::PausedBudget | RunState::NeedsInput
        ) {
            return Err(Self::fail("run is not resumable"));
        }
        if record.capsule.repository_identity != capsule.repository_identity
            || record.capsule.base_commit != capsule.base_commit
        {
            return Err(Self::fail("resume capsule changes repository identity"));
        }
        let profile = EnrollmentStore::new(&self.state_root)
            .list_profiles()
            .map_err(Self::fail)?
            .into_iter()
            .find(|profile| profile.policy.root.to_string_lossy() == capsule.canonical_project_path)
            .ok_or_else(|| Self::fail("matching project enrollment is missing"))?;
        self.verify_ready(&capsule, &profile, false)
            .map_err(Self::fail)?;
        record.capsule = capsule;
        record.apply(RunEvent::Resumed);
        self.runs.save(&record).map_err(Self::fail)?;
        record.worker_pid = Some(self.spawn_worker(record.id).map_err(Self::fail)?);
        self.runs.save(&record).map_err(Self::fail)?;
        FileExt::unlock(&lock).map_err(Self::fail)?;
        self.output(record)
    }

    #[tool(
        meta = Self::dashboard_meta(),
        input_schema = rmcp::handler::server::common::schema_for_type::<RunParams>(),
        description = "Cancel a run directly because cancellation only reduces authority.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    fn maki_cancel_run(
        &self,
        Parameters(input): Parameters<RunParams>,
    ) -> Result<Json<DashboardOutput>, McpError> {
        let lock = self.runs.lock_run(input.run_id).map_err(Self::fail)?;
        std::fs::write(self.runs.run_dir(input.run_id).join("cancel"), b"cancel")
            .map_err(Self::fail)?;
        let mut record = self.runs.load(input.run_id).map_err(Self::fail)?;
        record.apply(RunEvent::Cancelled);
        self.runs.save(&record).map_err(Self::fail)?;
        FileExt::unlock(&lock).map_err(Self::fail)?;
        self.output(record)
    }

    #[tool(
        meta = Self::dashboard_meta(),
        input_schema = rmcp::handler::server::common::schema_for_type::<RunParams>(),
        description = "Return the deterministic evidence and draft-PR handoff for a terminal run.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    fn maki_get_handoff(
        &self,
        Parameters(input): Parameters<RunParams>,
    ) -> Result<Json<DashboardOutput>, McpError> {
        let record = self.runs.load(input.run_id).map_err(Self::fail)?;
        match record.handoff {
            Some(handoff) => self.output(handoff),
            None => Err(Self::fail("verified handoff is not available")),
        }
    }
}
