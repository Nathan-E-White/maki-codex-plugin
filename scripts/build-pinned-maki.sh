#!/bin/zsh
set -euo pipefail

plugin_root=${0:A:h:h}
source_commit=d5fba11fd85b48f21c519c08a3f9a1e379b9bc4a
source_dir=$(mktemp -d /private/tmp/maki-source.XXXXXX)
trap 'rm -rf -- "$source_dir"' EXIT

git -C "$source_dir" init -q
git -C "$source_dir" remote add origin https://github.com/tontinton/maki.git
git -C "$source_dir" fetch --depth 1 origin "$source_commit"
git -C "$source_dir" checkout --detach FETCH_HEAD
[[ $(git -C "$source_dir" rev-parse HEAD) == "$source_commit" ]]

cargo build --release --locked --manifest-path "$source_dir/Cargo.toml"
cp "$source_dir/target/release/maki" "$plugin_root/bin/maki-darwin-arm64"
cp "$source_dir/LICENSE" "$plugin_root/vendor/maki/LICENSE"
shasum -a 256 "$plugin_root/bin/maki-darwin-arm64" | sed 's#  .*/#  #' > "$plugin_root/bin/maki-darwin-arm64.sha256"

