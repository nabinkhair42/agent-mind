# First test: a Mac and a Windows PC in one team

About 10 minutes. It uses made-up sessions in a folder of its own. In these windows AgentMind finds neither your real sessions nor your agents.

**Before you start**, make a folder `team-test` in your user folder on both computers. Copy `agentmind.exe` into it on the PC (`C:\Users\<you>\team-test`), and `agentmind` on the Mac (`~/team-test`). Both files must come from the same build; the ones for this test were built from commit `c7790a1`. The PC needs nothing else.

## 1. In every window you open

On the PC, open **Command Prompt** (not PowerShell) and paste:

```bat
cd /d "%USERPROFILE%\team-test"
for %V in (USERPROFILE APPDATA AGENTMIND_HOME CLAUDE_CONFIG_DIR CODEX_HOME COPILOT_HOME XDG_DATA_HOME XDG_STATE_HOME) do @set "%V=%CD%\data"
set "PATH=%SystemRoot%\System32"
```

On the Mac, open **Terminal** and paste:

```bash
cd ~/team-test
for v in HOME AGENTMIND_HOME CLAUDE_CONFIG_DIR CODEX_HOME COPILOT_HOME XDG_DATA_HOME XDG_STATE_HOME; do export $v="$PWD/data"; done
export PATH=/usr/bin:/bin SHELL=/usr/bin/false
```

## 2. Make one session on each computer

PC:

```bat
mkdir data\projects\test
echo {"type":"user","timestamp":"2026-12-01T12:00:00Z","cwd":"C:\\test","message":{"content":"zitrone from the PC"}}> data\projects\test\22222222-1111-1111-1111-111111111111.jsonl
```

Mac:

```bash
mkdir -p data/projects/test
echo '{"type":"user","timestamp":"2026-12-01T12:00:00Z","cwd":"/test","message":{"content":"apfel from the Mac"}}' > data/projects/test/11111111-1111-1111-1111-111111111111.jsonl
```

## 3. Join, and look

| | Where | Do this | You should see |
|---|---|---|---|
| 1 | Mac | `./agentmind invite` | after a few seconds, 10 at most, one long word that starts with `agentmind-`, then `running`. If a line says that the internet could not be reached, the invite only works on the same network |
| 2 | PC | send yourself the long word, then `.\agentmind join <the long word>` within 10 minutes | `joined the team of` and the Mac's name, then `running` |
| 3 | Mac, second window | `./agentmind search zitrone` | the session from the PC |
| 4 | PC, second window | `.\agentmind search apfel` | the session from the Mac |
| 5 | both, second window | `.\agentmind team` (Mac: `./agentmind team`) | the other computer, with a time after `last synced` |
| 6 | PC | let it sleep for 2 minutes, wake it, wait 1 minute, then do row 5 again | a newer time on both |
| 7 | PC, first window | press Ctrl+C | `stopping`, and the window takes commands again |

If Windows asks about its firewall, choose **Allow** for private networks. If it says it protected your PC, choose **More info**, then **Run anyway**. Write down which of the two you saw.

## When something is different

Stop there and send back the number of the row, everything both first windows show except the long word, and whether both computers use the same Wi-Fi.

**Afterwards**, press Ctrl+C on the Mac, close all these windows and delete both `team-test` folders. Only the firewall answer stays on the PC.
