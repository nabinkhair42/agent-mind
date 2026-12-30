#!/bin/sh
# Puts a version on GitHub as a draft, with the signed list by which a running AgentMind finds it. Nobody sees a draft.
# The packages come from a run of .github/workflows/packages.yml; this computer compiles only the small signing tool.
# Usage: release.sh <key file> <number of the run>
set -eu
key=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
run=$2
case $run in '' | *[!0-9]*) echo "Name the run by its number, as in the address of its page." >&2; exit 1 ;; esac
cd "$(dirname "$0")/.."
version=$(cargo pkgid -p agentmind-desktop)
version=${version##*[#@]}
tag=v$version

case $key in "$PWD"/*) echo "Keep the key outside of the repository." >&2; exit 1 ;; esac
[ -z "$(git status --porcelain)" ] || { echo "Commit or remove your changes first." >&2; exit 1; }
git fetch -q origin main
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || { echo "This is not what origin/main has." >&2; exit 1; }

[ "$(head -n 1 packaging/notes.md)" = "# AgentMind $version" ] || { echo "packaging/notes.md is not about $version." >&2; exit 1; }

# An app with no key in it, or another one, would never take an update again.
public=$(cargo run -q --release --locked -p agentmind-release -- "$key")
grep -q "^const KEY: &str = \"$public\";" crates/desktop/src/update.rs || {
    echo "KEY in crates/desktop/src/update.rs is not the public half of this key: $public" >&2
    exit 1
}

list=$(mktemp -d)
trap 'rm -rf "$list"' EXIT
[ "$(gh run view "$run" --json workflowName,conclusion -q '.workflowName + " " + .conclusion')" = "Packages success" ] ||
    { echo "Run $run is no finished run of the workflow Packages." >&2; exit 1; }
gh run download "$run" -D "$list/run"
from=$list/packages
mkdir "$from"
find "$list/run" -type f -exec mv {} "$from/" \;
# What the jobs said they made, from the commit that is released.
(cd "$from" && shasum -a 256 -c SHA256SUMS > /dev/null) || { echo "The packages are not those that run $run made." >&2; exit 1; }
[ "$(cat "$from/commit")" = "$(git rev-parse HEAD)" ] || { echo "Run $run built $(cat "$from/commit"), not this commit." >&2; exit 1; }

mac=$from/AgentMind-$version-macos-aarch64.tar.gz
windows=$from/AgentMind-$version-windows-x86_64.tar.gz
# What people download by hand, with the names from the scripts beside this one.
set -- "$from/AgentMind-$version-arm64.dmg" "$from/AgentMind-$version-x64-setup.exe" \
    "$from/agentmind_${version}_amd64.deb" "$from/agentmind_${version}_arm64.deb" \
    "$from/agentmind-$version-1.x86_64.rpm" "$from/agentmind-$version-1.aarch64.rpm" \
    "$from/agentmind-$version-linux-x86_64.tar.gz" "$from/agentmind-$version-linux-aarch64.tar.gz"
missing=
for file in "$mac" "$windows" "$@"; do
    [ -s "$file" ] || { echo "$file is missing." >&2; missing=1; }
done
[ -z "$missing" ] || exit 1

# The key in the packages too: those from before it was there, and those of a test, take any key.
for file in "$mac" "$windows" "$from/agentmind-$version-linux-x86_64.tar.gz" "$from/agentmind-$version-linux-aarch64.tar.gz"; do
    tar -xOzf "$file" | LC_ALL=C grep -aq "$public" || { echo "$file was built without this key." >&2; exit 1; }
    ! tar -xOzf "$file" | LC_ALL=C grep -aq AGENTMIND_TEST_KEY || { echo "$file was built for a test." >&2; exit 1; }
    ! tar -xOzf "$file" | LC_ALL=C grep -aqF "$HOME/" || { echo "$file names the folder of who built it." >&2; exit 1; }
    ! tar -xOzf "$file" | LC_ALL=C grep -aqE '/(Users|home)/runner/' || { echo "$file names the folder of GitHub's runner." >&2; exit 1; }
done

repo=$(gh repo view --json url -q .url)
cargo run -q --release --locked -p agentmind-release -- \
    "$key" "$version" "$repo/releases/download/$tag" "$mac" "$windows" > "$list/versions"
# The website links to these two, so their names must never change.
cp "$from/AgentMind-$version-arm64.dmg" "$list/AgentMind-mac-arm64.dmg"
cp "$from/AgentMind-$version-x64-setup.exe" "$list/AgentMind-windows-x64-setup.exe"
# The list has the same notes, without what only a first install needs.
{
    tail -n +3 packaging/notes.md
    cat <<'END'

**Update:** AgentMind on a Mac or on Windows finds this version by itself. On Linux, and for a first install: [how, for each system](https://github.com/nabinkhair42/agent-mind#install). The Mac refuses the app the first time, because it has no certificate from Apple: System Settings > Privacy & Security > Open Anyway.

Something wrong? [How to report it](https://github.com/nabinkhair42/agent-mind/blob/main/CONTRIBUTING.md#report-a-fault), never with a transcript.
END
} > "$list/notes.md"
# As a draft, because computers must not find the list before the packages are there.
gh release create "$tag" --draft --target "$(git rev-parse HEAD)" --title "AgentMind $version" --notes-file "$list/notes.md" \
    "$mac" "$windows" "$@" "$list/versions" "$list/AgentMind-mac-arm64.dmg" "$list/AgentMind-windows-x64-setup.exe"
echo "Look at the draft. This makes it public: gh release edit $tag --draft=false --latest"
