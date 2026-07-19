use crate::model::{RunEvent, RunState};
use chrono::{DateTime, Duration, Utc};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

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
        (Running, RunEvent::LeaseExpired) => PausedHostLost,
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
        (_, RunEvent::Milestone { .. }) => state,
        _ => state,
    }
}
