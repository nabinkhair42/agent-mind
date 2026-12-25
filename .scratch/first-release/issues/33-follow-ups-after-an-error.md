# 33: Follow-ups that an agent accepts and never answers

**What to build:** A follow-up is never shown as sent while it lies unread, and one failure never uses up the others.

**Blocked by:** `prompt-engine`, which changes the same queue

**Status:** built in the engine (branch `follow-up-errors`), the window is not

- [x] **Copilot in VS Code:** after any error in a session, VS Code accepts a follow-up but does not start it until a person retries there. AgentMind says so, or lets VS Code go on first
- [x] **Codex:** AgentMind hands over the next follow-up only when the one before is done, so a used-up limit takes one and not all
- [x] **Copilot in VS Code:** a follow-up keeps the custom agent that the person picked. Today it names none, and VS Code then clears it. `send` in `crates/messaging/src/vscode.rs` already reads the chat first, so it can pass the agent on
- [x] Each has a test with a stand-in agent

## Facts

Read in the source of the installed versions on 25 December 2026, not seen in a running agent. Links are in [the research](../research-credit-kiro-antigravity.md), under Copilot and Codex.

The model is safe: VS Code changes it only when a message names one, and AgentMind's follow-ups name none. So leave the model out there.
