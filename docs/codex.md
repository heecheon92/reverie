# Reading Codex history

`reverie reflect --harness codex` reads the session files that OpenAI's Codex CLI saves on disk, which Codex calls rollouts. This page says which records Reverie reads, where each shape comes from and how far to trust the result. [Observe reference](observe.md) defines the numbers themselves.

Three things limit everything below.

- **The format is internal.** Codex is open source, so the shapes can be read from its code, but the files are Codex's own storage and not a published interface. They change between versions, and Codex rewrites old files when it upgrades them.
- **The source was read at one commit.** Statements marked *Source* come from commit `cfbdbdc` of 28 December 2026. Older and newer versions can write other shapes.
- **Real sessions were checked once, on one machine.** Statements marked *Real sessions* come from files written by Codex 0.4x to 0.180, read for record types, field names and counters only. A separate script recounted the same files and matched Reverie for main and subagent requests, context percentiles, tokens, compactions, command errors and large outputs, over all dates and over a 60-day window. Other setups can contain records that this history did not, so inspect `diagnostics` and a few referenced lines of a first report.

## Sources

All Source links point to `codex-rs` in [openai/codex](https://github.com/openai/codex/tree/cfbdbdc/codex-rs) at that commit.

| Short name | File | Used for |
| --- | --- | --- |
| Protocol | [`protocol/src/protocol.rs`](https://github.com/openai/codex/blob/cfbdbdc/codex-rs/protocol/src/protocol.rs) | The header `SessionMeta`, `SessionSource` and `SubAgentSource`, the counters in `TokenUsage`, `TokenUsageRecord`, `TokenUsageInfo` |
| Items | [`protocol/src/items.rs`](https://github.com/openai/codex/blob/cfbdbdc/codex-rs/protocol/src/items.rs) | The item types `CommandExecution`, `FileChange` and `McpToolCall` |
| Home | [`core/src/config/mod.rs`](https://github.com/openai/codex/blob/cfbdbdc/codex-rs/core/src/config/mod.rs) | `CODEX_HOME` and its default, `~/.codex` |
| Layout | [`rollout/src/lib.rs`](https://github.com/openai/codex/blob/cfbdbdc/codex-rs/rollout/src/lib.rs), [`rollout/src/recorder.rs`](https://github.com/openai/codex/blob/cfbdbdc/codex-rs/rollout/src/recorder.rs), [`rollout/src/rollout_file_name.rs`](https://github.com/openai/codex/blob/cfbdbdc/codex-rs/rollout/src/rollout_file_name.rs) | The `sessions` and `archived_sessions` folders, folders by date, file names |
| Compression | [`rollout/src/compression.rs`](https://github.com/openai/codex/blob/cfbdbdc/codex-rs/rollout/src/compression.rs) | The `.zst` suffix, the age at which a file is compressed, the zstd library |
| Saved items | [`rollout/src/policy.rs`](https://github.com/openai/codex/blob/cfbdbdc/codex-rs/rollout/src/policy.rs) | Which records are written to a file, a copied header among them |
| Session | [`core/src/session/mod.rs`](https://github.com/openai/codex/blob/cfbdbdc/codex-rs/core/src/session/mod.rs), [`core/src/compact.rs`](https://github.com/openai/codex/blob/cfbdbdc/codex-rs/core/src/compact.rs) | Writing a usage record per response, Codex's own estimate after compaction, `compaction_response_id` |
| Inherited history | [`thread-store/src/live_thread.rs`](https://github.com/openai/codex/blob/cfbdbdc/codex-rs/thread-store/src/live_thread.rs) | How a new subagent's file gets `subagent_history_start_ordinal` |
| Upgrade | [`thread-store/src/local/rollout_migration.rs`](https://github.com/openai/codex/blob/cfbdbdc/codex-rs/thread-store/src/local/rollout_migration.rs) and the [`rollout_migration`](https://github.com/openai/codex/tree/cfbdbdc/codex-rs/thread-store/src/local/rollout_migration) folder | How files of an older format are rewritten |
| Tool results | [`core/src/tools/context.rs`](https://github.com/openai/codex/blob/cfbdbdc/codex-rs/core/src/tools/context.rs), [`core/src/tools/mod.rs`](https://github.com/openai/codex/blob/cfbdbdc/codex-rs/core/src/tools/mod.rs) | The text above a command's output |
| Real sessions | Files of one machine, read for record types, field names and counters only | The order of records, older shapes, copies with new dates, everything not listed above |

The checkout used was partial. It held the `protocol`, `rollout`, `thread-store`, `state` and `core` crates. The type that lists every record of a line is defined outside them, so the record names in the next table come from the real sessions and from how these crates use them.

## Where sessions live

*Source.* Codex's home is `$CODEX_HOME`, or `~/.codex` without it. Sessions are in `sessions/YYYY/MM/DD/rollout-<time>-<id>.jsonl`. Archived sessions are in `archived_sessions`.

*Source.* Codex compresses a file it has not modified for seven days to `<name>.jsonl.zst` and removes the plain file. Most of a long history is therefore compressed. Reverie reads both forms. While Codex compresses a file both exist, and Reverie reads the plain one.

Without `--sessions`, Reverie reads `$CODEX_HOME` when that variable is set and not empty, and `~/.codex` otherwise. `--sessions` accepts three things.

| You give | Reverie reads |
| --- | --- |
| The home | `sessions` and `archived_sessions` in it |
| Any folder inside it, such as a month | Session files in that folder and up to three levels below |
| One `.jsonl` or `.jsonl.zst` file | That file, even if it is a subagent's |

Only files whose name starts with `rollout-` are read. Symbolic links are skipped. Files are read in path order, so archived sessions come first.

`--exclude` takes an exact path relative to the chosen root, with forward slashes. It can name a file, including a subagent's, or a folder at any depth above one, such as `sessions/2026/11`. For a single file, use its name. Every exclusion must match something. Excluded files are not opened, so a subagent of an excluded session counts as unattached.

In a `.jsonl.zst` file, a line reference in a finding is a line of the decompressed text. To look at one, decompress the file first, for example with `zstd -dc`.

Whether and when Codex deletes old sessions was not examined.

## Records Reverie reads

*Real sessions.* Each line is one JSON object with `timestamp`, `type` and `payload`, and in newer versions `ordinal`, the number of the record in its file. Line 1 is the header, `session_meta`. Reverie reads these records and skips the rest.

| Record | Fields read from `payload` | Source |
| --- | --- | --- |
| `session_meta` | `id`, `session_id`, `parent_thread_id`, `source`, `forked_from_id`, `model_provider`, `cwd`, `subagent_history_start_ordinal` | Protocol |
| `turn_context` | `model`, `cwd` | Protocol |
| `event_msg` with `type: "token_count"` | `info.last_token_usage`, `info.total_token_usage` | Protocol |
| `token_usage_record` | `response_id`, `model`, `usage` | Protocol, Session |
| `compacted` | `compaction_response_id`, `window_id` | Session, Real sessions |
| `response_item` with `type` `function_call`, `custom_tool_call`, `local_shell_call` or `tool_search_call` | `call_id`, `name`, `arguments` | Real sessions |
| `response_item` with `type` `function_call_output`, `custom_tool_call_output` or `tool_search_output` | `call_id`, `output` | Real sessions |
| `response_item` with `type: "message"` and `role: "user"` | Nothing. It counts as activity | Real sessions |
| `event_msg` with `type` `task_started` or `turn_aborted` | Nothing. It ends a response | Real sessions |
| `event_msg` with `type: "raw_response_completed"` | `guardian.model`, `response_id`, `token_usage` | Protocol, Saved items |
| `event_msg` with `type: "item_completed"` | `item.type`, `item.id`, `item.source` | Items, Real sessions |

A usage object holds `input_tokens`, `cached_input_tokens`, `cache_write_input_tokens`, `output_tokens` and `total_tokens`. `timestamp` is an ISO date with a time zone.

A file is accepted when its first line is a `session_meta` record. Anything else is rejected. The OMP and Claude Code readers reject Codex files, so a wrong `--harness` shows as `rejectedFiles`, not as wrong numbers.

## How Reverie interprets them

### Requests

Codex records usage in two ways, and Reverie reads both.

- **`token_count` events.** Every version writes them. `last_token_usage` is the usage of the latest response and `total_token_usage` the running total of the session. Codex repeats the event without new usage, for example to update rate limits, sometimes with `info: null`. A request is an event whose total differs from the one before it and whose last usage has input tokens.
- **Codex's own estimates are not requests.** *Source.* After a compaction Codex recomputes the size of its context and writes the estimate into the same event, with `total_tokens` set and zero input tokens. Reverie skips every event without input tokens.
- **`token_usage_record`.** *Source.* Newer versions also write one record per completed response, with its `response_id` and sometimes its `model`. *Real sessions.* The matching `token_count` event follows it. Reverie counts the record and skips the event that repeats the same counters.
- **Responses that were cut short.** *Source.* Codex adds their usage to the running total and leaves the last usage as it was. When the total grows and the last usage stays the same, Reverie takes the usage from the growth of the total.
- **One response is one request.** The tool calls of a response are written before its usage. Reverie gathers them into one request and dates it by its first line, which is the first call or, without calls, the usage itself. A new turn or an aborted turn ends the gathering, so calls whose usage never arrived belong to no request.
- **Counters.** *Source.* Codex's `input_tokens` includes `cached_input_tokens`: Codex itself computes uncached input as the difference. *Real sessions.* `total_tokens` is input plus output. Reverie converts the counters to its own definitions. Cache read is `cached_input_tokens`, cache write is `cache_write_input_tokens`, and uncached input is `input_tokens` minus both. If that subtraction would go below zero, uncached input is unavailable. Cache writes were always zero in the real sessions, and Codex's own calculation subtracts only the cached tokens, so that `input_tokens` includes cache writes is an assumption not yet checked against a nonzero value.
- **Context** is `input_tokens`, which is the same sum as for the other harnesses. `totalTokens` is the recorded `total_tokens`. `reasoning_output_tokens` is not read on its own.
- **Cost.** Codex records none. Recorded cost is unavailable, and there is no [session cost](observe.md#session-cost). Reverie does not estimate prices.
- **The model** is `model` of the usage record when it has one, and otherwise `model` of the last `turn_context` before the request. The provider is `model_provider` of the header. Reports show `provider/model`.
- **Forked sessions.** A main session forked from another one names the original in `forked_from_id` and `history_base` and copies nothing, so nothing is skipped. The report counts such files under `diagnostics.parentSessions`.

### Side requests and subagents

*Source.* Codex keeps every subagent as an ordinary session file. The header says what it is: `source` is `{"subagent": ...}`, and `parent_thread_id` names the session that started it. Older versions named the parent only in `source.subagent.thread_spawn.parent_thread_id`. Reverie reads both.

`source.subagent` can also name a task that Codex started itself. Reverie counts every request in such a file as a side request of its session.

| `source` in the header | Purpose in the report |
| --- | --- |
| `{"subagent": {"thread_spawn": {...}}}` | None. It is a subagent, reported under [subagents](observe.md#subagents) |
| `{"subagent": "review"}` | `review` |
| `{"subagent": "compact"}` | `compaction` |
| `{"subagent": "memory_consolidation"}` or `{"internal": "memory_consolidation"}` | `memory` |
| `{"subagent": {"other": "guardian"}}` or `{"internal": "guardian"}` | `guardian` |
| Any other name | `other`, which keeps unexpected text out of reports |

Requests in these task files also enter the summary's reported tokens and auxiliary calls. Requests of subagents do not.

*Source.* Codex also writes the usage of a safety check into the file of the session it served, as a `raw_response_completed` event with a `guardian` field. Reverie counts it as a side request with the purpose `guardian`. If the check has a file of its own too, its `response_id` keeps it from counting twice. The real sessions had no such event.

- **Finding subagents.** With a directory, Reverie reads only main sessions as sessions. It then opens the first line of every file in the whole home, because a subagent can start on a later day than its session or be archived apart from it. Outside a home it stays within the folder you chose, or looks only beside the file you chose.
- **Attaching them.** A subagent belongs to the main session at the end of its chain of parents. If a subagent in between was deleted, Reverie uses `session_id` of the header, which names the session at the top.
- **Sessions that are gone.** A subagent whose session no longer exists, or was excluded, has nothing to be counted under. Its requests are left out, and the file is counted in `subagentScan.unattachedFiles`. With `--last`, only files modified since the day before the window are counted there. A subagent of a session in the same home that you did not select is left out without a count.
- **One file.** A subagent's file given to `--sessions` is read as a session of its own.

### Copied history

A subagent that Codex forks from a conversation starts with a copy of that conversation. Counting the copy would count the parent's requests twice.

- **New files mark the copy.** *Source.* Codex writes `subagent_history_start_ordinal` into the header. Records with a lower `ordinal` are inherited. *Real sessions.* The copy includes the parent's `session_meta`, and its lines carry new timestamps.
- **Upgraded files use the same field differently.** *Source.* When Codex upgrades a subagent's file from the older format, it numbers the records it keeps, sets the field to the number after the last one and drops every header but the first. The field then covers the subagent's own work as well as the copy.
- **How Reverie tells them apart.** *Inference.* Reverie trusts the field only if a copied `session_meta` appears among the records it covers. This follows from the two points above but is not a rule Codex states, and it rests on real files for what a new copy contains. It then skips those lines.
- **Copies without a usable marker.** A usage record is identified by its `response_id` and a tool result by its `call_id`. A copied `token_count` event has no ID, but it repeats the exact running total and last usage of the original. Reverie makes this comparison only for a file with `forked_from_id`, and only within one session and its subagents, because two unrelated sessions can reach the same counts by chance. It compares with the whole family and not just the direct parent: upgrading can remove the original from the parent's file, and then only other forks still hold it. A record already counted is skipped and reported as copied. Main sessions are read first and subagents from oldest to newest, so the original keeps the request.
- **Copies carry new dates.** A copy of an old request can fall inside a `--last` window that the original is outside of. Reverie therefore remembers the identities of records outside the window too.

Simpler rules failed on the real sessions. Trusting the field alone lost most subagent requests, because upgraded files cover everything with it. Ignoring copies counted them twice, and comparing with the direct parent alone missed some.

### Compactions

A `compacted` record counts as one compaction. It is identified by its `window_id`, or by its `compaction_response_id` without one.

*Source.* In newer versions the request that wrote the summary has a usage record, and the `compacted` record names it in `compaction_response_id`. *Real sessions.* That request appears only as a usage record, with no `token_count` event. When the latest usage record before a compaction has that ID, Reverie counts it as a side request with the purpose `compaction` and not as a main request.

Versions without usage records leave no usage for these requests, so their compaction requests are missing. A compaction in a subagent's file is not counted, as for the other harnesses. Under `--group-by model`, a compaction counts under the model of the last request before it in the same file. In newer versions that is the request that wrote the summary, which the source says uses the model selected at the start of the turn.

### Tools

Codex has no tool for reading files. The model reads with shell commands, so Reverie reports no repeated reads for Codex. The text report says so.

The shell tools are `exec_command`, `write_stdin`, `shell_command` and `shell`. A result does not name its tool, so Reverie takes the name from the call with the same `call_id` in the same file. A result whose call is missing is not classified.

- **Exit codes.** Codex has no field for the outcome. Reverie reads it from the result text. *Source.* The text has a short header, then `Output:`, then the output. The header holds `Process exited with code N` or `Exit code: N`. *Real sessions.* Some versions wrap the result in JSON with `metadata.exit_code` and `output`. Code 0 is a success and any other code an error.
- **Timeouts.** *Source.* Output that starts with `command timed out after` marks a timeout, whatever the exit code.
- **Background commands.** `Process running with session ID N` means the command continues. That result counts as a success. A later `write_stdin` call for the same session reports how it ended, and Reverie matches it to the original command, so a failure is grouped with other failures of that command.
- **Unknown outcomes.** A result without a code was blocked by a hook, failed to start or was aborted. It counts as an unknown outcome and not as an error.
- **Recurring errors** compare the command (`cmd` or `command`) and its folder. The folder is `workdir` of the call, or else the `cwd` of the last `turn_context`.
- **Other tools** record no outcome. They are never counted as errors.
- **Output size** is the UTF-8 length of a result's text, for any tool. For a shell tool that text includes the header, or the whole JSON wrapper. Images are left out.
- **Actions inside a script.** Newer versions work mostly through a script tool, `exec`. A script can run commands, change files and call MCP tools. These appear as `item_completed` events of type `CommandExecution`, `FileChange` or `McpToolCall`, whose ID is not the ID of a call. Their results go to the script and not to the model, so Reverie keeps them out of the summary and the findings above and reports them as [actions inside scripts](observe.md#actions-inside-scripts). Commands the user ran are not counted. The result of the script itself counts like any other.
- **Missing commands.** Reverie looks for the shell's own `command not found` message in the output of every shell tool, whatever the exit code, and inside a script in `aggregated_output` of a `CommandExecution`. For a result wrapped in JSON it looks in `output`. A command that is still running when its first output arrives counts as succeeded there, because its exit code comes later. [Missing commands](observe.md#missing-commands) defines the finding.
- **Outcomes inside a script.** One record holds the action and its result, so a piece of evidence has the same line for both. For a `CommandExecution` the outcome is `exit_code`: 0 is a success and any other code an error. A `status` of `declined`, or no code, is an unknown outcome. No timeouts are recorded there. Commands are compared by `command` and `cwd` of the item.
- **Which script.** An action belongs to the last `exec` call before it. A `wait` call starts no new script. A command still running when the next script starts can therefore land under the next one, which can make one script's failures look like two.
- **Lower bounds.** Not every version records these events, so the counts of actions, commands and errors are lower bounds.

## Missing or uncertain

- Checked against real sessions on one machine only. Nonzero cache writes, and task files other than those that occurred there, rest on the source and on invented sessions.
- The rule that separates a new copy from an upgraded file is an [inference](#copied-history). If a future version copies history without the parent's header, the copy is still recognized by its running totals, as long as the parent's file is read.
- A copy is recognized by its totals only when the original is in the same report. If you choose a single subagent's file that Codex upgraded, its copied requests count as its own.
- Two forks in one family that each make a request with the same counters at the same running total count as one.
- *Source.* When Codex upgrades a subagent's file that contains a compaction, it keeps only the part from the newest compaction on. Earlier requests of that subagent are then no longer in the file.
- Codex records no cost, so requests can be compared by context and tokens only.
- Compaction requests are missing for versions without usage records. Other background requests that Codex makes without a session file of their own are not visible.
- Repeated reads are not reported. Commands inside scripts are reported only for versions that record them, and only as outcomes: neither their output size nor a timeout is known.
- `local_shell_call`, the shell call of the oldest versions, is not classified as a shell command. Its results count for output size only.
- The text of a command result comes from the English strings in the source. If they change, those results become unknown outcomes.
- An unknown record type is skipped without a count, so a renamed record lowers the numbers silently.
- Sessions that Codex or the user deleted leave no sign, except for subagents counted as unattached.
- [First edit](observe.md#first-edit), what subagents did before their first edit, is not reported. Codex often edits inside scripts, and those edits are not recognized yet.
- [`reverie exposure`](exposure.md) does not read Codex sessions. Its replay would need the rules by which Codex rebuilds context after a compaction. They were not read from the source for this adapter.
