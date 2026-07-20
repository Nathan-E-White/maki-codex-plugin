#!/bin/zsh
set -euo pipefail
plugin_root=${0:A:h:h}
codex_root=${CODEX_HOME:-$HOME/.codex}
cd "$plugin_root"

python3 "$codex_root/skills/.system/plugin-creator/scripts/validate_plugin.py" .
for skill in skills/*; do
  [[ -d "$skill" ]] || continue
  python3 "$codex_root/skills/.system/skill-creator/scripts/quick_validate.py" "$skill"
done

for binary in bin/maki-darwin-arm64 bin/maki-codex-darwin-arm64; do
  expected=$(awk '{print $1}' "$binary.sha256")
  actual=$(shasum -a 256 "$binary" | awk '{print $1}')
  [[ "$actual" == "$expected" ]]
  file "$binary" | grep -q 'Mach-O 64-bit executable arm64'
done

cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
bin/maki-darwin-arm64 --version | grep -q '0.4.1'

test -f ui/run-console.html
test -f assets/pet/pet.json
test -f assets/pet/spritesheet.webp
test -f vendor/maki/LICENSE
test -f vendor/maki/PROVENANCE.json
