# Reading Claude Code history

`reverie reflect --harness claude-code` reads the transcripts Claude Code saves on disk. This page says which records Reverie reads, where each shape comes from and how far to trust the result. [Observe reference](observe.md) defines the numbers themselves.

Three things limit everything below.

- **The format is internal.** Claude Code's documentation says the entry format "is internal to Claude Code and changes between versions, so scripts that parse these files directly can break on any release". Reverie parses them directly anyway, because nothing else covers past sessions.
- **The shapes come from one old version.** Most were read from the published npm package `@anthropic-ai/claude-code` **2.1.100**, the newest checked release that ships readable JavaScript. Newer releases are compiled. In 2.1.358 only some record names could be seen in the program itself. Shapes newer than 2.1.100 come from the field names of real transcripts.
- **Real sessions were checked once, on one machine.** In January 2027 the numbers were compared with a separate script over the owner's sessions, written by versions up to 2.1.358. Requests, context sizes, output tokens and compactions matched. The check also found two mistakes, in [calls inside a script](#tools) and [responses with several calls](#requests), which are now fixed. Other setups can contain records that this history did not, so inspect `diagnostics` and a few referenced lines of a first report.

## Sources

| Short name | Source | Used for |
| --- | --- | --- |
| Docs | [Where transcripts are stored](https://code.claude.com/docs/en/sessions#where-transcripts-are-stored) | Location, one file per session, the warning about the format |
| Cost guide | [Track cost and usage](https://code.claude.com/docs/en/agent-sdk/cost-tracking) | Lines of one response share a `message.id` and the same usage. Count each ID once |
| Usage guide | [Track your costs](https://code.claude.com/docs/en/costs#track-your-costs) | What the cost of a session means and when it starts over |
| Maintainer reply | [anthropics/claude-code#87303](https://github.com/anthropics/claude-code/issues/87303) | The transcript is that same message stream, and the repeated usage is intended |
| ccusage | [ccusage's Claude reader](https://github.com/ccusage/ccusage/blob/main/rust/adapters/claude/src/README.md) | Copies between files, branches, gateways that reuse message IDs, zeroed copies after compaction, advisor usage |
| Package | [`cli.js` in 2.1.100](https://unpkg.com/@anthropic-ai/claude-code@2.1.100/cli.js) | Subagent paths, compaction and branch records, tool result texts |
| Real sessions | The owner's transcripts, read for record types, field names and counters only | Calls inside a script, responses with several calls, session cost totals |

ccusage is an independent project, not a specification. Its notes describe files its authors saw.

## Where sessions live

The Docs give `~/.claude/projects/<project>/<session-id>.jsonl`, moved by `CLAUDE_CONFIG_DIR`. Without `--sessions`, Reverie reads `$CLAUDE_CONFIG_DIR/projects` when that variable is set and not empty, and `~/.claude/projects` otherwise. It treats the variable as one path.

`--sessions` accepts the projects directory, one project directory or one `.jsonl` file. File selection and `--exclude` work as for OMP, described under [what enters a report](observe.md#what-enters-a-report).

In the Package, a subagent's transcript is `<project>/<session-id>/subagents/agent-<id>.jsonl`, and a workflow can add a folder inside `subagents`. Reverie reads every `agent-*.jsonl` at any depth below `subagents` and nothing else in the session's directory. It skips symbolic links. In the real sessions each one pointed to a transcript of another session under the same root, which is read there.

The Docs state a default retention of 30 days. Claude Code deletes older transcripts, so a long window can show less than what happened.

## Records Reverie reads

Each line is one JSON object with a `type`. Reverie reads four kinds and skips the rest, such as file snapshots.

| Record | Fields read | Source |
| --- | --- | --- |
| `type: "assistant"` | `timestamp`, `uuid`, `requestId`, `cwd`, `isSidechain`, `isVirtual`, `sessionId`, `forkedFrom.sessionId`, `costUSD`, and in `message`: `id`, `model`, `usage`, `content` blocks of type `tool_use` with `id`, `name`, `input` | Cost guide, Maintainer reply, ccusage, Package, Real sessions |
| `type: "user"` | `timestamp`, `uuid`, `isVirtual`, `sessionId`, `forkedFrom.sessionId`, `toolUseResult.type`, `toolUseResult.stdout` and `toolUseResult.stderr` (inside scripts only), and `message.content` blocks of type `tool_result` with `tool_use_id`, `is_error`, `content` | Package |
| `type: "system"` with `subtype: "compact_boundary"` | `timestamp`, `uuid`, `sessionId`, `forkedFrom.sessionId` | Package |
| `type: "cost-state"` | `startTime`, `totalCostUSD`, `modelUsage.<model>.costUSD`, `hasUnknownModelCost` | Real sessions |

`message.usage` holds `input_tokens`, `output_tokens`, `cache_read_input_tokens` and `cache_creation_input_tokens`, and can list the single calls behind them in `iterations`. `timestamp` is an ISO date with a time zone.

A file is accepted when its first nonblank line is a JSON object with a `type`. A file with a `type: "session"` line is an OMP journal and one with a `type: "session_meta"` line is a [Codex session](codex.md#records-reverie-reads). Both are rejected. The OMP and Codex readers reject Claude Code files in the same way, so a wrong `--harness` shows as `rejectedFiles`, not as wrong numbers.

## How Reverie interprets them

### Requests

- **One response is one request.** Claude Code writes one line per content block of a response. The lines share `message.id` and `requestId`, and each repeats the usage. Reverie merges them, keeps the largest value of each counter, and gives the request the time of its first line. Lines without a `requestId` are merged only when `message.id` and the input and cache counters all match, because some gateways give every response the same message ID. A line without `message.id` counts on its own.
- **Line references stay exact.** A finding points to the physical line of the tool call itself, which can be a later line of the response than the one that dates the request.
- **Context** is `input_tokens` plus `cache_read_input_tokens` plus `cache_creation_input_tokens`. A response that consults the advisor takes several calls, and these counters add them up. Its context is that of its largest call of type `message` in `usage.iterations`, while token totals keep the sum. Claude Code records no total, so `totalTokens` is unavailable.
- **Cost** is `costUSD` when a line has it. Current versions do not write it and older ones did, so cost is usually unavailable. Reverie does not estimate prices. The cost of whole sessions is [recorded separately](#session-cost).
- **Skipped responses.** A message whose model is `<synthetic>` is a notice from Claude Code itself, such as an API error. A response whose `input_tokens` is zero and whose other counters are zero or absent is a copy: according to ccusage, version 2.1.321 copies the last response into the continued transcript after automatic compaction, with its counters set to zero.
- **The model** is `message.model`. Claude Code records no provider.

### Session cost

Current versions save a running total in `cost-state` records, for example at a compaction or when a session closes. The report shows their sum as [session cost](observe.md#session-cost).

- **What the amount means.** The Usage guide says Claude Code computes it from token counts at list price, or at the rates an organization has configured. It is an estimate and not a bill. It includes subagents and background requests. In the real sessions it listed models and cache tokens that appear in no transcript.
- **Totals that continue each other.** Totals with the same `startTime` belong to one count. Reverie sorts them by amount and takes what each one added to the one before, so a total saved several times counts once. A fork can continue the count of its original. Before 2.1.211, `/clear` did the same, according to the Usage guide. Each file then gets only what was added in it.
- **Starting over.** A new `startTime` starts at zero, so a session can have several counts. Reverie adds them.
- **Dates.** The records have no date. Reverie uses the last dated user, assistant or compaction entry before them. An amount belongs to the moment it was saved, so a week can include spending from shortly before it, and a long stretch without a save lands in one piece.
- **What is missing.** Spending after the last save, such as in a running or crashed session, is not included. Neither is anything from versions that saved no totals. If the original of a fork is not selected or no longer exists, the fork's first total includes the original's spending. Two forks that continue one count side by side are counted too low.
- **Unknown prices.** `hasUnknownModelCost` marks a total as possibly wrong. The amount still counts, and `diagnostics.unpricedSessions` gives the number of such sessions.

### Copies across files

A response can appear in more than one file. Reverie counts it once, in the first file read, main sessions before subagent files.

- Two responses are the same when `message.id` and the three input and cache counters are equal. The request ID is left out because, according to ccusage, a side transcript can replay a parent's response under another request ID. The counters are included because some gateways give every response the same message ID.
- A tool result is the same when its `tool_use_id` is equal. Other user entries and compactions are compared by `uuid`.
- An entry whose `forkedFrom.sessionId` differs from its own `sessionId` was copied by `/branch` or `--fork-session`. Reverie skips it and counts it as inherited. Tool calls in skipped entries are still used to name the tool of a later result. The one fork among the real sessions had no `forkedFrom`. Its copies were recognized by the two rules above, so they count as copied and not as inherited.

### Side requests

Two kinds of side request are visible.

| Purpose in the report | Where it comes from |
| --- | --- |
| `sidechain` | A response with `isSidechain: true` inside a main session file. Older versions kept subagents there |
| `side-question`, `session-memory`, `compaction`, `prompt-suggestion` | Every request in a file under `subagents` named `agent-aside_question-*`, `agent-asession_memory-*`, `agent-acompact-*` or `agent-aprompt_suggestion-*` |

The Package builds these names from `agent-a`, the name of the task and a random suffix. In 2.1.100 only side questions and session memory save a transcript. The other two are recognized in case another version saves them. ccusage also describes the `aside_question` files. Requests in these files also enter the summary's reported tokens and auxiliary calls. Any other `agent-*.jsonl` file is a subagent, reported under [subagents](observe.md#subagents) and left out of those two summary numbers.

**Side counts are incomplete.** Claude Code makes background requests for titles, suggestions, compaction summaries and other tasks, and saves most of them nowhere. A side count is a lower bound, and a zero does not mean none were made. The text report says so under the request statistics.

### Compactions

A `compact_boundary` record counts as one compaction. Its model under `--group-by model` follows the [shared rule](observe.md#request-statistics). Microcompaction, which clears old tool results without summarizing, is not counted. Compactions in subagent files are not counted either.

### Tools

Only `Read` and `Bash` are classified. A result does not name its tool, so Reverie takes the name from the call with the same ID in the same file. A result whose call is missing is neither.

- **Read.** Two reads match when the whole `input` object is equal, whatever the order of its keys. For a file it already showed, Claude Code can return the note "File unchanged since last read", marked `toolUseResult.type: "file_unchanged"`. That read counts as a repeat, but the note is not compared with the earlier content. The same holds for a result that Claude Code replaced with a duplicate notice starting with `<identical to result`.
- **Bash.** A result with `is_error: true` whose text starts with `Exit code N` is a failed command. If one of the next two lines starts with `Command timed out after`, it is a timeout. A timeout counts only when the result says so in this way. One recorded as a bare `Exit code 143` counts as an ordinary error. Any other error result means the command was refused, blocked or interrupted, and counts as an unknown outcome. Recurring errors compare the command and the `cwd` of the calling entry.
- **Calls inside a script.** Claude Code's REPL tool runs a script that can call other tools. Those calls and their results are saved with `isVirtual: true`. Their results go to the script and not to the model, so Reverie keeps them out of the summary and the findings above and reports them as [actions inside scripts](observe.md#actions-inside-scripts). The result of the script itself counts like any other. Claude Code writes a script's actions after the script's own result, so Reverie assigns an action to the last `REPL` result before it. A script that is still running hands over its actions later, and they can then land under a newer script. A failed `Bash` action keeps its text, and the `Exit code N` rule above decides its outcome. An action with no result is an unknown outcome. For a successful action, `message` holds an empty result. The output is only in `toolUseResult`. Reverie reads `stdout` and `stderr` there for one purpose, to find [commands the shell could not find](observe.md#missing-commands). The size and content of results inside scripts are still not reported, and repeated reads there cannot be compared. Actions in subagent files and in entries copied by a branch are left out.
- **Output size** is the UTF-8 length of a result's text, for any tool. Images and references are left out.

## Missing or uncertain

- Checked against real sessions on one machine only. Entries with `forkedFrom`, older versions with `costUSD` and side tasks with their own transcript did not occur there, so those rules rest on the sources above and on invented transcripts.
- Shapes can have changed since 2.1.100. An unknown record type is skipped without a count, so a renamed record lowers the numbers silently.
- Cost per request is usually unavailable and total tokens always are. [Session cost](#session-cost) lists the limits of the saved totals.
- Background requests that Claude Code does not save are missing from side requests.
- The Maintainer reply calls the output count on these lines a placeholder. Keeping the largest value seen can still be below the real output.
- Advisor usage, listed as `advisor_message` in `usage.iterations`, is not counted.
- ccusage also reads `~/.config/claude/projects` and several comma-separated paths in `CLAUDE_CONFIG_DIR`. Reverie reads one root. Use `--sessions` for another.
- Transcripts removed by retention leave no sign.
- The text of a failed or timed-out command comes from the English strings in 2.1.100. If they change, those results become unknown outcomes.
- [First edit](observe.md#first-edit), what subagents did before their first edit, is not reported. Claude Code often edits inside scripts, and those edits are not recognized yet.
- [`reverie exposure`](exposure.md) does not read Claude Code sessions. Its replay needs the rules by which a harness rebuilds context, and Claude Code does not document them.
