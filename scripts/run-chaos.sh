#!/bin/zsh
set -euo pipefail

[[ ${MAKI_CHAOS_EXECUTE:-} == 1 ]] || {
  print -u2 "set MAKI_CHAOS_EXECUTE=1 to run disposable local fault experiments"
  exit 64
}

plugin_root=${0:A:h:h}
manifest="$plugin_root/tests/chaos/experiments.json"
evidence_dir="$plugin_root/.local/chaos-evidence"
mkdir -p "$evidence_dir"

jq -e '.version == 1 and (.experiments | length == 3) and all(.experiments[]; (.timeout_seconds > 0 and .timeout_seconds <= 15))' "$manifest" >/dev/null

started=$(date -u +%Y-%m-%dT%H:%M:%SZ)
python3 "$plugin_root/scripts/run-bounded.py" 60 cargo test --test contracts
python3 "$plugin_root/scripts/run-bounded.py" 45 cargo test --test chaos_resilience -- --test-threads=1
finished=$(date -u +%Y-%m-%dT%H:%M:%SZ)
evidence="$evidence_dir/$(date -u +%Y%m%dT%H%M%SZ).json"
jq -n \
  --arg started "$started" \
  --arg finished "$finished" \
  --arg manifest "$manifest" \
  '{ok:true, scope:"disposable-local", baseline:true, fault_injection:true, recovery:true, started_at:$started, finished_at:$finished, manifest:$manifest}' > "$evidence"
print "chaos evidence: $evidence"
