use maki_codex::{
    evidence::EvidenceInput,
    publisher::{CommandRunner, publish_draft},
};
use std::{path::Path, process::Command, sync::Mutex};
use tempfile::tempdir;

struct StubGh {
    calls: Mutex<Vec<String>>,
}
impl CommandRunner for StubGh {
    fn run(&self, cwd: &Path, program: &str, args: &[&str]) -> anyhow::Result<String> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("{program} {}", args.join(" ")));
        if program == "gh" {
            return Ok("https://github.com/fixture/repo/pull/7".into());
        }
        let output = Command::new(program).args(args).current_dir(cwd).output()?;
        anyhow::ensure!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(String::from_utf8(output.stdout)?.trim().into())
    }
}

fn git(cwd: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn evidence_precedes_commit_local_push_and_stubbed_draft_pr() {
    let remote = tempdir().unwrap();
    git(remote.path(), &["init", "--bare", "-q"]);
    let repo = tempdir().unwrap();
    git(repo.path(), &["init", "-q"]);
    git(
        repo.path(),
        &["config", "user.email", "maki@example.invalid"],
    );
    git(repo.path(), &["config", "user.name", "Maki Harness"]);
    git(repo.path(), &["config", "commit.gpgsign", "false"]);
    git(
        repo.path(),
        &["remote", "add", "origin", remote.path().to_str().unwrap()],
    );
    git(
        repo.path(),
        &["checkout", "-q", "-b", "codex/maki/publisher-test"],
    );
    std::fs::write(repo.path().join("change.txt"), "verified\n").unwrap();
    let body = repo.path().join("body.md");
    std::fs::write(&body, "draft body\n").unwrap();
    let mut evidence = EvidenceInput::fixture();
    evidence.changed_paths = vec!["change.txt".into(), "body.md".into()];
    let runner = StubGh {
        calls: Mutex::new(Vec::new()),
    };
    let handoff = publish_draft(
        &runner,
        repo.path(),
        "codex/maki/publisher-test",
        "maki: publisher test",
        &body,
        &evidence,
    )
    .unwrap();
    assert_eq!(
        handoff.draft_pr_url.as_deref(),
        Some("https://github.com/fixture/repo/pull/7")
    );
    let calls = runner.calls.lock().unwrap();
    let commit = calls
        .iter()
        .position(|call| call.starts_with("git commit"))
        .unwrap();
    let push = calls
        .iter()
        .position(|call| call.starts_with("git push"))
        .unwrap();
    let pr = calls
        .iter()
        .position(|call| call.starts_with("gh pr create"))
        .unwrap();
    assert!(commit < push && push < pr);
}
