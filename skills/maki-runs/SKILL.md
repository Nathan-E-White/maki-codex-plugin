---
name: maki-runs
description: Inspect, long-poll, answer, pause, resume, or cancel guarded Maki delegation runs. Use when supervising background work, checking milestones or budgets, handling attention events, recovering host loss, or stopping a run.
---

# Maki Runs

Use `maki_list_runs` to orient and `maki_get_run` for one snapshot. Prefer `maki_wait_run` for active work: it renews the local lease without invoking a model and returns on attention, pause, failure, cancellation, completion, or timeout.

## Attention

Use `maki_answer_run` only for a bounded question already inside the capsule. It cannot approve a new tool, command, destination, MCP, skill, model, provider, or publishing right. For added authority:

1. inspect the paused run;
2. call `maki_plan_resume`;
3. create a new request-bound resume capsule;
4. call `maki_resume_run` with its exact token.

Host-loss and budget pauses must never consume more provider credits. Resume the persisted Maki session and retained worktree; do not start an unrelated replacement run.

Call `maki_cancel_run` directly when the user asks to stop. Cancellation reduces authority and requires no sealed token. Evidence and worktrees remain recoverable.

