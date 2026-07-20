#!/bin/zsh
set -euo pipefail

[[ ${MAKI_MUTATION_EXECUTE:-} == 1 ]] || {
  print -u2 "set MAKI_MUTATION_EXECUTE=1 to run the guarded-core mutation suite"
  exit 64
}
command -v cargo-mutants >/dev/null || {
  print -u2 "cargo-mutants is required: cargo install cargo-mutants --locked"
  exit 69
}

plugin_root=${0:A:h:h}
cd "$plugin_root"
cargo mutants \
  --file 'src/capsule.rs' \
  --file 'src/gate.rs' \
  --file 'src/supervisor.rs' \
  --file 'src/evidence.rs' \
  --file 'src/state.rs' \
  --timeout 90 \
  --jobs 4 \
  --all-features

cargo mutants \
  --file 'src/worker.rs' \
  --file 'src/api.rs' \
  --file 'src/doctor.rs' \
  --file 'src/publisher.rs' \
  -F 'sandbox_profile|permission_allowed|write_permission_profile|verify_model_ready|profile_check|publish_draft|commit_verified|finalize_success|prepare_profile' \
  --timeout 90 \
  --jobs 4 \
  --all-features
