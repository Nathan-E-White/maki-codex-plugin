use crate::{
    model::{ExecutionCapsule, RunEvent, RunState},
    state::{RunRecord, RunStore},
};
use chrono::{DateTime, Duration, Utc};
use fs2::FileExt;
use std::{
    collections::HashSet,
    fs::OpenOptions,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub struct RunSupervisor {
    runs: RunStore,
    max_global: usize,
}

impl RunSupervisor {
    pub fn new(runs: RunStore) -> Self {
        Self {
            runs,
            max_global: 2,
        }
    }

    pub fn runs(&self) -> &RunStore {
        &self.runs
    }

    pub fn start(
        &self,
        capsule: ExecutionCapsule,
        spawn_worker: impl FnOnce(uuid::Uuid) -> anyhow::Result<u32>,
    ) -> anyhow::Result<RunRecord> {
        let _lock = self.admission_lock(&capsule.canonical_project_path, None)?;
        let mut record = RunRecord::new(capsule);
        record.apply(RunEvent::StartRequested);
        self.runs.create(&record)?;
        self.launch(record, spawn_worker)
    }

    pub fn resume(
        &self,
        mut record: RunRecord,
        capsule: ExecutionCapsule,
        spawn_worker: impl FnOnce(uuid::Uuid) -> anyhow::Result<u32>,
    ) -> anyhow::Result<RunRecord> {
        let _run_lock = self.runs.lock_run(record.id)?;
        record = self.runs.load(record.id)?;
        anyhow::ensure!(
            matches!(
                record.state,
                RunState::PausedHostLost | RunState::PausedBudget | RunState::NeedsInput
            ),
            "run is not resumable"
        );
        anyhow::ensure!(
            record.id == capsule.request_id
                && record.capsule.repository_identity == capsule.repository_identity
                && record.capsule.base_commit == capsule.base_commit
                && record.capsule.worktree == capsule.worktree,
            "resume capsule changes the run identity or worktree"
        );
        let _admission_lock =
            self.admission_lock(&capsule.canonical_project_path, Some(record.id))?;
        record.capsule = capsule;
        record.apply(RunEvent::Resumed);
        self.runs.save(&record)?;
        self.launch(record, spawn_worker)
    }

    pub fn answer(&self, run_id: uuid::Uuid, answer: &str) -> anyhow::Result<RunRecord> {
        let _run_lock = self.runs.lock_run(run_id)?;
        let mut record = self.runs.load(run_id)?;
        anyhow::ensure!(
            record.state == RunState::NeedsInput,
            "run is not waiting for input"
        );
        anyhow::ensure!(
            !record.requires_resume_capsule,
            "permission expansion requires a new resume capsule"
        );
        std::fs::write(
            self.runs.run_dir(run_id).join("answer.json"),
            serde_json::to_vec(&serde_json::json!({ "answer": answer }))?,
        )?;
        record.apply(RunEvent::Answered);
        self.runs.save(&record)?;
        Ok(record)
    }

    fn launch(
        &self,
        mut record: RunRecord,
        spawn_worker: impl FnOnce(uuid::Uuid) -> anyhow::Result<u32>,
    ) -> anyhow::Result<RunRecord> {
        self.renew_lease(record.id, Utc::now())?;
        match spawn_worker(record.id) {
            Ok(pid) => {
                record.worker_pid = Some(pid);
                self.runs.save(&record)?;
                Ok(record)
            }
            Err(error) => {
                record.apply(RunEvent::Failed {
                    message: format!("worker launch failed: {error}"),
                });
                self.runs.save(&record)?;
                Err(error)
            }
        }
    }

    pub fn renew_lease(&self, run_id: uuid::Uuid, at: DateTime<Utc>) -> anyhow::Result<()> {
        std::fs::write(self.runs.run_dir(run_id).join("lease"), at.to_rfc3339())?;
        Ok(())
    }

    pub fn lease_is_alive(&self, run_id: uuid::Uuid, now: DateTime<Utc>, seconds: i64) -> bool {
        std::fs::read_to_string(self.runs.run_dir(run_id).join("lease"))
            .ok()
            .and_then(|value| DateTime::parse_from_rfc3339(value.trim()).ok())
            .is_some_and(|renewed_at| {
                now <= renewed_at.with_timezone(&Utc) + Duration::seconds(seconds)
            })
    }

    pub fn lease_has_expired(&self, run_id: uuid::Uuid, now: DateTime<Utc>, seconds: i64) -> bool {
        !self.lease_is_alive(run_id, now, seconds)
    }

    fn admission_lock(
        &self,
        project: &str,
        exclude_run: Option<uuid::Uuid>,
    ) -> anyhow::Result<std::fs::File> {
        std::fs::create_dir_all(self.runs.root())?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.runs.root().join("start.lock"))?;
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
        anyhow::ensure!(
            active.len() < self.max_global,
            "global active run limit reached"
        );
        anyhow::ensure!(
            !active
                .iter()
                .any(|run| run.capsule.canonical_project_path == project),
            "project already has an active run"
        );
        Ok(lock)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Lease {
    pub renewed_at: DateTime<Utc>,
    pub duration: Duration,
}

impl Lease {
    pub fn new(renewed_at: DateTime<Utc>, duration: Duration) -> Self {
        Self {
            renewed_at,
            duration,
        }
    }
    pub fn renew(&mut self, at: DateTime<Utc>) {
        self.renewed_at = at;
    }
    pub fn expired(&self, now: DateTime<Utc>) -> bool {
        now > self.renewed_at + self.duration
    }
}

#[derive(Clone)]
pub struct RunPermitPool {
    inner: Arc<Mutex<PermitState>>,
}

struct PermitState {
    max_global: usize,
    projects: HashSet<String>,
}

impl RunPermitPool {
    pub fn new(max_global: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(PermitState {
                max_global,
                projects: HashSet::new(),
            })),
        }
    }

    pub fn acquire(&self, project: impl Into<String>) -> anyhow::Result<RunPermit> {
        let project = project.into();
        let mut state = self
            .inner
            .lock()
            .map_err(|_| anyhow::anyhow!("run permit lock poisoned"))?;
        anyhow::ensure!(
            !state.projects.contains(&project),
            "project already has an active run"
        );
        anyhow::ensure!(
            state.projects.len() < state.max_global,
            "global active run limit reached"
        );
        state.projects.insert(project.clone());
        Ok(RunPermit {
            project,
            inner: Arc::clone(&self.inner),
        })
    }
}

pub struct RunPermit {
    project: String,
    inner: Arc<Mutex<PermitState>>,
}
impl Drop for RunPermit {
    fn drop(&mut self) {
        if let Ok(mut state) = self.inner.lock() {
            state.projects.remove(&self.project);
        }
    }
}

pub fn reduce_state(state: RunState, event: &RunEvent) -> RunState {
    use RunState::*;
    match (state, event) {
        (Planned, RunEvent::StartRequested) => Starting,
        (Starting, RunEvent::WorkerStarted) => Running,
        (Running, RunEvent::Attention { .. }) => NeedsInput,
        (NeedsInput, RunEvent::Answered) => Running,
        (Running | NeedsInput, RunEvent::LeaseExpired) => PausedHostLost,
        (Running, RunEvent::BudgetPaused) => PausedBudget,
        (PausedHostLost | PausedBudget | NeedsInput, RunEvent::Resumed) => Running,
        (Running, RunEvent::Completed) => RunState::Completed,
        (
            Starting | Running | NeedsInput | PausedHostLost | PausedBudget,
            RunEvent::Failed { .. },
        ) => RunState::Failed,
        (
            Planned | Starting | Running | NeedsInput | PausedHostLost | PausedBudget,
            RunEvent::Cancelled,
        ) => RunState::Cancelled,
        _ => state,
    }
}
