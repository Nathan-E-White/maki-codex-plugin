---
name: maki-review
description: Validate and present a completed Maki run's deterministic evidence, commit, tests, and draft-PR handoff. Use when a run reaches a terminal result or the user asks whether delegated work is safe, complete, reviewable, or published.
---

# Maki Review

Call `maki_get_run`, then `maki_get_handoff`. A Maki success message alone is not completion.

The Evidence Gate must establish:

- all changes are inside the managed worktree and expected scope;
- requested checks ran and passed with captured digests;
- the secret scan passed;
- repository/base identity and worktree state are consistent;
- the harness, not Maki, created the commit;
- push and `gh pr create --draft` occurred only when sealed publishing authority allowed them.

Return a concise handoff: run state, branch, commit, changed-path count, checks and outcomes, draft PR URL if any, and any retained evidence/worktree location. Never claim a PR exists without the verified URL. Never merge automatically.

Trigger semantic Codex review only when evidence is missing or contradictory. Otherwise treat the evidence-gated Maki result as the implementation result and avoid spending a second model pass merely to repeat it.
