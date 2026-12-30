# AgentMind 0.8.9

Better groups and pins in the sidebar, videos in the Files tab, and hidden files.

**New**
- **Sidebar:** sessions that Claude's app or Codex began by itself now stand below the one that began them, and fold with it. Older Codex sessions join their group the next time AgentMind reads them.
- **Pins:** a pinned session stays in its own project, first in the list. A pinned project stands below "Pinned" at the top of the sidebar. Your pins stay as they are.
- **Wishes:** the box for a new wish stands below the list, stays at the bottom when the list is long, and is ready for the next one after each.
- **Files:** videos and sound files play right there, on the computer that has the file.
- **Files:** what git ignores is listed too, dimmed, on your own computers. Values in files with keys, such as `.env`, stay covered until you click the eye.
- **Toasts** show how much time they have left.
- **Control room:** `agentmind archive <session>` puts a finished session away.

**Fixed**
- Claude Code that closes in the middle of a turn no longer counts as stopped by you, so its queue goes on.
- `agentmind tell` says at once when an account is at its limit, and until when.
- A device that you removed from the team can join again on a bad network.

**Not tried by a person yet:** playing videos on Windows and Linux. Linux needs GStreamer, and Windows N needs the Media Feature Pack. [Everything else that was never tried](https://github.com/nabinkhair42/agent-mind/blob/main/docs/product.md) is marked on the product page.
