use crate::model::ExecutionCapsule;
use anyhow::Context;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use fs2::FileExt;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::{
    collections::HashSet,
    fs::OpenOptions,
    io::{Read, Seek, Write},
    path::PathBuf,
};
use subtle::ConstantTimeEq;
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

pub struct CapsuleCodec {
    key: [u8; 32],
}

impl CapsuleCodec {
    pub fn new(key: [u8; 32]) -> Self {
        Self { key }
    }

    pub fn seal(&self, capsule: &ExecutionCapsule) -> anyhow::Result<String> {
        anyhow::ensure!(capsule.version == 1, "unsupported capsule version");
        validate_start_window(capsule)?;
        let payload = serde_json::to_vec(capsule)?;
        let mut mac = HmacSha256::new_from_slice(&self.key)?;
        mac.update(&payload);
        let signature = mac.finalize().into_bytes();
        Ok(format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(payload),
            URL_SAFE_NO_PAD.encode(signature)
        ))
    }

    pub fn open(
        &self,
        token: &str,
        now: DateTime<Utc>,
        replay: &mut ReplayGuard,
    ) -> anyhow::Result<ExecutionCapsule> {
        let (payload, signature) = token.split_once('.').context("malformed capsule token")?;
        let payload = URL_SAFE_NO_PAD
            .decode(payload)
            .context("invalid capsule payload")?;
        let supplied = URL_SAFE_NO_PAD
            .decode(signature)
            .context("invalid capsule signature")?;
        let mut mac = HmacSha256::new_from_slice(&self.key)?;
        mac.update(&payload);
        let expected = mac.finalize().into_bytes();
        let signature_matches: bool = expected.as_slice().ct_eq(&supplied).into();
        anyhow::ensure!(signature_matches, "invalid capsule signature");
        let capsule: ExecutionCapsule = serde_json::from_slice(&payload)?;
        anyhow::ensure!(capsule.version == 1, "unsupported capsule version");
        validate_start_window(&capsule)?;
        anyhow::ensure!(
            now <= capsule.start_expires_at,
            "capsule start window expired"
        );
        anyhow::ensure!(
            capsule.created_at <= now,
            "capsule creation time is in the future"
        );
        replay.consume(capsule.nonce)?;
        Ok(capsule)
    }
}

fn validate_start_window(capsule: &ExecutionCapsule) -> anyhow::Result<()> {
    anyhow::ensure!(
        capsule.start_expires_at >= capsule.created_at
            && capsule.start_expires_at <= capsule.created_at + chrono::Duration::minutes(15),
        "capsule start window must be between zero and 15 minutes"
    );
    anyhow::ensure!(
        capsule.max_seconds <= 45 * 60 && capsule.max_turns <= 30,
        "capsule exceeds v1 budget limits"
    );
    Ok(())
}

pub struct ReplayGuard {
    used: HashSet<Uuid>,
    journal: Option<PathBuf>,
}

impl ReplayGuard {
    pub fn in_memory() -> Self {
        Self {
            used: HashSet::new(),
            journal: None,
        }
    }

    pub fn persisted(path: PathBuf) -> anyhow::Result<Self> {
        let mut used = HashSet::new();
        if path.exists() {
            for line in std::fs::read_to_string(&path)?.lines() {
                used.insert(Uuid::parse_str(line)?);
            }
        }
        Ok(Self {
            used,
            journal: Some(path),
        })
    }

    fn consume(&mut self, nonce: Uuid) -> anyhow::Result<()> {
        if let Some(path) = &self.journal {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut file = OpenOptions::new()
                .create(true)
                .read(true)
                .append(true)
                .open(path)?;
            file.lock_exclusive()?;
            file.seek(std::io::SeekFrom::Start(0))?;
            let mut existing = String::new();
            file.read_to_string(&mut existing)?;
            anyhow::ensure!(
                !existing.lines().any(|line| line == nonce.to_string()),
                "capsule nonce already consumed"
            );
            writeln!(file, "{nonce}")?;
            file.sync_data()?;
            FileExt::unlock(&file)?;
        } else {
            anyhow::ensure!(
                !self.used.contains(&nonce),
                "capsule nonce already consumed"
            );
        }
        self.used.insert(nonce);
        Ok(())
    }
}
