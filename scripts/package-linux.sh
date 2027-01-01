#!/usr/bin/env bash
# Package the Linux x86_64 release into a portable tar.gz.
#
# Usage (from the repository root, after building the release binary):
#   cargo build --release -p rs-shell
#   ./scripts/package-linux.sh
#
# The binary is expected at target/release/rs-shell (override with
# LINUX_BIN). Produces:
#   dist/rs-shell-v<version>-linux-x86_64.tar.gz
# containing a single top-level directory with the binary, README files and
# both license texts. Runtime system libraries (OpenGL, Wayland/X11,
# xkbcommon) are NOT bundled; they come from the user's distribution.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

version="$(sed -n 's/^[[:space:]]*version[[:space:]]*=[[:space:]]*"\(.*\)"/\1/p' Cargo.toml | head -n1)"
if [ -z "$version" ]; then
  echo "error: workspace.package.version not found in Cargo.toml" >&2
  exit 1
fi
echo "version: $version"

bin="${LINUX_BIN:-$repo_root/target/release/rs-shell}"
if [ ! -f "$bin" ]; then
  echo "error: Linux binary not found: $bin" >&2
  echo "       build it first: cargo build --release -p rs-shell" >&2
  exit 1
fi

dist="$repo_root/dist"
stage_name="rs-shell-v$version-linux-x86_64"
stage="$dist/$stage_name"
rm -rf "$stage"
mkdir -p "$stage"

cp "$bin" "$stage/rs-shell"
chmod +x "$stage/rs-shell"

for doc in README.md README.en.md LICENSE-MIT LICENSE-APACHE; do
  if [ ! -f "$repo_root/$doc" ]; then
    echo "error: $doc not found in repository root" >&2
    exit 1
  fi
  cp "$repo_root/$doc" "$stage/$doc"
done

tarball="$dist/$stage_name.tar.gz"
rm -f "$tarball"
tar -czf "$tarball" -C "$dist" "$stage_name"
rm -rf "$stage"

echo "Packaged:"
ls -la "$dist"
tar -tzf "$tarball"
