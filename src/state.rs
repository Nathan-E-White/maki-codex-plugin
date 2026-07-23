use crate::{
    model::{ExecutionCapsule, RunEvent, RunState},
    publisher::Handoff,
    supervisor::reduce_state,
};
use chrono::{DateTime, Utc};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub fn default_state_root() -> anyhow::Result<PathBuf> {
    if let Some(root) = std::env::var_os("MAKI_CODEX_STATE_ROOT") {
        return Ok(root.into());
    }
    let home = std::env::var_os("HOME")
        .ok_or_else(|| anyhow::anyhow!("MAKI_CODEX_STATE_ROOT is unset and HOME is unavailable"))?;
    Ok(PathBuf::from(home).join(".codex/state/maki"))
}

pub fn ensure_hmac_key(root: &Path) -> anyhow::Result<[u8; 32]> {
    let path = root.join("hmac.key");
    if path.exists() {
        let bytes = hex::decode(std::fs::read_to_string(path)?.trim())?;
        return bytes
            .try_into()
            .map_err(|_| anyhow::anyhow!("HMAC key must contain exactly 32 bytes"));
    }
    std::fs::create_dir_all(root)?;
    let mut hasher = Sha256::new();
    hasher.update(Uuid::new_v4().as_bytes());
    hasher.update(Uuid::new_v4().as_bytes());
    hasher.update(
        Utc::now()
            .timestamp_nanos_opt()
            .unwrap_or_default()
            .to_le_bytes(),
    );
    let key: [u8; 32] = hasher.finalize().into();
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    writeln!(file, "{}", hex::encode(key))?;
    file.sync_all()?;
    Ok(key)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunRecord {
    pub id: Uuid,
    pub state: RunState,
    pub capsule: ExecutionCapsule,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub last_event: Option<RunEvent>,
    pub session_id: Uuid,
    pub worker_pid: Option<u32>,
    pub attention: Option<String>,
    #[serde(default)]
    pub requires_resume_capsule: bool,
    pub handoff: Option<Handoff>,
}

impl RunRecord {
    pub fn new(capsule: ExecutionCapsule) -> Self {
        let now = Utc::now();
        Self {
            id: capsule.request_id,
            state: RunState::Planned,
            capsule,
            created_at: now,
            updated_at: now,
            last_event: None,
            session_id: Uuid::new_v4(),
            worker_pid: None,
            attention: None,
            requires_resume_capsule: false,
            handoff: None,
        }
    }

    pub fn apply(&mut self, event: RunEvent) {
        self.state = reduce_state(self.state, &event);
        if let RunEvent::Attention { question } = &event {
            self.attention = Some(question.clone());
        }
        if matches!(event, RunEvent::Answered | RunEvent::Resumed) {
            self.attention = None;
            self.requires_resume_capsule = false;
        }
        self.last_event = Some(event);
        self.updated_at = Utc::now();
    }

    pub fn require_resume_capsule(&mut self) {
        self.requires_resume_capsule = true;
    }
}

#[derive(Clone)]
pub struct RunStore {
    root: PathBuf,
}

impl RunStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
    fn runs(&self) -> PathBuf {
        self.root.join("runs")
    }
    pub fn run_dir(&self, id: Uuid) -> PathBuf {
        self.runs().join(id.to_string())
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn record_path(&self, id: Uuid) -> PathBuf {
        self.run_dir(id).join("run.json")
    }

    pub fn create(&self, record: &RunRecord) -> anyhow::Result<()> {
        let dir = self.run_dir(record.id);
        std::fs::create_dir_all(&dir)?;
        let path = self.record_path(record.id);
        let bytes = serde_json::to_vec_pretty(record)?;
        let mut file = OpenOptions::new().create_new(true).write(true).open(path)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        Ok(())
    }

    pub fn save(&self, record: &RunRecord) -> anyhow::Result<()> {
        let path = self.record_path(record.id);
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, serde_json::to_vec_pretty(record)?)?;
        std::fs::rename(temporary, path)?;
        Ok(())
    }

    pub fn load(&self, id: Uuid) -> anyhow::Result<RunRecord> {
        Ok(serde_json::from_slice(&std::fs::read(
            self.record_path(id),
        )?)?)
    }

    pub fn list(&self) -> anyhow::Result<Vec<RunRecord>> {
        if !self.runs().exists() {
            return Ok(Vec::new());
        }
        let mut runs = Vec::new();
        for entry in std::fs::read_dir(self.runs())? {
            let entry = entry?;
            let path = entry.path().join("run.json");
            if path.exists() {
                runs.push(serde_json::from_slice(&std::fs::read(path)?)?);
            }
        }
        runs.sort_by_key(|run: &RunRecord| run.created_at);
        Ok(runs)
    }

    pub fn lock_run(&self, id: Uuid) -> anyhow::Result<std::fs::File> {
        std::fs::create_dir_all(self.run_dir(id))?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.run_dir(id).join("state.lock"))?;
        lock.lock_exclusive()?;
        Ok(lock)
    }
}
