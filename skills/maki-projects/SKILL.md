---
name: maki-projects
description: Enroll, inspect, diagnose, repair, or retire git projects for guarded Maki delegation. Use for Maki setup, doctor failures, provider/model readiness, project allowlists, repository .maki audits, or external profile maintenance.
---

# Maki Projects

Project Enrollment is external state. Do not add Maki files to the target repository.

## Enroll

1. Call `maki_doctor`. Report failed checks before proceeding.
2. Establish the canonical repository path and identity.
3. Ask for or infer only request-relevant exact provider/models, skills, MCPs, bash commands, network destinations, and whether draft-PR publishing is allowed.
4. Call `maki_plan_enrollment`. Present the plan and its capability ceiling.
5. Use the returned exact token with `maki_execute_enrollment` only when enrollment is part of the user's request.
6. Confirm that the repository was not mutated.

Repository-owned `.maki` configuration is hashed at enrollment. A later change fails delegation readiness until deliberately re-enrolled. Do not broaden authority merely to clear a doctor error.

## Diagnose and repair

Use `maki_doctor` for packaged-binary checksums, independent Maki profile authentication, git, `gh`, state root, and platform. Repair the narrow failing layer. The launcher must never download or compile at runtime.

Unenrollment and cleanup are not MCP v1 mutations. Explain the external profile/worktree paths and request explicit approval before removing recoverable evidence.

