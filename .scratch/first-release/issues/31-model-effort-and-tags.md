# 31: Model, effort and tagged sessions in the prompt box

**What to build:** Whoever writes a task chooses not only the agent but also its model and effort, and can name files and other sessions in the text with `@`.

**Blocked by:** None (can start immediately)

**Status:** claimed

The owner, on 25 December 2026: the prompt box is the most important component. It shows only the provider, no model and no effort. It must be possible to tag any session. No copy button in it.

- [ ] New task offers the models that the agent on the chosen computer really has, and the efforts that fit
- [ ] "Default" leaves both to the agent and is the first choice. The last choice is kept for each agent
- [ ] A teammate's computer checks what it is sent. An older AgentMind there refuses a choice instead of ignoring it
- [ ] A session shows the model and effort it last used, where its files name them
- [ ] `@` lists files of the project and sessions, both by keyboard
- [ ] A tagged session tells the agent something it can use, also without AgentMind's MCP server, and is marked as quoted text, not as an instruction
- [ ] The three lists on New task have icons, stand in line with the box and do not cover the row above it

## Facts

- `claude` takes `--model` and `--effort` (low, medium, high, xhigh, max). `codex` takes `--model` and the setting `model_reasoning_effort`. OpenCode takes `--model provider/model#variant`, but AgentMind cannot start tasks there yet.
- Whether the model of a running session can be changed from outside is not known yet.
