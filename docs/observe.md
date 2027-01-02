# Observe reference

## What enters a report

The CLI calls `reflect(&options)` in [src/lib.rs](../src/lib.rs). It returns a synchronous `Result<Report, InputError>`. The [report types](../src/report.rs) serialize directly to schema 1 JSON. `format_report(&report)` renders the text view. Analysis runs offline without persisting data.

`--harness` chooses whose files to read: `omp`, the default, `claude-code` or `codex`. The analysis and every number are the same for all three. Where this page names a record or a field, it is OMP's unless it says otherwise. [Reading Claude Code history](claude-code.md) and [Reading Codex history](codex.md) give the records that fill the same role.

1. [Discovery](../src/discover.rs) selects one root. Explicit `--sessions` wins. Otherwise the root depends on the harness. For Claude Code it is the [projects directory](claude-code.md#where-sessions-live). For Codex it is the [Codex home](codex.md#where-sessions-live), `$CODEX_HOME` or `~/.codex`. For OMP the usual root is `~/.omp/agent/sessions`. [OMP discovery](../src/omp/discover.rs) considers `OMP_PROFILE` (then `PI_PROFILE`), `PI_CONFIG_DIR`, the default profile's `PI_CODING_AGENT_DIR` and existing Linux/macOS `XDG_DATA_HOME/omp` profile directories. It does not load OMP, source environment files or search other accounts. Specify the exact path for custom storage layouts.
2. For a directory, select regular `.jsonl` files directly inside it and one directory down, in relative path order. Skip a child directory named after the stem of a sibling `.jsonl` or `.jsonl.gz` journal and skip symlink entries. Choose a single file to inspect a child explicitly. Use trusted local directories. Symlink checks do not protect against a hostile process replacing parent paths during the scan. Codex sorts its files into folders by date and compresses old ones, so its adapter selects differently: `rollout-*.jsonl` and `rollout-*.jsonl.zst` files up to three levels below the chosen folder, or in the home's `sessions` and `archived_sessions` folders, and of these only main sessions.
3. Apply `--exclude` before opening session files. Use exact, case-sensitive names relative to this root, with forward slashes. For example, `--exclude project-a --exclude project-b/one.jsonl` skips a directory and a file. Use the basename for a single file. No globs, trailing slashes or traversal. Every distinct exclusion must match a selectable entry. Each excluded directory counts once. For Codex an excluded name can also be a folder at any depth above a file, such as `sessions/2026/11`. A time filter still requires reading the selected files.
4. [The OMP reader](../src/omp.rs) streams UTF-8 JSONL, optionally starting with a v1 title slot. It requires a session header with a nonempty ID, accepting absent or numeric 1–3 versions. A second header, unknown version, or a declared inheritance boundary that is invalid or missing from the file rejects it. Other malformed data and lines over 16 MiB are counted and skipped where possible. A truncated final entry can appear while OMP is writing. Retry against a stable file. The [Claude Code reader](../src/claude_code.rs) has no header to check. It [accepts a file by its first line](claude-code.md#records-reverie-reads), rejects an OMP journal or a Codex session and counts malformed and oversized lines in the same way. The [Codex reader](../src/codex.rs) requires a `session_meta` record on the first line and reads compressed files as it reads plain ones.
5. Each journal with selected activity counts as a session. Read all recorded branches in file order, skipping the copied prefix through `inheritedThroughEntryId` when present. Forks and copied journals repeat earlier entries, so a selected entry with the same ID and timestamp as one already counted from an earlier file is skipped and reported as copied. The first file in path order keeps it, which decides the session a finding belongs to. A file left with nothing new counts as copied activity, not as a session. Entries without both fields always count. Imported records given new IDs or timestamps can still overlap, and a parent warning calls attention to that risk. There is no active-leaf reconstruction or subagent rollup. No blob, artifact, custom database or linked location is opened. Claude Code entries have no such pair of fields, so its copies are [recognized differently](claude-code.md#copies-across-files). So are [Codex's](codex.md#copied-history), which carry new timestamps.
6. Activity means a message or auxiliary model usage record, or for Claude Code a user or assistant entry. For Codex it is a request, a tool call, a tool result or a user message. `--last 7d` includes both endpoints of the preceding 168 hours using entry timestamps, falling back to message timestamps when absent. Supported values are timezone-qualified ISO dates with time or epoch milliseconds. Undated activity counts only without a window. Older calls and later results can fall on opposite sides of the window. Neither file mtime nor session creation time is a filter.

## How to interpret a finding

[Analysis](../src/analyze.rs) pairs a result to a preceding outstanding assistant tool call in the same selection by ID and tool name. Multiple open calls with the same ID are ambiguous. Unmatched calls and results remain visible in coverage. Parallel calls can share a call line. Every reference is a one-based physical JSONL line including titles and blank lines.

| Finding | Evidence and unit | Possible explanation to check |
| --- | --- | --- |
| Missing command | Look at the output of every shell tool, called directly or [inside a script](#actions-inside-scripts), for a whole line that is the shell's own message: `zsh:1: command not found: name` or `bash: line 1: name: command not found`. Group results by that name across all selected sessions, each result once per name. Flag a name with at least two results. The finding has `sessions`, the number of sessions, `succeeded`, the number of results the harness recorded as successful, and one `{session, result, succeeded}` per result. The name is trace text and is never shown. Open a referenced line to see it. See [missing commands](#missing-commands). | The command is not installed. `PATH` differs in the agent's shell. The harness copied only part of the shell setup, such as a wrapper without its helper. A word in backticks inside double quotes was run by accident. The model typed a harness tool as a shell command. Output that prints a saved log or another terminal line by line can match without anything being missing. To check, run the command in a shell started by the agent. |
| Repeated read | Group paired successful `read` requests with the same scalar argument map, including literal path, range and limits. Ignore OMP's free-text intent label `i`. Count occurrences after the first per group. Skip nested arguments and paths with a URI scheme followed by `://`. Compare each repeat's stored content with the previous read in the group and count it as the same or changed. Content is not comparable when OMP pruned either result or the record has none. | File changes, different branches or lost context can justify rereading. Paths are never resolved. Aliases and different selectors can hide overlap. A read may target a directory. Changed content points to a refresh that was probably needed. The same content can still follow compaction or a deliberate recheck. Images are compared by their stored content reference, without opening them. |
| Recurring bash error | Group at least two paired `bash` errors by exact command and optional working directory within a session. Count groups. The same command with a different timeout can still match. | Check for an intentional failing test, a diagnostic exit status or a retry after edits. An OMP error can also describe interruption before an outcome was known. |
| Recurring error inside scripts | Claude Code and Codex only. Group shell commands that a script ran by exact command and working directory within a session. Flag a group that failed in at least two different scripts. `failures` counts every failed run, `successes` every run of the same command that succeeded, and the evidence is the first failure in each script. See [actions inside scripts](#actions-inside-scripts). | The script may have waited for something to be ready. A test can fail until an edit fixes it. A nonzero exit can be an answer, as for `grep` or `test`. A command with no successes is the stronger lead, so the text view [lists those first](#actions-inside-scripts). Open the first failure in two scripts: if the error is the same and nothing relevant changed between them, the repeat was avoidable. |
| Large output | Sum UTF-8 bytes of stored inline text blocks per tool result. Flag each total at or above the configured threshold, even without a paired call. Exclude images, details and sidecars. | A long diagnostic may be essential. Clipping and compaction can hide larger originals. Byte size is neither a token measurement nor a saving. |

The summary counts successful read results and recorded bash errors even if the call is unavailable. An explicit `isError: false` indicates success. A true flag or an integer nonzero bash exit code indicates a tool error. A marked bash timeout takes precedence and counts separately. Missing outcomes are unknown. Commands entered by the user as `bashExecution` messages never count as agent calls.

For Claude Code the same findings come from its `Read` and `Bash` tools, with three differences. Reads match on the whole input, nested values included. A failed command is recognized by the text of its result, because there is no exit code field. An error result without that text is an unknown outcome. [Tools](claude-code.md#tools) has the details.

For Codex, recurring errors come from its shell tools and large outputs from any tool. There are no repeated reads, because Codex has no tool for reading files and the model reads with shell commands. The summary's read count is therefore zero. The exit code is read from the result text. A result without one is an unknown outcome, and a command that continues in the background gets its outcome from the later call that waits for it. [Tools](codex.md#tools) has the details.

**Token coverage.** For each field, sum nonnegative safe integer counters across the requests in the selected main sessions. For OMP these are assistant messages and auxiliary `model_usage` records together. For Claude Code they are its responses, each counted once, and the requests of [side tasks with their own transcript](claude-code.md#side-requests), which count as auxiliary calls. For Codex they are its requests, and those of the [tasks Codex starts itself](codex.md#side-requests-and-subagents), such as reviews, count as auxiliary calls. Subagent requests are left out for all three. The denominator is the number of those records in scope. A missing field contributes no observation. Zero is retained. A partial sum describes only reporting records. Never reconstruct `totalTokens` from components. Claude Code records no total, so that field stays unavailable. Codex records one. OMP or a provider may already have estimated or filled values. Compare only compatible accounting conventions. These figures cannot establish billing, full context, success or savings.

### Missing commands

This is the only finding that spans sessions, because a broken setup affects all of them. The text view lists it first, under `Commands the shell could not find`.

- **A recorded success still counts.** In `missing-tool | tail` the pipe succeeds, so the harness records a success and the agent can believe a check ran when it did not. Reverie looks at the output whatever the recorded outcome, and `succeeded` says how many results hid the problem this way.
- **Why two results.** A name that occurs once is often a word the shell ran by accident.
- **What can be missed.** Other wording, such as dash's `not found`, fish, or `env: name: No such file or directory`. Translated messages. A message whose script path contains a space or a colon, or whose command name contains a space. Output the harness cut, or stderr that the command threw away. A command that was missing only once.
- **False matches.** Output that prints a saved log or another terminal line by line. A quoted line with other text before the message, such as the file name and line number of a search result, does not match.
- **Scope.** Main sessions only. The `--last` window and the removal of copies apply as for other findings. Nothing in `summary` or `scripts` changes.
- **Differences between harnesses.** For a successful action inside a script, Claude Code keeps the output only in `toolUseResult`, so Reverie reads `stdout` and `stderr` there for this finding. A Codex command that is still running when its first output arrives counts as succeeded, because its exit code comes later.

### Actions inside scripts

Claude Code and Codex each have a tool that runs a script the model wrote, and the script can call other tools. The results of those calls go to the script, not to the model. They are therefore no part of `summary` or of the repeated reads, recurring bash errors and large outputs above, and every other number is the same with or without them. OMP reports have none.

The report gives them their own object, `scripts`, which is absent when the selected sessions have no such actions. The text view shows it as the line `Inside scripts`.

| Field | Meaning |
| --- | --- |
| `scripts.actions` | Tool calls made inside scripts |
| `scripts.commands` | Those that ran a shell command. Only these are checked for failures |
| `scripts.errors`, `scripts.timeouts`, `scripts.unknownOutcomes` | Outcomes of those commands. Successes are the remainder |
| `scripts.recurringGroups` | Commands that failed in at least two scripts of one session. Each is one `recurringScriptError` finding |

- **Why two scripts.** A script can retry a command in a loop without the model deciding anything in between. A failure counts as recurring only when another script meets it again. Failures within the loop still add to `failures`.
- **Whether the error stayed the same.** Each piece of evidence after the first has `sameContent`, true if this failure printed exactly what the one before it in the list did, with the same exit code. It is absent if either printed nothing. An error that changed often means progress. The text view counts the unchanged ones as `same error again`.
- **Order in the text view.** Commands that never succeeded come first, then those whose error stayed the same most often, then those that failed in the most scripts. A command that also succeeded can have waited for something, and a wait repeats its error too. Every finding stays in the JSON report.
- **What can be missed.** Commands that differ by any character, failures that stay within one script or that a script handles itself, and repeats across sessions. An error with a time, a process number or a temporary path in it looks changed when it is not.
- **Repeated reads inside scripts are not reported.** They cost the model no context, and a script that reads a file again after an edit is normal.
- **Scope.** Main sessions with other activity in the window only, like the other findings. An action recorded before any script counts in the totals but never as evidence. The `--last` window applies by the time of the action. A copied action is dropped, and it is not counted in `copiedEntriesSkipped`.
- **Differences between the two.** Codex writes call and result in one record, so both line numbers of a piece of evidence are equal and the text view shows one. It records no timeouts there, and not every version records these actions, so its counts are lower bounds. Claude Code saves the output of a successful action apart from the message, and Reverie reads it there only to look for [missing commands](#missing-commands). [Claude Code tools](claude-code.md#tools) and [Codex tools](codex.md#tools) have the details.

Earlier reports only counted these actions, as `diagnostics.scriptCallsSkipped`. That field is gone.

## Request statistics

[Request statistics](../src/requests.rs) describe how much context each model call carried. The observation unit is one recorded request, not a user turn, task or session.

OMP records count as follows. [Claude Code records](claude-code.md#requests) and [Codex records](codex.md#requests) count by the same definitions: one response is one main request, however many lines it was written on.

| Record | Counted as |
| --- | --- |
| `message` with role `assistant` | One main request, including failed and aborted ones |
| `model_usage` | One side request, grouped by the purpose OMP recorded. Any suffix after a colon is dropped, so `compaction:remote` counts as `compaction`. Names Reverie does not know become `other`, which keeps unexpected text out of reports |
| `compaction` | An event, counted separately even when its file has no other selected activity. The model call that wrote the summary may also appear as a side request |
| User messages, tool results, `bashExecution`, `custom` and all other records | Not a request |

A side request can run on a remote service or a small local model. It can also be a cache refresh that generates no answer. The harness decides what to record, so calls it does not log are missing here. Claude Code saves few of them, so its [side counts are incomplete](claude-code.md#side-requests). Codex's side requests are the tasks it runs in a [session file of their own](codex.md#side-requests-and-subagents), with the purposes `review`, `compaction`, `memory`, `guardian` and `other`, and the request that writes a compaction summary, which only newer versions record. Requests by subagents are reported [separately](#subagents).

**Context size** is uncached input plus cache read plus cache write for one request. OMP names them `input`, `cacheRead` and `cacheWrite`. Claude Code names them `input_tokens`, `cache_read_input_tokens` and `cache_creation_input_tokens`. Codex's `input_tokens` already includes `cached_input_tokens` and `cache_write_input_tokens`, so for Codex the context is `input_tokens` and the uncached part is what remains after subtracting the other two. Output is not part of it. A request is *measured* when all three counters are valid and their sum is above zero. Failed calls and local helpers often report only zeros, which says nothing about their context. They stay in the request count but never enter a percentile as zero.

**Percentiles** use the nearest rank. Sort the n measured sizes and take the value at position ⌈p × n / 100⌉, counting from one. Nothing is interpolated, so each percentile is a size that occurred. With fewer than 20 measured requests, P95 equals the maximum. Check `measured` before reading much into a small group.

| Number | Denominator |
| --- | --- |
| P50, P90, P95, maximum and context sum | Measured requests of that kind, with main and side always separate |
| Share above `--context-threshold` | Measured requests of that kind. Only sizes strictly above the threshold count |
| Per main cost | Main requests with a recorded cost |

**Recorded cost** sums the cost the harness wrote for each request, in US dollars. OMP writes `usage.cost.total`, its own estimate from catalog prices. Claude Code [usually writes none](claude-code.md#requests) but saves a [session cost](#session-cost). Codex writes none at all, so every cost in its reports is unavailable. Reverie never estimates one from prices. A recorded cost is not a bill and ignores subscriptions. Zero is kept. A missing or invalid value contributes nothing and lowers `reported`. Costs are added first and rounded once, to a millionth of a dollar.

**Groups.** `--group-by` splits the same requests by `week`, `session`, `model` or a combination.

- A week is a seven-day period counted back from the end of the report, not a calendar week. It includes its first instant, and the latest week also includes the end. The oldest one is cut short when `--last` is not a multiple of seven days. Weeks without records are not listed. Undated or future records can appear without `--last`. They stay in the totals and count as `ungrouped`.
- A session row covers one selected file after copied entries are removed, so a fork shows only its own work.
- A model is the recorded provider and model, or `unknown`. The same model through two providers makes two rows, because prices can differ. Claude Code records only the model. Codex records the provider once per session and the model per turn.
- **Compactions by model.** A compaction entry names no model. It counts under the model of the last measured main request before it in the same file, even if that request is outside the window. That is the model whose conversation was shortened. The summary can have been written by another model, which does not decide the row. A compaction with no such request before it, or one whose request names no model, counts under `unknown`. Compactions in subagent files are not counted in any row.
- **Before and after.** `--split-at WHEN` splits the same requests at one instant, alone or together with `--group-by`. A date means 00:00 UTC. A time must carry its offset, as in `2026-03-02T09:00:00+09:00`. A record at the instant itself is after. Each row then has `period`, `before` or `after`, and `groups.splitAt` holds the instant in UTC. Undated records count as `ungrouped`, as for weeks. Weeks count back from the end of the report and cannot line up with a change, which is why this option exists.

Text tables show percentiles for main requests and up to 20 rows. JSON has the same statistics for side requests and every row.

### Subagents

A subagent works in its own session file, so its requests never appear in the main numbers. Moving work to subagents can therefore make the main session look cheaper while the total rises. Compare the total cost as well as the main cost.

Reverie looks in the directory named after each selected session, and in the same place for each subagent it finds. This follows OMP's own rules, so background copies of a conversation are included too. For Claude Code it reads the session's [`subagents` folder](claude-code.md#where-sessions-live). Transcripts of Claude Code's own side tasks in that folder count as side requests of the main session, not as subagents. Codex keeps subagents among its ordinary sessions, each naming its parent in its header, so Reverie reads the header of every file in the [whole Codex home](codex.md#side-requests-and-subagents), whichever folder was selected. Files of tasks Codex started itself count as side requests there too. Selecting or excluding a session does the same for its subagents.

| Field | Meaning |
| --- | --- |
| `requests.subagents.sessions` | Subagents with at least one selected request |
| `requests.subagents.conversation` | Requests in the subagents' own conversations, with the statistics defined above |
| `requests.subagents.side` | Side requests made for subagents |
| `requests.totalCost` | Recorded cost of main, side and subagent requests together |

- Groups have the same `subagents` and `totalCost` fields. A session row holds the subagents that session started, directly or through another subagent. Week and model come from the subagent's own request.
- Forking a session copies its subagent files as well, and some subagents start with a copy of the main conversation. Each request counts once. Main sessions are read first, so a copied main request stays with the main session. For copied subagent files, the first one in path order counts. A Codex copy carries new timestamps, so a copy of a request from before a `--last` window can be dated inside it. It is still recognized, because identities of Codex requests outside the window are remembered.
- Everything else in the report covers main sessions only: findings, tool calls, reported tokens and compactions. There are two exceptions. The side-task transcripts of Claude Code and Codex enter reported tokens, and [first edit](#first-edit) looks at the tool calls of OMP subagents. `reverie exposure` does not read subagents.
- With `--last`, a file last modified more than a day before the window is counted as `unmodified` and not opened. This relies on the files only being appended to, as OMP does. A file whose modification time was set back by hand would be missed.
- `subagentScan` lists files that could not be counted. OMP can compress or delete old sessions. Compressed OMP subagent files are counted but not read, and deleted ones leave no sign, so totals for old weeks can be too low. Advisor transcripts are not subagents and are only counted as files. Compressed Codex files are read.
- `subagentScan.unattachedFiles` counts Codex subagent files whose session is gone or excluded. Their requests are left out, because there is no session to count them under. With `--last`, only files modified since the day before the window are counted. JSON omits the field when it is zero, so OMP and Claude Code reports never have it.
- These fields are absent when the selected sessions have no subagent files.

### First edit

A subagent starts without knowing the project. `requests.subagents.firstEdit` describes what subagents did before their first edit of a project file, which hints at how easily they found their way. It is meant for comparing before and after a change to instructions or to the structure of the code. OMP only.

| Field | Meaning |
| --- | --- |
| `started` | Subagents that began in the window, whether they edited or not |
| `edited` | Those that made an edit. The three numbers below describe only them |
| `calls` | Tool calls before the edit, in recorded order, including earlier calls in the same response |
| `lookups` | The part of `calls` that read or searched: `read`, `grep`, `glob`, `find`, `ast_grep` and `lsp` |
| `context` | Context tokens of the request that made the edit |

Each of the three is `{measured, p50, p90}` with nearest-rank percentiles, or null when no subagent edited. The text view shows the line `First edit` under Subagents.

- **What an edit is.** A call of `edit`, `write` or `ast_edit`. A failed edit counts. So does a call whose target cannot be read. A call whose target is an address such as `agent://` or `local://` writes a message, a note or a setting, and one under `/tmp` or `/private/tmp` is mostly scratch. Both count as calls and not as edits.
- **Who is left out.** A subagent that began outside the window, one that began with another session's history, whether copied or declared as inherited, and copied files. A head start would make the numbers look better than they are. The whole file is read for this, not only the window, so an edit after the window still counts.
- **Groups.** A subagent counts in the group of the moment it began and the model of its first request, even if it edited later or changed model. With grouping or `--split-at`, the text view adds a second table, `Before the first edit`.
- **What is missed.** Edits made by a shell command or by `eval`. Lookups made by a shell command, which count as calls only. Projects kept under `/tmp`. Main sessions are not measured, because one holds many tasks.
- **What could explain a change.** A different model, easier tasks, an assignment that names the file, or other instructions. Fewer calls can also mean the agent edited the wrong place sooner. The number says nothing about correctness.
- **Next check.** Compare within one model, then read a few assignments from each side. For a real answer, give fresh agents the same tasks on both versions.

Claude Code and Codex reports have no such field. Edits there are often made inside scripts and are not recognized yet.

### Session cost

Claude Code saves a running total of what a session has cost so far. `requests.sessionCost` adds up what each of these saves added. OMP and Codex save no such totals, so their reports have no such field.

- It covers every request the harness made, including subagents and background requests that no session file shows. Do not add it to `totalCost`, and do not divide it by the number of requests.
- `reported` counts the sessions that added an amount, not requests. Compare it with the sessions analyzed. A session without a saved total is missing, not free.
- It is the harness's own estimate and not a bill.
- Groups by week, session and model have the same field. An amount belongs to the week in which it was saved. `--last` works the same way, so the sum for a short window is approximate. A model can have a row with a cost and no requests when only background requests used it.

[Session cost in Claude Code](claude-code.md#session-cost) explains how totals are matched and what they leave out.

### Reading a change

A setting that limits context raises two separate questions.

1. **Did the limit take effect?** The share above the threshold answers this. A falling share shows the setting works, and nothing more.
2. **Did the work improve?** Compare recorded cost, compactions and signs of repeated work, within the same model and for similar tasks. A smaller context can cost more in total if the agent has to compact more often or look things up again. Session files do not say whether a task succeeded, so that needs a separate check.

Use `--split-at` with the moment of the change, and add `--group-by model` so that a change of model does not pass for an effect. For a change to instructions or code structure, [first edit](#first-edit) adds a third question: did new agents find their way sooner? It needs the same care, because easier tasks look the same.

Check whether an outlier changes the result before removing it. Run the comparison again with `--exclude` and report both versions.

## Interface and privacy

The Rust `ReflectOptions` fields are `harness` (`Harness::Omp` by default, `Harness::ClaudeCode` or `Harness::Codex`), `sessions` (optional path), `exclude` (vector of names), `last` (optional duration string), `large_output_bytes`, `context_threshold` (optional tokens), `group_by` (vector of dimensions), `split_at_ms` (optional instant in epoch milliseconds), `show_sources` and an optional `now_ms` end time in epoch milliseconds for reproducible windows. Use `Default::default()` for omitted fields. JSON keeps camelCase keys. See [the CLI](../README.md) for defaults. Supply an explicit directory in scripts to avoid accidental selection. The library rejects invalid inputs with `InputError`. Inspect coverage on every successful return.

Report schema 1 is provisional. It includes `harness` (`"omp"`, `"claude-code"` or `"codex"`, directly after `schemaVersion`), `window` (UTC bounds or null), `largeOutputBytes`, `scan`, `summary`, `scripts` (only when there are [actions inside scripts](#actions-inside-scripts)), `usage` per field as `{sum, reported}` (null sum if absent), `requests`, `diagnostics`, `findings` and `suggestions` keyed by finding kind. `requests` holds `main`, `side`, `sideByPurpose` and `compactions`. Each set of statistics is `{requests, measured, context, recordedCost}`, where `context` is null if nothing was measured. `contextThreshold`, `overThreshold` and `groups` appear only when requested. `groups.splitAt` and `period` in each row appear only with `--split-at`. `requests.subagents.firstEdit`, also in group rows, appears only for OMP and only when a selected subagent began in the window. In `groups.rows`, `compactions` is always a number. It was null under model grouping before compactions were counted by model. Grouping by model adds recorded provider and model names, which can identify a private deployment. A finding for repeated reads or recurring errors contains `session` and `evidence` with call and result line numbers. A `recurringScriptError` adds `failures` and `successes`. A `missingCommand` has no `session` of its own. It carries `sessions`, `succeeded` and `evidence` items of `{session, result, succeeded}`. Large outputs carry `session`, `result` and `bytes`. `scan.copied`, `diagnostics.copiedEntriesSkipped`, `diagnostics.unpricedSessions` ([Claude Code only](claude-code.md#session-cost)) and `subagentScan.unattachedFiles` ([Codex only](codex.md#side-requests-and-subagents)) appear only when nonzero. `sessionCost` in `requests` and in group rows appears only when a harness saved one. `summary.repeatedReadsSameContent` and `summary.repeatedReadsChanged` split the repeats, and any remainder was not comparable. A pair in a repeated read or a recurring script error carries `sameContent` when it could be compared with the previous one. Text shows the top three per kind and up to four pairs each, listing repeated reads with the most same-content repeats first. JSON keeps all evidence.

Aliases such as `S2` refer to positions in the selected file list before parsing or filtering by time. They may change between runs. Use `--show-sources` to include the private `sources` map for analyzed sessions and any others that contributed a compaction, a subagent request or a session cost. Even a relative filename can contain a project path, timestamp or user-assigned title. Handle every report as private. The reader decodes full records transiently and keeps compact events, including temporary comparison digests, for the files being read and any waiting for an earlier file to finish. Memory also grows with the number of files, findings and model requests. Reverie keeps no persistent index. Shell history, terminal scrollback and redirected files remain under the user's control.

CLI exit codes are 0 for a completed scan (including empty selections and partial coverage), 1 for analysis failure or when all discovered inputs are unreadable or rejected, and 2 for invalid options or source selection. A partial scan reports omissions. An all-rejected scan still prints its report.

## Migration evidence

The [original TypeScript implementation](https://github.com/heecheon92/reverie/tree/111c2276de1b4545aab9ab7500ca3533a890c2b4) is a historical reference only. Its 20 tests passed before migration. The Rust suite uses invented data, including the unchanged original demo. It compares complete output bytes with [saved TypeScript reports](../tests/baseline) for the demo, a damaged fork and an exact one-hour window. The CLI cases include both text and JSON. The window uses a fixed clock through the library. See [the exact inputs and options](../tests/baseline.rs). The content comparison for repeated reads came later. Its lines were added to the saved reports by hand after checking the fixtures. Do not regenerate expected files from the implementation under test.

Initial differential checks found differences in numeric threshold spellings, minute-precision timestamps, uppercase UTC suffix handling, leap seconds and date normalization. The port preserves the reference behavior in the tested cases, including the original parser's normalization of midnight and short months. Separate tests cover UTF-16 source ordering, ambiguous IDs, nested arguments, byte limits and private errors. Additional comparisons on 50 generated journals with 5,000 calls produced identical text and JSON.

### Upstream comparison

The two public OMP fixtures were kept outside the checkout. Compare `reflect --sessions PATH` in both output modes for each file individually and for a directory containing just the two files. Use no date filter, the default threshold and hidden filenames. All six outputs matched the original CLI byte for byte on Linux. Each of the two [upstream test histories](omp.md#independent-reference-counts) matched the independent counts. In combination, 821 of 845 calls had matched results. We observed 15 repeated reads, 27 recorded bash errors and 12 outputs at or above 16 KiB. Only 484 of 937 assistant messages supplied `totalTokens`. This is a compatibility check. No estimate of avoidable cost follows from it.

## Local trial

For the first personal trial on a machine that already has OMP history, select a representative project with permission. Run `cargo run --release --locked -- reflect --sessions /path/to/project-directory --last 7d --show-sources` in the checkout. Keep the output local.

- Verify session selection against the intended profile. Explain skipped files and incomplete coverage. Keep counts from personal sessions in local notes. Record in the repository only the OMP version and the format problem or decision they led to.
- Inspect a few referenced lines privately. Check ranges, intervening edits, branch changes, expected failures and output truncation. Record useful leads, false positives and missed cases separately. Reproduce format problems with invented data.
- Identify one experiment worth considering or explain why none was supported. Record scan time and how hard evidence was to find. This is the decision point for refining Observe. No performance claim or automatic change follows from a finding.
- The same steps apply to Claude Code with `--harness claude-code` and to Codex with `--harness codex`. Record the harness version and any record that differs from the format notes for [Claude Code](claude-code.md) or [Codex](codex.md), reproduced with invented data.
