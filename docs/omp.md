# Reading Oh My Pi history

These are observations from the published `@oh-my-pi` **19.8.14** packages and two upstream test files. Package versions and journal versions vary independently. Check both when investigating format drift.

## Where to look

[Directory resolution](https://unpkg.com/@oh-my-pi/pi-utils@19.8.14/src/dirs.ts) normally puts file sessions in `~/.omp/agent/sessions`. A named profile, `PI_CONFIG_DIR`, `PI_CODING_AGENT_DIR` or an XDG migration can change that. The default profile under XDG uses `$XDG_DATA_HOME/omp/sessions`. Prefer a user-selected root over searching every profile.

[Project directories](https://unpkg.com/@oh-my-pi/pi-coding-agent@19.8.14/src/session/session-paths.ts) have encoded, hashed and legacy names. The [session manager](https://unpkg.com/@oh-my-pi/pi-coding-agent@19.8.14/src/session/session-manager.ts) usually writes `<project>/<timestamp>_<id>.jsonl`. A resumed file can have a custom name. A sibling directory named after the file stem can contain artifacts and child journals such as `<stem>/<agentId>.jsonl`. Recursing indiscriminately can mix parent and child workloads. OMP also exposes custom storage backends, so the filesystem alone cannot establish complete coverage.

## What the journal records

- A [title slot](https://unpkg.com/@oh-my-pi/pi-coding-agent@19.8.14/src/session/session-title-slot.ts) can precede the header. It is a padded 256-byte line including newline with `type: "title"`, `v: 1`, `title`, `updatedAt` and `pad`. Its modification time says little about tool activity.
- The [session header and entries](https://unpkg.com/@oh-my-pi/pi-coding-agent@19.8.14/src/session/session-entries.ts) use `type: "session"` with `id`, `timestamp`, `cwd` and optional `version` (absent in v1, current value 3). A v3 `type: "message"` entry has `id`, `parentId`, an ISO timestamp and nested `message`. Parent links form a tree. Off-branch entries, compactions and inherited fork history make file order different from the active transcript. A fork can identify the last copied entry with `inheritedThroughEntryId`. Forks can also copy earlier entries without that field, keeping each entry's `id` and `timestamp`. Adding journal totals across forks may count the same work twice.
- In [message types](https://unpkg.com/@oh-my-pi/pi-ai@19.8.14/src/types.ts), an assistant's `content` can contain several `{type: "toolCall", id, name, arguments}` blocks. A `role: "toolResult"` message points back via `toolCallId` and carries `toolName`, `content`, `isError` and optional `details`. Correlate by call ID within a session. A call without a result has unknown outcome.
- [Read](https://unpkg.com/@oh-my-pi/pi-coding-agent@19.8.14/src/tools/read.ts) takes `{path: "src/main.ts:1-20"}`. Selectors, internal URIs and URLs are valid. Older calls can supply `offset` and `limit` separately. Calls can also carry `i`, a free-text intent label that varies between otherwise identical requests. A repeated argument is evidence of another request, insufficient to prove identical content or wasted effort.
- [Bash](https://unpkg.com/@oh-my-pi/pi-coding-agent@19.8.14/src/tools/bash.ts) takes `{command: "npm test"}` with optional controls. Nonzero exits and timeouts can both set `isError`. Inspect `details.exitCode` and `details.timedOut` when available. The separate [bashExecution role](https://unpkg.com/@oh-my-pi/pi-coding-agent@19.8.14/src/session/transcript/messages.ts) records a user command directly.
- [Usage](https://unpkg.com/@oh-my-pi/pi-catalog@19.8.14/src/types.ts) under `message.usage` has uncached `input`, `output` (including reasoning), `cacheRead`, `cacheWrite` and `totalTokens`. Totals can include orchestration. Older journals can omit fields. Separate `type: "model_usage"` entries describe calls outside the conversation. Assistant totals alone cannot establish the full bill.
- [Persistence](https://unpkg.com/@oh-my-pi/pi-coding-agent@19.8.14/src/session/session-persistence.ts) may clip text or externalize media into blobs. Inline UTF-8 text size measures only the stored text. Never follow paths, fetch URIs, run commands or load sidecars based on trace contents.

## Integration choice for Observe

Prefer reading selected JSONL files directly. This preserves original lines, missing fields and historical evidence without touching a running agent. The maintenance cost is tracking format changes and reporting unsupported records.

Two alternatives merit revisiting if requirements change.

- The [loader](https://unpkg.com/@oh-my-pi/pi-coding-agent@19.8.14/src/session/session-loader.ts) offers `visitEntriesFromFile` and read-only transcript helpers. OMP understands migrations and active branches, but transcript helpers project a leaf and can collapse history. Its usage normalizer can fill missing counters with zeros. The [package](https://unpkg.com/@oh-my-pi/pi-coding-agent@19.8.14/package.json) declares Bun ≥1.4.4. Use the API for native replay fidelity if that dependency becomes worthwhile.
- [Extension events](https://unpkg.com/@oh-my-pi/pi-coding-agent@19.8.14/src/extensibility/extensions/types.ts) such as `tool_call`, `tool_result` and `message_end` can capture future activity live. They require installing code in an active harness and cannot recover earlier work by themselves.

## Independent reference counts

Both [upstream fixtures](https://github.com/can1357/oh-my-pi/tree/af39403e89fc21250eee47f11e692aab788a7b06/packages/coding-agent/test/fixtures) were checked against their Git blob IDs. Counts below come from a separate JSON walk over every line with no date or branch filter. They describe test data, independent of personal history or performance claims.

| Observation | before-compaction.jsonl | large-session.jsonl |
| --- | ---: | ---: |
| Git blob prefix | `769e16186865` | `6305ceb1326c` |
| Header | unversioned | v3 after title |
| Assistant messages | 484 | 453 |
| Tool calls / results | 454 / 448 | 391 / 373 |
| Successful repeated reads | 8 | 7 |
| Bash results with `isError` | 8 | 19 |
| Distinct commands failing at least twice | 1 | 0 |
| Results with at least 16 KiB inline text | 11 | 1 |
| Assistant input / output tokens | 3,689 / 187,895 | 1,049 / 83,156 |
| Assistant cache read / write tokens | 54,693,675 / 1,685,320 | 43,229,469 / 4,296,232 |
| Reported assistant `totalTokens` sum | 56,570,579 | absent |

For each file, match results by call ID, group successful reads by exact arguments and count occurrences after the first. Group errored bash calls by exact command. Sum UTF-8 byte lengths of text blocks within each result before testing the threshold. Sum only present usage fields. Keep the raw files outside the repository.
