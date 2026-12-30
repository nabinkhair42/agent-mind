# Tokens

How AgentMind counts, for whoever touches `crates/graph/src/usage.rs` and the pages Usage and Context. What each provider writes down, and what would be counted twice, is on [its page](providers/README.md).

Everything comes from public source and was tested with made-up rows. Sources, read on 25 December 2026: [Codex, protocol](https://github.com/openai/codex/blob/f8cc658d4616a071489aa0d2d67a04b57cb20412/codex-rs/protocol/src/protocol.rs), [Codex, session state](https://github.com/openai/codex/blob/f8cc658d4616a071489aa0d2d67a04b57cb20412/codex-rs/core/src/state/session.rs), [OpenCode](https://github.com/anomalyco/opencode/blob/990ce89a6a615c017e76714a9612e4e5ae9bcf53/packages/core/src/session/usage.ts), [Copilot SDK](https://github.com/github/copilot-sdk/tree/51b960e490c19e8b593c9fc28f1276922f4a0407), and the readers [ccusage](https://github.com/ccusage/ccusage/tree/1e2ec0285d5f380c8960a9f03b8e8480e15494e8), [CodeBurn](https://github.com/getagentseal/codeburn/tree/2dac5e8a1f37cf90dcdb1bdacf9441045bc7b03b), [tokscale](https://github.com/junhoyeo/tokscale/tree/7edbf6f87e4290c82f4d1fc0bde7a54b388459cf) and [T3 Code](https://github.com/pingdotgg/t3code/tree/31e4649d991c8a4a2c5b0c465b935e95407c6de0).

## Counting

- **Nothing is estimated.** An agent that writes down no tokens shows none, never zero.
- "New input" never includes the cache. "Output" always includes the thinking.
- **An answer counts once**, however often it is read, resumed or forked. So the key of a row is an id that a copy of the answer has too.

## On another device

- A session tells its sums by the hour for the last 26 hours, and by the day before that, with the name of its account when its agent has several there. The other device counts them under that name.
- A deleted session keeps its tokens on every device, as where it was deleted (decision 0021). What a device threw away before 0.9.0 does not come back. A Codex helper that an older AgentMind took for a session is moved to its lead once, and the other device can then count its tokens twice.

## Cost

- The table `usage/price.rs` has the public API prices of Anthropic and OpenAI, with its date. The cost is worked out when somebody asks. A model that is not in the table has no price, and a total says how many tokens it leaves out.
- Where the agent writes its own cost, that number counts: OpenCode, Cline and version 1 of Grok Build.
- Some models cost more after a long prompt: Haiku 5.5 from 100,000 tokens, GPT from 272,000. Copilot's sums do not say how long each prompt was, so a sum beyond that has no price.
- Claude Code says apart what stays in the cache for an hour, and which answers came in the fast mode. Both cost more.
- Left out: Gemini, whose prices change on 1 January 2027, the search fee, the surcharge for `inference_geo`, and OpenAI's priority tier.

## What is left of a subscription

Only Claude Code and Codex tell it. AgentMind reads no login and asks no server. Without several accounts it hears the numbers with the answers, so use on another device shows only after the next answer here.

## The context window

- What stands in it is what the last answer read and wrote. Sub-agents have a window of their own.
- After a compaction Claude Code shows nothing until the next answer.
- No agent writes down at which point it will compact.
- **The tab Context shares a true total among its parts** (`usage/context.rs`). What an answer read beyond the one before it goes to the texts in between, by their length. So the parts always add up.
- What the first answer read beyond the known texts is the system prompt and the tools. No agent writes both down in full.
- When a later answer read far more than the texts explain, the rest goes to "Notices". When it read less, thoughts go first, because agents leave out those of earlier turns.
