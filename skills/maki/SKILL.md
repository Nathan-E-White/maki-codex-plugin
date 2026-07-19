---
name: maki
description: Route general Maki delegation requests to guarded project enrollment, delegation, run supervision, or evidence review. Use when the user asks Maki to implement a well-defined coding issue in the background or asks about Maki readiness, projects, runs, or handoffs.
---

# Maki

Use the local `maki` MCP server. Maki is a bounded implementation worker, not a substitute for clarifying an ambiguous request.

## Route the request

- Project setup, repair, readiness, or removal: use `maki-projects`.
- A specific implementation brief with acceptance criteria: use `maki-delegate`.
- Progress, waiting, questions, pause, resume, or cancellation: use `maki-runs`.
- Evidence, code/test summary, or draft PR: use `maki-review`.

## Delegation threshold

Delegate only when all are true:

- the project is an enrolled, clean git repository;
- the brief and acceptance criteria are concrete enough for independent execution;
- exact provider/model, skills, MCPs, CLIs, and publishing authority are enrolled;
- requested checks are deterministic;
- the task fits 45 minutes and 30 turns.

Otherwise keep the work in Codex or sharpen the brief first. Never forward Codex credentials or connectors. Never silently substitute a model or provider. Maki does not publish; the harness may create a commit, push, and open a draft PR only after the Evidence Gate and only when sealed authority permits it.

## Lifecycle

Plan before mutation. Exact sealed tokens authorize enrollment, start, and resume. Keep `maki_wait_run` open for long work so the local lease remains alive. Milestones stay in the dashboard. Surface attention, failure, and terminal results. Treat cancellation as directly safe because it reduces authority.

