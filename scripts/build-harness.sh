#!/bin/zsh
set -euo pipefail
plugin_root=${0:A:h:h}
cd "$plugin_root"
cargo build --release --locked
cp target/release/maki-codex bin/maki-codex-darwin-arm64
shasum -a 256 bin/maki-codex-darwin-arm64 | sed 's#  bin/#  #' > bin/maki-codex-darwin-arm64.sha256
