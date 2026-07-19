# Domain context

- **Project Enrollment**: External, versioned policy binding a canonical git repository to exact model, skill, MCP, CLI, network, and publishing ceilings. Enrollment never mutates the project.
- **Execution Capsule**: Immutable HMAC-sealed, single-use, expiring authority for one request. It contains identity, brief, checks, exact model, effective capabilities, worktree plan, budgets, and nonce, but no credentials.
- **Delegation Run**: One execution of a capsule by a persisted Maki session in its managed worktree.
- **Run Lease**: Local heartbeat renewed by `maki_wait_run`. Expiry interrupts the worker and produces `paused_host_lost` without another model call.
- **Attention Event**: A user question, authority mismatch, failure, or terminal result that should wake the supervising task. Milestones are not attention events.
- **Run Evidence**: Append-only normalized events plus bounded, redacted check results, path inventory, secret-scan result, repository identity, commit, and publication status.
- **Evidence Gate**: Deterministic policy that must pass before a Maki success becomes `completed` or any publish command runs.
- **Handoff**: Concise verified result containing branch, harness-owned commit, checks, change counts, and optional draft-PR URL.

Run states are `planned → starting → running → needs_input | paused_host_lost | paused_budget → completed | failed | cancelled`. One run may be active per enrolled project and two globally.

