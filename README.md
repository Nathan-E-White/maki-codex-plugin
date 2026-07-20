# Maki Codex Delegation Plugin

Maki delegates well-defined coding work to the pinned upstream Maki v0.4.1 binary through a guarded Rust STDIO MCP harness. The harness seals request-bound authority, creates an external git worktree, leases the detached worker to the supervising Codex task, verifies deterministic evidence, and owns the commit/push/draft-PR handoff.

> [!CAUTION]
> **Caveat emptor.** This plugin and its original harness code are currently **unlicensed**, experimental software. They are provided as-is, without warranties or guarantees. We make a reasonable effort to build a quality product, but users receive exactly as many guarantees as they paid for: none. Review [DISCLAIMER.md](DISCLAIMER.md) before installing or running it. The separately bundled upstream Maki binary remains subject to its own MIT license.

![Maki-roll mechanic workshop](assets/maki-widescreen.png)

## Safety boundary

Maki is the only v1 worker. It never receives Codex credentials or connectors and never publishes. A single-use capsule fixes the repository, base commit, exact model, capability ceiling, allowlist hashes, worktree, 45-minute limit, and 30-turn limit. If the Codex host stops renewing the lease, the worker is interrupted and persisted as `paused_host_lost`.

The MCP server exposes planning, enrollment, run supervision, cancellation, and evidence handoff tools over local STDIO only. The interactive `ui://maki/run-console` resource is bundled in the binary.

## Package

- `bin/maki-darwin-arm64`: upstream v0.4.1 at `d5fba11fd85b48f21c519c08a3f9a1e379b9bc4a`.
- `bin/maki-codex-darwin-arm64`: this Rust harness.
- `vendor/maki`: upstream Maki's MIT license and build provenance. That license applies to upstream Maki, not to this plugin's original code.
- `skills`: router plus project, delegation, run, and review workflows.
- `assets/pet`: complete 8×9 Codex pet package; it is not installed automatically.

The launcher verifies both SHA-256 files and refuses non-macOS-arm64 hosts. It never downloads or compiles at runtime.

## Build and verify

```sh
./scripts/build-harness.sh
./scripts/verify-package.sh
```

Rebuilding upstream is an explicit release action:

```sh
./scripts/build-pinned-maki.sh
```

The provider-free CI uses the deterministic fake Maki. The opt-in `release-provider-smoke.sh` spends provider credits only when `MAKI_RELEASE_PROVIDER_SMOKE=1` and an exact `MAKI_RELEASE_MODEL` are supplied.

## Release shakedown

The normal verifier runs formatting, Clippy with warnings denied, every provider-free Rust test, plugin and skill validation, checksum verification, and package inspection. Two destructive-looking lanes are deliberately opt-in but operate only on disposable local repositories:

```sh
MAKI_CHAOS_EXECUTE=1 ./scripts/run-chaos.sh
MAKI_MUTATION_EXECUTE=1 ./scripts/run-mutations.sh
```

The chaos runner injects malformed SDK output, host-lease loss followed by resume, and cancellation before evidence/publishing. The mutation runner targets the capsule, delegation gate, evidence gate, lease/state reducer, durable run store, worker permission/sandbox boundary, readiness checks, and publisher ordering. The STDIO integration test exercises the public enrollment → sealed delegation → start → wait → handoff path with a deterministic fake, while the ignored `provider_harness_smoke` test exercises the packaged Maki binary through the real worker, macOS sandbox, isolated profile, evidence gate, and commit handoff. The latter requires `MAKI_PROVIDER_SMOKE=1`, `MAKI_PROFILE`, and `MAKI_RELEASE_MODEL` and spends provider credit.

## State and publishing

Managed profiles, sealed-nonce history, run ledgers, evidence, and worktrees default to `~/.codex/state/maki`; set `MAKI_CODEX_STATE_ROOT` to override. `MAKI_PROFILE` must point to an absolute, independently authenticated Maki profile directory containing `data/`, `state/`, and optional `cache/`. The worker validates provider credential structure and permissions, copies only those authentication/session stores, creates an isolated permission profile, clears the inherited environment, and launches the real Maki binary under macOS `sandbox-exec`. Reads are limited to the canonical worktree, run profile, packaged executable, and required macOS/runtime directories; writes are limited to the run directory and isolated worktree. Repository `.maki/skills` and `.mcp.json` entries must be explicitly enrolled; rules, commands, plugins, and unlisted servers fail closed. Because provider traffic and tool subprocesses share Maki's process sandbox, Bash, code-execution, task, and MCP tools fail closed unless the capsule and enrollment both include the honest `unrestricted-child-network` capability; hostname entries constrain WebFetch only. Evidence checks always run environment-cleared with outbound networking denied. Target repositories receive no enrollment files. Recoverable worktrees and evidence are retained. Draft PR publication additionally requires a matching GitHub remote, authenticated `gh`, and sealed publishing authority. Merging is never automatic.
