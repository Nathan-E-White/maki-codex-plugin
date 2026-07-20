# Maki design sweep: primary-source research

Date: 2026-07-20

## Scope and method

This note grounds a general graphic-design, UX, developer-experience (DX), and interaction-design (IxD) review of the Maki delegation console. It uses first-party standards and product documentation only: W3C/WAI, Apple Human Interface Guidelines, the Model Context Protocol specification, GitHub Docs, and Maki's own documentation. Recommendations below are explicit design inferences from those sources, not claims that the sources prescribe this exact product.

The present console is a compact five-card dashboard with enrollment, run state, budget, evidence/publishing, a single progress track, serialized `last_event`, and a projected list of operations. See [`ui/run-console.html`](../../ui/run-console.html) and [`src/catalog.rs`](../../src/catalog.rs).

## Executive findings

1. **The console needs an outcome-first information hierarchy, not equal-weight telemetry cards.** Apple recommends placing the most important information first in reading order, aligning content for scanning, grouping related controls, and using progressive disclosure for secondary detail. The present grid gives health, state, budget, evidence, event detail, and every operation nearly equal visual weight. The top layer should instead answer: “Does this run need me?”, “Is it still safely working?”, and “What did it produce?” [Apple HIG: Layout](https://developer.apple.com/design/human-interface-guidelines/layout)
2. **Run status must be semantic, textual, and accessible—not merely colored or animated.** WCAG requires a visible alternative when color communicates state and requires status changes to be exposed programmatically without moving focus. Persistent “busy” text disappearing is insufficient for screen-reader users unless availability is announced. [W3C: Use of Color](https://www.w3.org/WAI/WCAG22/Understanding/use-of-color.html) [W3C: Status Messages](https://www.w3.org/WAI/WCAG22/Understanding/status-messages.html)
3. **Long-running delegation should use truthful stages and timestamps rather than synthetic percent complete.** Apple distinguishes determinate work with a known duration from indeterminate work and warns that inaccurate progress can appear deceptive. MCP progress values must increase and may omit a total when it is unknown. The current fixed `55%` for every non-completed run should therefore become an indeterminate activity signal plus named milestones, elapsed time, last activity, and remaining caps. [Apple HIG: Progress Indicators](https://developer.apple.com/design/human-interface-guidelines/progress-indicators) [MCP: Progress](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/progress)
4. **Attention is a distinct interaction state, not another event in a log.** MCP tasks explicitly distinguish `working`, `input_required`, and terminal states, while elicitation requires clear server identity, reason, reviewable input, and decline/cancel paths. A question from Maki should appear as a focused action card that explains what is blocked and what each response permits. [MCP: Tasks](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/tasks) [MCP: Elicitation](https://modelcontextprotocol.io/specification/2025-11-25/client/elicitation)
5. **The best DX opportunity is a portable, redacted Run Receipt.** GitHub’s run experience makes status, step logs, execution time, artifacts, and failure diagnosis inspectable; pull requests separate conversation, commits, checks, and changed files. Maki’s stream JSON exposes session, duration, turns, stop reason, cost, usage, and result. A single receipt tying the capsule digest, timeline, exact checks, evidence, diff/commit, and draft PR together would make every run explainable and reproducible without exposing secrets. [GitHub Docs: Workflow Run Logs](https://docs.github.com/en/actions/how-tos/monitor-workflows/use-workflow-run-logs) [GitHub Docs: About Pull Requests](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/proposing-changes-to-your-work-with-pull-requests/about-pull-requests) [Maki Docs: Headless Mode](https://maki.sh/docs/headless/)

## Graphic design and accessibility sweep

### Problem: the visual hierarchy describes inventory, not urgency

The console’s four summary cards all use the same size, value treatment, and position. This is orderly, but it makes “45m · 30 turns” compete with “needs input” and “verified draft PR.” Apple advises placing important items near the top and leading edge, using alignment to communicate hierarchy, and grouping controls logically. [Apple HIG: Layout](https://developer.apple.com/design/human-interface-guidelines/layout)

**Solution inference:** create three visual strata:

- **Attention banner:** only present for `needs_input`, `paused_host_lost`, `paused_budget`, failure, or a consequential confirmation.
- **Run hero:** current state, plain-language activity, elapsed time, last activity, and the next expected transition.
- **Evidence detail:** checks, milestones, event ledger, authority, and publishing information behind progressive disclosure.

This makes the page read like an operational briefing rather than a box collection.

### Problem: status color lacks redundant shape and text semantics

The existing teal/coral status classes rely on color emphasis. WCAG requires a visible alternative to color for information, while Apple recommends pairing color with labels or glyph shapes and using the same color consistently for the same meaning. [W3C: Use of Color](https://www.w3.org/WAI/WCAG22/Understanding/use-of-color.html) [Apple HIG: Color](https://developer.apple.com/design/human-interface-guidelines/color)

**Solution inference:** give each state a stable icon, label, and short consequence:

- spinner + “Working — no action needed”;
- question mark + “Needs input — work is paused”;
- pause bars + “Host lost — credits stopped”;
- checkmark + “Completed — evidence verified”;
- cross + “Failed — inspect cause”;
- stop square + “Cancelled — no more work will run.”

Color becomes reinforcement rather than the information carrier.

### Problem: the progress bar implies knowledge the system does not have

The current display assigns `55%` to any non-completed run. Apple says determinate progress is appropriate when duration is well defined and that progress should be accurate; if duration is unknown, use an indeterminate indicator and move to determinate only when a reliable total becomes available. MCP permits progress without a total, but requires monotonic progress and human-readable messages. [Apple HIG: Progress Indicators](https://developer.apple.com/design/human-interface-guidelines/progress-indicators) [MCP: Progress](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/progress)

**Solution inference:** replace percentage with a milestone rail—Prepared, Worktree ready, Maki working, Checks running, Evidence verified, Draft PR opened—and use an indeterminate pulse only within the active stage. Show the hard caps separately as time/turn gauges because those totals are genuine.

### Problem: dynamic state is not exposed as a coherent accessible announcement

Updating only a number or removing “waiting” can leave assistive-technology users without context. W3C recommends announcing the whole meaningful status and explicitly notes that the end of a waiting state may need its own “available” message. [W3C: Status Messages](https://www.w3.org/WAI/WCAG22/Understanding/status-messages.html)

**Solution inference:** use a polite atomic status region for routine transitions and a persistent alert region only for actionable failures/questions. Announce complete phrases such as “Run 7 is waiting for your answer about database migration scope” and “Run 7 resumed; work is continuing.” Do not move keyboard focus for passive milestones.

### Problem: operation chips look decorative even though they represent actions

The menu is rendered as inert pills, so affordance, risk, availability, and keyboard focus are absent. WCAG calls for a visible keyboard focus indicator, at least 24×24 CSS-pixel pointer targets or sufficient spacing, and sufficient text contrast; Apple recommends enough space around controls and logical grouping. [W3C: Focus Visible](https://www.w3.org/WAI/WCAG22/Understanding/focus-visible.html) [W3C: Target Size (Minimum)](https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum) [W3C: Contrast (Minimum)](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html) [Apple HIG: Layout](https://developer.apple.com/design/human-interface-guidelines/layout)

**Solution inference:** either make the menu a genuine command surface with native buttons, visible focus, disabled reasons, keyboard navigation, and grouped headings, or remove it from the run view. Read operations, authority-increasing operations, and authority-reducing cancellation should never be visually interchangeable.

### Problem: motion is not governed by user preference

The current fill transition is small, but a fuller animated dashboard and pet can easily accumulate perpetual motion. W3C recommends eliminating unnecessary interaction animation or honoring reduced-motion preferences; Apple likewise advises reducing automatic and repetitive animation when Reduce Motion is active. [W3C: Animation from Interactions](https://www.w3.org/WAI/WCAG22/Understanding/animation-from-interactions) [Apple HIG: Accessibility](https://developer.apple.com/design/human-interface-guidelines/accessibility)

**Solution inference:** define a motion system with three rules: motion communicates a state transition, never mere aliveness; looping activity has a static equivalent; and `prefers-reduced-motion` removes spatial movement while retaining text/icon state changes.

## UX sweep

### Problem: “working” does not answer whether the user can safely leave

Apple recommends that progress help people decide whether to wait, do something else, restart later, or abandon the task. For background operations, Apple favors unobtrusive status and recommends notifying people on completion rather than demanding continuous attention. [Apple HIG: Progress Indicators](https://developer.apple.com/design/human-interface-guidelines/progress-indicators) [Apple HIG: Feedback](https://developer.apple.com/design/human-interface-guidelines/feedback)

**Solution inference:** every active run should explicitly state one of two contracts: “Safe to leave—Maki will pause if this Codex task disconnects” or “Keep this task open—the lease expires in N seconds.” Pair that with last heartbeat and the exact consequence of host loss.

### Problem: raw events make users interpret implementation vocabulary

The console currently prints `JSON.stringify(run.last_event)`. MCP logging is structured and supports severity, filtering, search, persistence, relevant context, and redaction, but it does not require raw wire data to be the primary experience. [MCP: Logging](https://modelcontextprotocol.io/specification/2025-11-25/server/utilities/logging)

**Solution inference:** present a curated narrative timeline by default—“Changed 3 files,” “Tests passed,” “Waiting for scope decision”—with timestamp, source, and evidence link. Keep raw normalized events in a developer drawer with severity filters and copy/download controls.

### Problem: the result is less prominent than the execution machinery

GitHub separates the proposed outcome into conversation/context, chronological commits, automated checks, and changed files, making review evidence navigable. Draft pull requests explicitly represent work that is shareable but not yet mergeable. [GitHub Docs: About Pull Requests](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/proposing-changes-to-your-work-with-pull-requests/about-pull-requests) [GitHub Docs: Reviewing Changes](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/reviewing-changes-in-pull-requests)

**Solution inference:** completed runs should transform into a Handoff view whose leading content is: what changed, why it satisfies acceptance, checks and their evidence, unresolved caveats, and the draft PR. The operational timeline becomes supporting detail.

### Problem: no visible trust explanation accompanies delegated authority

Apple’s design principles call for transparency about what a product does, why it requests permission, what data it uses, and how it protects information. Maki’s permissions combine session, config, and builtin rules; any matching deny wins, and some “always allow” choices generalize scopes. [Apple HIG: Design Principles](https://developer.apple.com/design/human-interface-guidelines/design-principles) [Maki Docs: Permissions](https://maki.sh/docs/permissions/)

**Solution inference:** add an “Authority” disclosure that summarizes effective tools, shell/network access, model/provider, repository/worktree, publish authority, expiry, and who authorized the capsule. Show denied capabilities as well as allowed ones; this makes the safety story visible instead of merely true.

### UX killer feature: the **Coffee Mode contract**

Before starting, show a one-screen promise in user language:

> “Maki will work only in this isolated branch, use these capabilities, stop after 45 minutes or 30 turns, pause if your Codex host disappears, and return only for a question, failure, or verified draft PR.”

After acceptance, collapse it into a persistent “Safe to leave” badge with the next wake condition. This feature converts several technical protections—capsule, worktree, lease, attention policy, Evidence Gate—into one understandable product promise. It follows Apple’s transparency and feedback principles and MCP’s durable-task/`input_required` model. [Apple HIG: Design Principles](https://developer.apple.com/design/human-interface-guidelines/design-principles) [MCP: Tasks](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/tasks)

## DX sweep

### Problem: inspection is split across run state, ledger, worktree, checks, and GitHub

GitHub workflow runs offer per-job/step status, searchable/downloadable logs, execution time, artifacts, and failed-step diagnosis. GitHub pull requests expose commits, checks, diffs, and merge blockers. [GitHub Docs: Workflow Run Logs](https://docs.github.com/en/actions/how-tos/monitor-workflows/use-workflow-run-logs) [GitHub Docs: About Status Checks](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/collaborating-on-repositories-with-code-quality-features/about-status-checks) [GitHub Docs: About Pull Requests](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/proposing-changes-to-your-work-with-pull-requests/about-pull-requests)

**Solution inference:** use a stable run-detail route with tabs for Overview, Timeline, Changes, Checks, Authority, and Raw. Every datum should carry a copyable run ID, timestamp, source, and link to its canonical evidence.

### Problem: reproducibility is possible but not packaged as a developer artifact

Maki’s JSON output includes duration, turn count, result, stop reason, session ID, total cost, and usage; stream mode provides bidirectional NDJSON, explicit session IDs/resume, turn caps, and exact allowed/disallowed tool lists. [Maki Docs: Headless Mode](https://maki.sh/docs/headless/)

**Solution inference:** materialize a deterministic, redacted manifest alongside every run: capsule digest and version, base commit, harness and Maki hashes, model, allowed tools/MCP hashes, normalized event hash, commands/checks with exit status, resulting commit, and publication result. Include commands to verify—not necessarily rerun—the receipt locally.

### Problem: logs lack a documented severity and disclosure model

MCP logging standardizes syslog severity, client-set minimum levels, logger names, JSON-serializable context, filtering/search, persistence, rate limiting, and removal of sensitive information. [MCP: Logging](https://modelcontextprotocol.io/specification/2025-11-25/server/utilities/logging)

**Solution inference:** map ledger events into stable developer-facing severities and logger names; redact before persistence; collapse `debug` by default; pin `warning`/`error`; and reserve `alert` for immediate action. This yields inspectability without turning the interface into stderr with rounded corners.

### Problem: custom durable-run semantics may drift from the emerging protocol model

MCP Tasks now defines durable state, deferred result retrieval, polling hints, task listing, `input_required`, cancellation, full status notifications, related-task metadata, and immutable terminal states—but the specification labels Tasks experimental. [MCP: Tasks](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/tasks)

**Solution inference:** retain the existing stable Maki tool interface for v1, but add an internal compatibility matrix between Delegation Run states and MCP Task states. Do not expose experimental task augmentation as the only interface yet. This preserves current contracts while making future protocol adoption a measured migration rather than a rewrite.

### DX killer feature: the **Run Receipt**

Offer `Copy receipt`, `Download receipt.json`, and `Verify receipt` from every terminal run. The receipt should be a content-addressed, redacted evidence index, not a heap of copied logs. It should answer in one artifact:

- what request and authority were sealed;
- what exact Maki/harness/model executed;
- what changed from which base commit;
- what checks ran and where their evidence lives;
- whether publishing occurred and which draft PR represents the result;
- whether any evidence is missing or contradictory.

GitHub’s division of run logs, checks, artifacts, commits, and diffs supplies the inspectability model; Maki supplies stable session/usage/result metadata; MCP supplies structured redacted logging. [GitHub Docs: Monitor Workflows](https://docs.github.com/en/actions/how-tos/monitor-workflows) [Maki Docs: Headless Mode](https://maki.sh/docs/headless/) [MCP: Logging](https://modelcontextprotocol.io/specification/2025-11-25/server/utilities/logging)

## IxD sweep

### Problem: pause, resume, cancel, and answer are presented as peer operations without consequences

Apple recommends allowing interruption when safe, offering pause when cancellation loses progress, and warning about negative consequences. It also advises that alerts be reserved for essential, actionable information and that button labels describe results. [Apple HIG: Progress Indicators](https://developer.apple.com/design/human-interface-guidelines/progress-indicators) [Apple HIG: Alerts](https://developer.apple.com/design/human-interface-guidelines/alerts)

**Solution inference:** actions should be state-shaped:

- Working: Pause, Cancel.
- Needs input: Answer, Decline, Cancel.
- Host lost / budget paused: Review new capsule, Resume, Cancel.
- Completed: Open draft PR, Copy handoff, Inspect receipt.
- Failed: Inspect cause, Plan resume, Cancel/retain.

Each action should state its consequence inline. Confirm only irreversible or surprising loss; do not add modal friction to safe, undoable state changes.

### Problem: cancellation acknowledgement can be mistaken for cancellation completion

MCP cancellation is subject to races; UIs should indicate that cancellation was requested. For durable tasks, a valid cancel request must transition the task to `cancelled` before the response, and that terminal state may not later change even if underlying work races to completion. [MCP: Cancellation](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/cancellation) [MCP: Tasks](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/tasks)

**Solution inference:** use an explicit transient “Stopping…” state after activation, disable duplicate controls, and show “Cancelled” only after the worker/ledger has committed that terminal state. Preserve the reason and any recoverable worktree rather than implying deletion.

### Problem: questions lack a formal interaction contract

MCP elicitation requires the client to identify the requesting server, explain why information is needed, permit review/modification, and provide decline and cancel. It distinguishes explicit decline from dismissal, and forbids form-mode requests for passwords, API keys, access tokens, and payment credentials. [MCP: Elicitation](https://modelcontextprotocol.io/specification/2025-11-25/client/elicitation)

**Solution inference:** represent an Attention Event as a typed card with requester, blocking reason, exact question, allowed answer shape, authority impact, and three distinct outcomes: Answer, Decline, and Dismiss. Never ask for a credential in the answer field. An answer that broadens authority should instead lead to a new sealed resume plan.

### Problem: asynchronous updates can either flood or disappear

MCP progress notifications are optional, rate-limited, tied to a unique active token, and must stop at terminal state. MCP task notifications are optional, so requestors should continue polling at the suggested interval. [MCP: Progress](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/progress) [MCP: Tasks](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/tasks)

**Solution inference:** separate three channels: passive milestone updates in the timeline, a single live status region for meaningful state changes, and host-level notifications only for attention or terminal outcomes. Poll/lease mechanics remain invisible unless degraded; “last updated” reveals their health without making heartbeat traffic into UX.

### IxD killer feature: the **Attention Dock**

Create one persistent, keyboard-accessible dock that appears only when a run needs a human. It should:

- identify the run and requester;
- explain why work stopped and whether credits are stopped;
- show the smallest answer form that can unblock work;
- preview the effect of Answer, Decline, Dismiss, Resume, or Cancel;
- preserve the question until explicitly resolved;
- return focus to the prior context after resolution and announce the resulting state.

This consolidates every wake-up interaction into one learned pattern while preserving MCP’s distinctions among `input_required`, accept/decline/cancel, and terminal cancellation. [MCP: Tasks](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/tasks) [MCP: Elicitation](https://modelcontextprotocol.io/specification/2025-11-25/client/elicitation) [W3C: Status Messages](https://www.w3.org/WAI/WCAG22/Understanding/status-messages.html)

## Recommended design order

1. **Truthful state model in the presentation:** semantic state labels, milestone rail, timestamps, and accessible announcements.
2. **Attention Dock:** make questions and interrupted runs safely actionable.
3. **Outcome-first Handoff:** elevate verified code, tests, caveats, and draft PR above telemetry.
4. **Run Receipt:** create the durable DX artifact that ties authority, execution, evidence, and publication together.
5. **Visual-system refinement:** hierarchy, typography, spacing, icons, contrast validation, focus, reduced motion, and responsive layouts.

This order is deliberate: a beautiful dashboard that misstates progress or hides authority is merely an attractive liar.

## Primary sources

- [Apple Human Interface Guidelines: Accessibility](https://developer.apple.com/design/human-interface-guidelines/accessibility)
- [Apple Human Interface Guidelines: Alerts](https://developer.apple.com/design/human-interface-guidelines/alerts)
- [Apple Human Interface Guidelines: Color](https://developer.apple.com/design/human-interface-guidelines/color)
- [Apple Human Interface Guidelines: Design Principles](https://developer.apple.com/design/human-interface-guidelines/design-principles)
- [Apple Human Interface Guidelines: Feedback](https://developer.apple.com/design/human-interface-guidelines/feedback)
- [Apple Human Interface Guidelines: Layout](https://developer.apple.com/design/human-interface-guidelines/layout)
- [Apple Human Interface Guidelines: Progress Indicators](https://developer.apple.com/design/human-interface-guidelines/progress-indicators)
- [GitHub Docs: About Pull Requests](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/proposing-changes-to-your-work-with-pull-requests/about-pull-requests)
- [GitHub Docs: About Status Checks](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/collaborating-on-repositories-with-code-quality-features/about-status-checks)
- [GitHub Docs: Monitor Workflows](https://docs.github.com/en/actions/how-tos/monitor-workflows)
- [GitHub Docs: Reviewing Changes in Pull Requests](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/reviewing-changes-in-pull-requests)
- [GitHub Docs: Using Workflow Run Logs](https://docs.github.com/en/actions/how-tos/monitor-workflows/use-workflow-run-logs)
- [Maki Docs: Headless Mode](https://maki.sh/docs/headless/)
- [Maki Docs: Permissions](https://maki.sh/docs/permissions/)
- [MCP Specification: Cancellation](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/cancellation)
- [MCP Specification: Elicitation](https://modelcontextprotocol.io/specification/2025-11-25/client/elicitation)
- [MCP Specification: Logging](https://modelcontextprotocol.io/specification/2025-11-25/server/utilities/logging)
- [MCP Specification: Progress](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/progress)
- [MCP Specification: Tasks](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/tasks)
- [W3C: Animation from Interactions](https://www.w3.org/WAI/WCAG22/Understanding/animation-from-interactions)
- [W3C: Contrast (Minimum)](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html)
- [W3C: Focus Visible](https://www.w3.org/WAI/WCAG22/Understanding/focus-visible.html)
- [W3C: Status Messages](https://www.w3.org/WAI/WCAG22/Understanding/status-messages.html)
- [W3C: Target Size (Minimum)](https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum)
- [W3C: Use of Color](https://www.w3.org/WAI/WCAG22/Understanding/use-of-color.html)
