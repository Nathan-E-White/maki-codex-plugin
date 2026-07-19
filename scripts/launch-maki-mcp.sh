#!/bin/zsh
set -euo pipefail

plugin_root=${0:A:h:h}
harness="$plugin_root/bin/maki-codex-darwin-arm64"
maki="$plugin_root/bin/maki-darwin-arm64"

[[ $(uname -s) == Darwin && $(uname -m) == arm64 ]] || { print -u2 "maki: v1 requires macOS arm64"; exit 64; }

for binary in "$harness" "$maki"; do
  [[ -x "$binary" ]] || { print -u2 "maki: missing executable $binary"; exit 66; }
  checksum_file="$binary.sha256"
  [[ -f "$checksum_file" ]] || { print -u2 "maki: missing checksum $checksum_file"; exit 66; }
  expected=$(awk '{print $1}' "$checksum_file")
  actual=$(shasum -a 256 "$binary" | awk '{print $1}')
  [[ "$actual" == "$expected" ]] || { print -u2 "maki: checksum mismatch for $binary"; exit 65; }
done

if [[ -z ${MAKI_CODEX_STATE_ROOT:-} ]]; then
  export MAKI_CODEX_STATE_ROOT="$HOME/.codex/state/maki"
fi

exec "$harness" mcp
