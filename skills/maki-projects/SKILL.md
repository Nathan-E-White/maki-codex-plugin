---
name: maki-projects
description: Enroll, inspect, diagnose, repair, or retire git projects for guarded Maki delegation. Use for Maki setup, doctor failures, provider/model readiness, project allowlists, repository .maki audits, or external profile maintenance.
---

# Maki Projects

Project Enrollment is external state. Do not add Maki files to the target repository.

## Enroll

1. Call `maki_doctor`. Report failed checks before proceeding.
2. Establish the canonical repository path and identity.
3. Ask for or infer only request-relevant exact provider/models, skills, executable tool names (including individual `mcp__server__tool` names), MCP servers, bash commands, network destinations, and whether draft-PR publishing is allowed. Bash, WebFetch, and WebSearch are projected from their non-empty exact allowlists; MCP tool names remain explicit. Because Maki provider traffic shares the subprocess sandbox, Bash, code-execution, task, and MCP tools require the separately sealed `unrestricted-child-network` authority. Explain that broad capability plainly; never infer it silently. Evidence checks remain offline.
4. Call `maki_plan_enrollment`. Present the plan and its capability ceiling.
5. Use the returned exact token with `maki_execute_enrollment` only when enrollment is part of the user's request.
6. Confirm that the repository was not mutated.

Repository-owned `.maki/skills` and `.mcp.json` configuration is hashed at enrollment. Only explicitly enrolled skill directories and MCP server names are accepted; repository rules, commands, plugins, symlinks, and unlisted servers fail closed. A later change fails delegation readiness until deliberately re-enrolled. Do not broaden authority merely to clear a doctor error.

## Diagnose and repair

Use `maki_doctor` for packaged-binary checksums, independent Maki profile authentication, git, `gh`, state root, and platform. `MAKI_PROFILE` is an absolute profile directory with `data/`, `state/`, and optional `cache/`; only those stores are copied, while global configuration starts empty inside the environment-cleared run sandbox. Repair the narrow failing layer. The launcher must never download or compile at runtime.

Unenrollment and cleanup are not MCP v1 mutations. Explain the external profile/worktree paths and request explicit approval before removing recoverable evidence.
