# ADR 0001: Pin an unmodified upstream Maki binary

Status: accepted

## Decision

Package the macOS arm64 binary built with `cargo build --release --locked` from Maki v0.4.1, commit `d5fba11fd85b48f21c519c08a3f9a1e379b9bc4a`. Preserve its MIT license, build metadata, and SHA-256. The runtime launcher verifies provenance and never downloads, updates, or compiles.

## Consequences

The child SDK contract is concrete and reproducible. Upgrades are deliberate release events with fake-stream tests and one opt-in provider smoke. The 76 MiB binary increases package size, which is less costly than an unreviewed runtime installer.

