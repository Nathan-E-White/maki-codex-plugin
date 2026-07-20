# ADR 0003: Lease detached workers and keep profiles external

Status: accepted

## Decision

Project policy, run ledgers, sessions, evidence, and worktrees live under an overrideable external state root. A detached worker may consume provider credits only while a local lease is current. The supervising long-poll renews that lease without calling a model. Expiry interrupts Maki, retains state, and records `paused_host_lost`.

## Consequences

Enrollment causes no target-repository mutation. Host disappearance cannot leave an unbounded paid worker. Recovery uses a new capsule and the existing session/worktree. Evidence remains recoverable until an explicit cleanup feature is authorized later.

