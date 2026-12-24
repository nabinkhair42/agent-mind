# 19: Read compressed Codex transcripts

**What to build:** Codex sessions stay in the graph after Codex compresses their files, and a new installation reads them.

**Blocked by:** None (can start immediately)

**Status:** resolved

- [x] `rollout-*.jsonl.zst` is read, with a limit on its unpacked size
- [x] A session is not stored twice, and not lost, when its file is compressed or unpacked again
- [x] A compressed file that did not change is not unpacked again
