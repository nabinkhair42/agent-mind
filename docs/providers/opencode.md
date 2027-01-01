# OpenCode

What OpenCode does that our code cannot tell you. [Working with the agents](../agents.md) has what holds for every provider.

"Tried" means macOS, the real 2.6.4 or 2.6.7, a made-up home and a stand-in model (December 2026). `crates/messaging/examples/real_opencode` tries it again, and what it said is in `crates/messaging/tests/real/opencode-2.6.7`.

## Its database

`~/.local/share/opencode/opencode.db`, a SQLite file. `XDG_DATA_HOME` moves it.

- **The same database holds login tokens**, in `account`, `credential` and `control_account`. AgentMind opens it read-only and never names those tables.
- Version 2 has its own tables and copies those of version 1 at its first start. AgentMind reads version 2 when its tables are there. Version 1 was checked against its source only.
- Version 1 can change a part without moving its session, so the reader looks at every part.
- The time of a message is when the agent began to write it. A command in it can run much later, so its commits are looked for until the tool finished.
- A message that changes twice in one millisecond, or while the clock is set back, can be missed until it changes again.
- Reading can leave `-shm` and `-wal` beside the database. OpenCode uses the same two.
- `parent_id` marks a sub-agent, and `fork_session_id` a copy. Nothing marks a session that another one began ([source](https://github.com/anomalyco/opencode/tree/c7a2d9181997), `session/sql.ts`, 30 December 2026).

## Its server

`~/.local/state/opencode/service.json` has the address and a password. `XDG_STATE_HOME` moves it. **The password must not reach a log, the graph or an error**, and goes only to an address on this computer.

- When no server runs, `opencode service start` starts one without a window, unless the person switched the service off. AgentMind does that only when a follow-up or a task goes out.
- `/api/permission/request` and `/api/form` answer for one folder only. Ask with the id of the session instead.
- `GET /api/event` repeats nothing after a lost connection. So open the stream first and read the messages after that. The text of a thought that began before is empty until it ends.
- OpenCode never closes a session. AgentMind shows one as open for a day after it last changed.
- **Without a connection it tries again**: ten times in a minute and a half when the model's server refuses, and up to an hour without a network ([source](https://github.com/anomalyco/opencode/blob/v2.6.7/packages/core/src/model-retry.ts)).
- After its server was killed, the next start goes on with the turn by itself, and a follow-up waits behind it (tried).
- **So when the server is gone in the middle of a turn, the session says so, and its queue waits for the person.** AgentMind goes by its own note that the turn ran and by the database, which has an `idle` for each turn that ended. It starts no server for that. "Continue" does, and then OpenCode finishes the old turn before it reads the word. When the server starts in another way and goes on with the turn, the note goes away.
- The server answers a stop before it has read the body, and closes the connection. Two of ten answers were lost that way. So send a request as one piece.

## Follow-ups, stops and questions

- `delivery` is `queue`, or `steer` for "Send now". **The default is `steer`.**
- A known message id is answered with the old message, so a lost answer can be tried again and arrives once. Changed words need a new id. Ids are shared by all sessions, so they are random and not numbered. A 409 means that another session used it.
- A turn has no name. AgentMind names it by the `idle` message before it, and looks right before a stop whether that is still the last one. `resume=true` would go on with what waits.
- A `reject` without a message ends the turn, so AgentMind sends one. What a sub-agent asks cannot be answered here.
- `always` is [a saved rule for the project](https://opencode.ai/docs/permissions/), so "for this session" is not offered. There is no request for a plan.
- Commands in the background come from `GET /api/experimental/job`, only those that run. The card asks for a session that works, that had one, or whose `time.updated` is new, so a session that rests costs no request. That each turn moves `time.updated` is from its database, not from a promise.
- A `/command` has a request of its own, without a message id. When its answer is lost, it may have arrived, and is not sent again.

## Tasks, models and modes

- A folder that the server has not opened yet lists no models for half a second. AgentMind asks until the lists stay the same.
- An unknown model is taken without a word, so AgentMind looks first.
- `POST /api/session/<id>/model` counts from the next step of the running turn, and stays after a restart. The provider, the model and the variant belong together: two integrations can sell the same model, so AgentMind keeps `provider/model`.
- [Its agents are its modes](https://opencode.ai/docs/agents/), such as Build and Plan, also the person's own. It has no mode without checks: the person's rules decide.
- Pictures go as `files` with a `data:` address, up to 20 MB.

## Forks

`POST /api/session/<id>/fork`, with `before` to cut. That message is left out too. The copy gets a note, `<fork-notice>`. With `queue` a first message would wait until the model answered that note alone, so AgentMind sends it with `steer`.

## Accounts

OpenCode saves [several logins](https://opencode.ai/docs/cli/providers/) for each integration, but activates one for the whole server. So it has one account at a time here. `/connect` or `opencode auth switch` changes it for all sessions (read, not run). Whose logins it has comes from `GET /api/integration`, or without the server from `opencode auth list --format json --standalone`, which starts none that stays. **Never call `GET /api/credential`**: it returns the secrets.

- The first of `connections` is the one that works.
- **Its `label` mostly names nobody** ([source](https://github.com/anomalyco/opencode/blob/v2.6.7/packages/core/src/integration.ts)): a key without a name is called like its service ("Mistral", then "Mistral 2"), and one from version 1 "API key" or "OAuth".
- **An account of OpenCode itself is called like its workspace**, and a new workspace is called ["Default"](https://github.com/anomalyco/opencode/blob/v1.4.0/packages/console/function/src/auth.ts#L215). OpenCode keeps the address beside the token and says it nowhere else, so AgentMind says only that somebody is signed in.
- A provider with its key in `opencode.json` is not in the list (tried).

## Tokens

- `input` is without the cache and `output` without the reasoning. `cost` is OpenCode's own number and counts. A 0 beside tokens counts as not said.
- A fork copies messages under new ids but with their times, which are the key.
- Its provider `claude-agent` runs Claude Code, whose transcript has the same numbers, so it is left out.
- The window size comes from the server, for an open session only.

## Skills

- OpenCode loads a skill with its own tool when the model decides, so a skill that it reads goes with the [note](README.md#skills) "Use it", not as a `/command`.
