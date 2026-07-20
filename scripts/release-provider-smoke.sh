#!/bin/zsh
set -euo pipefail
[[ ${MAKI_RELEASE_PROVIDER_SMOKE:-} == 1 ]] || { print -u2 "set MAKI_RELEASE_PROVIDER_SMOKE=1 to spend provider credits"; exit 64; }
[[ -n ${MAKI_RELEASE_MODEL:-} ]] || { print -u2 "MAKI_RELEASE_MODEL must be an exact provider/model"; exit 64; }
[[ -n ${MAKI_PROFILE:-} && -d $MAKI_PROFILE ]] || { print -u2 "MAKI_PROFILE must be an independent profile directory"; exit 64; }

plugin_root=${0:A:h:h}
fixture=$(mktemp -d /private/tmp/maki-release-smoke.XXXXXX)
trap 'rm -rf -- "$fixture"' EXIT
cd "$fixture"
git init -q
git config user.email maki-smoke@example.invalid
git config user.name "Maki Release Smoke"
git config commit.gpgsign false
print 'fixture' > README.md
git add README.md
git commit -q -m fixture

env \
  HOME="$MAKI_PROFILE/home" \
  XDG_CONFIG_HOME="$MAKI_PROFILE/config" \
  XDG_DATA_HOME="$MAKI_PROFILE/data" \
  XDG_STATE_HOME="$MAKI_PROFILE/state" \
  XDG_CACHE_HOME="$MAKI_PROFILE/cache" \
  "$plugin_root/bin/maki-darwin-arm64" \
  --print \
  --output-format stream-json \
  --exit-on-done \
  --no-commands \
  --model "$MAKI_RELEASE_MODEL" \
  --max-turns 2 \
  --allowed-tools Read,Write,Edit \
  --disallowed-tools Bash \
  'Create smoke.txt containing exactly: maki sdk smoke ok'

[[ $(<smoke.txt) == 'maki sdk smoke ok' ]]
git diff --exit-code -- README.md
print "provider smoke passed for $MAKI_RELEASE_MODEL"
