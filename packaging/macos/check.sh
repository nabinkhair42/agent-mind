#!/bin/sh
# Installs the disk image in a temporary folder, opens the app like Finder does, quits it, and checks each step.
# It uses empty data folders and stand-in agents, so it never touches real sessions.
# Usage: check.sh <disk image>
set -eu
work=$(mktemp -d /private/tmp/agentmind-check.XXXXXX)
trap 'hdiutil detach -quiet "$work/image" 2>/dev/null || true; rm -rf "$work"' EXIT
mkdir -p "$work/data" "$work/claude" "$work/codex" "$work/agents" "$work/image"

hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/image" "$1"
cp -R "$work/image/AgentMind.app" "$work/"
app=$work/AgentMind.app
codesign --verify --strict --deep "$app"
"$app/Contents/MacOS/agentmind" help | grep -q 'agentmind mcp'

# Finder gives an app a short PATH, so AgentMind asks the person's shell. This shell knows only the stand-ins.
finder_path=/usr/bin:/bin:/usr/sbin:/sbin
if PATH=$finder_path command -v claude codex; then echo "check.sh: a real agent is on Finder's PATH" >&2; exit 1; fi
printf '#!/bin/sh\necho "$(basename "$0") $*" >> "%s/calls"\necho "[]"\n' "$work" > "$work/agents/claude"
cp "$work/agents/claude" "$work/agents/codex"
printf '#!/bin/sh\nPATH=%s:/usr/bin:/bin\nexport PATH\nexec /bin/sh -c "$2"\n' "$work/agents" > "$work/shell"
chmod +x "$work/agents/claude" "$work/agents/codex" "$work/shell"

# env -i, because open passes this terminal's environment on, and the app would then find the real agents.
# A made-up HOME, because OpenCode, Copilot, VS Code, Antigravity, Kiro, Cursor and Grok Build are found through it.
env -i HOME="$HOME" /usr/bin/open -n --env HOME="$work" --env PATH="$finder_path" --env SHELL="$work/shell" \
    --env AGENTMIND_HOME="$work/data" --env CLAUDE_CONFIG_DIR="$work/claude" --env CODEX_HOME="$work/codex" \
    --stdout "$work/output" --stderr "$work/output" "$app"

osascript -l JavaScript - "$app" "$work" <<'JS'
ObjC.import("AppKit");
ObjC.import("CoreGraphics");
function run([path, work]) {
  const wait = (what, seconds, test) => {
    for (const end = Date.now() + seconds * 1000; Date.now() < end; delay(0.02)) {
      const found = test();
      if (found) return found;
    }
    throw new Error("gave up waiting for " + what);
  };
  const app = wait("the app", 10, () =>
    $.NSWorkspace.sharedWorkspace.runningApplications.js.find((a) => !a.bundleURL.isNil() && a.bundleURL.path.js === path));
  const pid = app.processIdentifier;
  const started = app.launchDate.timeIntervalSince1970 * 1000;
  let result;
  try {
    const size = wait("its window", 20, () => {
      const list = ObjC.deepUnwrap(ObjC.castRefToObject($.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly, 0)));
      const win = list.find((w) => w.kCGWindowOwnerPID === pid && w.kCGWindowLayer === 0 && w.kCGWindowBounds.Height > 100);
      return win && win.kCGWindowBounds.Width + " x " + win.kCGWindowBounds.Height;
    });
    result = `window of ${size} after ${Math.round(Date.now() - started)} ms`;
    wait("a call to the stand-in agent", 20, () => $.NSFileManager.defaultManager.fileExistsAtPath(work + "/calls"));
  } finally {
    app.terminate; // The same request as Quit in the Dock.
  }
  return result;
}
JS
tries=0
while pgrep -qf "$app/Contents/MacOS/"; do
    tries=$((tries + 1))
    [ $tries -lt 50 ] || { echo "check.sh: the app did not quit within 10 seconds" >&2; exit 1; }
    sleep 0.2
done
echo "it quit when asked"
echo "stand-in agents were asked: $(sort -u "$work/calls" | tr '\n' ';')"
echo "printed by the app: $(cat "$work/output" 2>/dev/null)"
test -f "$work/data/graph.db"
