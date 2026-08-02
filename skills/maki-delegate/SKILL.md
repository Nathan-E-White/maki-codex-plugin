---
name: maki-delegate
description: Prepare a sealed execution capsule and start a guarded Maki coding run for a well-defined issue. Use when the user wants an independently executable implementation with explicit acceptance criteria, checks, model, capabilities, worktree, and optional draft-PR handoff.
---

# Maki Delegate

## Prepare the capsule

Resolve and record:

- canonical project, repository identity, base ref, and exact commit;
- issue URL/body digest or inline brief;
- acceptance criteria and deterministic requested checks;
- caller and exact allowed provider/model;
- hashes of enrolled skills and project MCPs;
- effective tool, bash, network, MCP, and publishing capabilities;
- `codex/maki/<issue-slug>-<run-id>` and the managed external worktree;
- 45-minute and 30-turn maxima, request identity, 15-minute start expiry, nonce, and capsule version.

No credentials belong in the capsule. Do not proxy Codex connectors into Maki.

## Start

1. Call `maki_plan_delegation` with the enrollment ID and complete capsule.
2. If readiness fails, report the exact mismatch; do not substitute model, provider, tools, or authority.
3. Use the exact returned token once with `maki_start_run`. The supervisor admits at most two active runs globally and one per canonical project; report either limit as a retryable admission result.
4. Hand supervision to `maki-runs` and begin `maki_wait_run`.

The explicit user implementation/delegation request plus enrolled policy authorizes startup. Do not insert a redundant confirmation unless the requested authority differs from enrollment.
