#!/bin/sh
# Puts a version on GitHub as a draft, with the signed list by which a running AgentMind finds it. Nobody sees a draft.
# Usage: release.sh <key file> <folder with the packages of all systems>
set -eu
key=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
from=$(cd "$2" && pwd)
cd "$(dirname "$0")/.."
version=$(cargo pkgid -p agentmind-desktop)
version=${version##*[#@]}
tag=v$version

case $key in "$PWD"/*) echo "Keep the key outside of the repository." >&2; exit 1 ;; esac
[ -z "$(git status --porcelain)" ] || { echo "Commit or remove your changes first." >&2; exit 1; }
git fetch -q origin main
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || { echo "This is not what origin/main has." >&2; exit 1; }

mac=$from/AgentMind-$version-macos-aarch64.tar.gz
windows=$from/AgentMind-$version-windows-x86_64.tar.gz
image=$from/AgentMind-$version-arm64.dmg
installer=$from/AgentMind-$version-x64-setup.exe
for file in "$mac" "$windows" "$image" "$installer"; do
    [ -f "$file" ] || { echo "$file is missing." >&2; exit 1; }
done

# An app with no key in it, or another one, would never take an update again.
public=$(cargo run -q --release -p agentmind-desktop --example release -- "$key")
grep -q "^const KEY: &str = \"$public\";" crates/desktop/src/update.rs || {
    echo "KEY in crates/desktop/src/update.rs is not the public half of this key: $public" >&2
    exit 1
}

list=$(mktemp -d)
trap 'rm -rf "$list"' EXIT
repo=$(gh repo view --json url -q .url)
cargo run -q --release -p agentmind-desktop --example release -- \
    "$key" "$version" "$repo/releases/download/$tag" "$mac" "$windows" > "$list/versions"
# As a draft, because computers must not find the list before the packages are there.
gh release create "$tag" --draft --target "$(git rev-parse HEAD)" --title "AgentMind $version" --generate-notes \
    "$mac" "$windows" "$image" "$installer" "$list/versions"
echo "Look at the draft. This makes it public: gh release edit $tag --draft=false --latest"
