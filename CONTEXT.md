# Maki Delegation

Maki Delegation lets a Codex Supervisor hand bounded coding work to Maki, retain control of authority and spending, and receive a verified Handoff.

## Language

**Supervisor**:
The Codex task that authorizes a Delegation Run, keeps its Run Lease alive, handles Attention Events, and returns its Handoff.
_Avoid_: Host, parent agent, controller

**Project Enrollment**:
External, versioned policy binding a canonical git repository to exact model, skill, MCP, CLI, network, and publishing ceilings. Enrollment never mutates the project.
_Avoid_: Project configuration, repo setup

**Readiness**:
The verified condition that a Project Enrollment, live repository, exact model, and requested authority can begin a Delegation Run without substitution.
_Avoid_: Health, setup complete

**Execution Capsule**:
Immutable, single-use, expiring authority for one request. It identifies the work, exact model, effective capabilities, worktree plan, and budgets without containing credentials.
_Avoid_: Job spec, permission bundle

**Delegation Run**:
One execution of an Execution Capsule by a persisted Maki session in its managed worktree.
_Avoid_: Job, task, worker

**Run Lease**:
The Supervisor's time-limited claim on an active Delegation Run. Its expiry pauses work without another model call.
_Avoid_: Heartbeat, lock

**Run Budget**:
The sealed time and turn limits of a Delegation Run together with their current consumption.
_Avoid_: Limits, quota

**Milestone**:
A non-actionable progress observation retained in the Run Console. A Milestone never wakes the Supervisor.
_Avoid_: Notification, alert

**Attention Event**:
A question, authority mismatch, failure, or terminal result that should wake the Supervisor.
_Avoid_: Milestone, notification

**Run Evidence**:
The bounded, redacted record of events, checks, changed paths, repository identity, commit, and publishing status produced by a Delegation Run.
_Avoid_: Logs, output

**Evidence Gate**:
The deterministic policy that Run Evidence must satisfy before a successful Handoff or any publication.
_Avoid_: Review, approval

**Publishing Status**:
The current relationship between a verified Handoff and an optional draft pull request: unauthorized, unavailable, pending, or published.
_Avoid_: Evidence status, release status

**Handoff**:
The concise verified result of a Delegation Run, including its branch, harness-owned commit, checks, change count, and optional draft-PR URL.
_Avoid_: Result, response

**Run Console**:
The Supervisor-facing visual projection of Project Enrollment health, Delegation Runs, Milestones, Attention Events, budgets, Run Evidence, and publishing status.
_Avoid_: Dashboard, control panel
