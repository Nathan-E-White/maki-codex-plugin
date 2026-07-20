# ADR 0002: Seal request authority and keep publishing in the harness

Status: accepted

## Decision

Every enrollment, start, and resume consumes an exact HMAC-sealed token. Delegation capsules are immutable, single-use, expire after 15 minutes for startup, contain no credentials, and cannot exceed enrolled capability ceilings. Maki edits only its worktree. The harness alone commits, pushes, and opens a draft PR after deterministic evidence passes.

## Consequences

An implementation request can start without a redundant confirmation when enrollment already permits it. Model/provider substitution and permission expansion fail readiness. Cancellation needs no token because it only reduces authority. Maki can never merge.

