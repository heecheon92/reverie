# Observe reference

## What enters a report

The CLI calls `reflect(&options)` in [src/lib.rs](../src/lib.rs). It returns a synchronous `Result<Report, InputError>`. The [report types](../src/report.rs) serialize directly to schema 1 JSON. `format_report(&report)` renders the text view. Analysis runs offline without persisting data.

`--harness` chooses whose files to read: `omp`, the default, or `claude-code`. The analysis and every number are the same for both. Where this page names a record or a field, it is OMP's unless it says otherwise, and [Reading Claude Code history](claude-code.md) gives the Claude Code record that fills the same role.

1. [Discovery](../src/discover.rs) selects one root. Explicit `--sessions` wins. Otherwise the root depends on the harness. For Claude Code it is the [projects directory](claude-code.md#where-sessions-live). For OMP the usual root is `~/.omp/agent/sessions`. [OMP discovery](../src/omp/discover.rs) considers `OMP_PROFILE` (then `PI_PROFILE`), `PI_CONFIG_DIR`, the default profile's `PI_CODING_AGENT_DIR` and existing Linux/macOS `XDG_DATA_HOME/omp` profile directories. It does not load OMP, source environment files or search other accounts. Specify the exact path for custom storage layouts.
2. For a directory, select regular `.jsonl` files directly inside it and one directory down, in relative path order. Skip a child directory named after the stem of a sibling `.jsonl` or `.jsonl.gz` journal and skip symlink entries. Choose a single file to inspect a child explicitly. Use trusted local directories. Symlink checks do not protect against a hostile process replacing parent paths during the scan.
3. Apply `--exclude` before opening session files. Use exact, case-sensitive names relative to this root, with forward slashes. For example, `--exclude project-a --exclude project-b/one.jsonl` skips a directory and a file. Use the basename for a single file. No globs, trailing slashes or traversal. Every distinct exclusion must match a selectable entry. Each excluded directory counts once. A time filter still requires reading the selected files.
4. [The OMP reader](../src/omp.rs) streams UTF-8 JSONL, optionally starting with a v1 title slot. It requires a session header with a nonempty ID, accepting absent or numeric 1–3 versions. A second header, unknown version, or a declared inheritance boundary that is invalid or missing from the file rejects it. Other malformed data and lines over 16 MiB are counted and skipped where possible. A truncated final entry can appear while OMP is writing. Retry against a stable file. The [Claude Code reader](../src/claude_code.rs) has no header to check. It [accepts a file by its first line](claude-code.md#records-reverie-reads), rejects an OMP journal and counts malformed and oversized lines in the same way.
5. Each journal with selected activity counts as a session. Read all recorded branches in file order, skipping the copied prefix through `inheritedThroughEntryId` when present. Forks and copied journals repeat earlier entries, so a selected entry with the same ID and timestamp as one already counted from an earlier file is skipped and reported as copied. The first file in path order keeps it, which decides the session a finding belongs to. A file left with nothing new counts as copied activity, not as a session. Entries without both fields always count. Imported records given new IDs or timestamps can still overlap, and a parent warning calls attention to that risk. There is no active-leaf reconstruction or subagent rollup. No blob, artifact, custom database or linked location is opened. Claude Code entries have no such pair of fields, so its copies are [recognized differently](claude-code.md#copies-across-files).
6. Activity means a message or auxiliary model usage record, or for Claude Code a user or assistant entry. `--last 7d` includes both endpoints of the preceding 168 hours using entry timestamps, falling back to message timestamps when absent. Supported values are timezone-qualified ISO dates with time or epoch milliseconds. Undated activity counts only without a window. Older calls and later results can fall on opposite sides of the window. Neither file mtime nor session creation time is a filter.

## How to interpret a finding

[Analysis](../src/analyze.rs) pairs a result to a preceding outstanding assistant tool call in the same selection by ID and tool name. Multiple open calls with the same ID are ambiguous. Unmatched calls and results remain visible in coverage. Parallel calls can share a call line. Every reference is a one-based physical JSONL line including titles and blank lines.

| Finding | Evidence and unit | Possible explanation to check |
| --- | --- | --- |
| Repeated read | Group paired successful `read` requests with the same scalar argument map, including literal path, range and limits. Ignore OMP's free-text intent label `i`. Count occurrences after the first per group. Skip nested arguments and paths with a URI scheme followed by `://`. Compare each repeat's stored content with the previous read in the group and count it as the same or changed. Content is not comparable when OMP pruned either result or the record has none. | File changes, different branches or lost context can justify rereading. Paths are never resolved. Aliases and different selectors can hide overlap. A read may target a directory. Changed content points to a refresh that was probably needed. The same content can still follow compaction or a deliberate recheck. Images are compared by their stored content reference, without opening them. |
| Recurring bash error | Group at least two paired `bash` errors by exact command and optional working directory within a session. Count groups. The same command with a different timeout can still match. | Check for an intentional failing test, a diagnostic exit status or a retry after edits. An OMP error can also describe interruption before an outcome was known. |
| Large output | Sum UTF-8 bytes of stored inline text blocks per tool result. Flag each total at or above the configured threshold, even without a paired call. Exclude images, details and sidecars. | A long diagnostic may be essential. Clipping and compaction can hide larger originals. Byte size is neither a token measurement nor a saving. |

The summary counts successful read results and recorded bash errors even if the call is unavailable. An explicit `isError: false` indicates success. A true flag or an integer nonzero bash exit code indicates a tool error. A marked bash timeout takes precedence and counts separately. Missing outcomes are unknown. Commands entered by the user as `bashExecution` messages never count as agent calls.

For Claude Code the same findings come from its `Read` and `Bash` tools, with three differences. Reads match on the whole input, nested values included. A failed command is recognized by the text of its result, because there is no exit code field. An error result without that text is an unknown outcome. [Tools](claude-code.md#tools) has the details.

**Token coverage.** For each field, sum nonnegative safe integer counters across the requests in the selected main sessions. For OMP these are assistant messages and auxiliary `model_usage` records together. For Claude Code they are its responses, each counted once, and the requests of [side tasks with their own transcript](claude-code.md#side-requests), which count as auxiliary calls. Subagent requests are left out for both. The denominator is the number of those records in scope. A missing field contributes no observation. Zero is retained. A partial sum describes only reporting records. Never reconstruct `totalTokens` from components. Claude Code records no total, so that field stays unavailable. OMP or a provider may already have estimated or filled values. Compare only compatible accounting conventions. These figures cannot establish billing, full context, success or savings.

## Request statistics

[Request statistics](../src/requests.rs) describe how much context each model call carried. The observation unit is one recorded request, not a user turn, task or session.

OMP records count as follows. [Claude Code records](claude-code.md#requests) count by the same definitions: one response is one main request, however many lines it was written on.

| Record | Counted as |
| --- | --- |
| `message` with role `assistant` | One main request, including failed and aborted ones |
| `model_usage` | One side request, grouped by the purpose OMP recorded. Any suffix after a colon is dropped, so `compaction:remote` counts as `compaction`. Names Reverie does not know become `other`, which keeps unexpected text out of reports |
| `compaction` | An event, counted separately even when its file has no other selected activity. The model call that wrote the summary may also appear as a side request |
| User messages, tool results, `bashExecution`, `custom` and all other records | Not a request |

A side request can run on a remote service or a small local model. It can also be a cache refresh that generates no answer. The harness decides what to record, so calls it does not log are missing here. Claude Code saves few of them, so its [side counts are incomplete](claude-code.md#side-requests). Requests by subagents are reported [separately](#subagents).

**Context size** is uncached input plus cache read plus cache write for one request. OMP names them `input`, `cacheRead` and `cacheWrite`. Claude Code names them `input_tokens`, `cache_read_input_tokens` and `cache_creation_input_tokens`. Output is not part of it. A request is *measured* when all three counters are valid and their sum is above zero. Failed calls and local helpers often report only zeros, which says nothing about their context. They stay in the request count but never enter a percentile as zero.

**Percentiles** use the nearest rank. Sort the n measured sizes and take the value at position ⌈p × n / 100⌉, counting from one. Nothing is interpolated, so each percentile is a size that occurred. With fewer than 20 measured requests, P95 equals the maximum. Check `measured` before reading much into a small group.

| Number | Denominator |
| --- | --- |
| P50, P90, P95, maximum and context sum | Measured requests of that kind, with main and side always separate |
| Share above `--context-threshold` | Measured requests of that kind. Only sizes strictly above the threshold count |
| Per main cost | Main requests with a recorded cost |

**Recorded cost** sums the cost the harness wrote for each request, in US dollars. OMP writes `usage.cost.total`, its own estimate from catalog prices. Claude Code [usually writes none](claude-code.md#requests) but saves a [session cost](#session-cost), and Reverie never estimates one from prices. A recorded cost is not a bill and ignores subscriptions. Zero is kept. A missing or invalid value contributes nothing and lowers `reported`. Costs are added first and rounded once, to a millionth of a dollar.

**Groups.** `--group-by` splits the same requests by `week`, `session`, `model` or a combination.

- A week is a seven-day period counted back from the end of the report, not a calendar week. It includes its first instant, and the latest week also includes the end. The oldest one is cut short when `--last` is not a multiple of seven days. Weeks without records are not listed. Undated or future records can appear without `--last`. They stay in the totals and count as `ungrouped`.
- A session row covers one selected file after copied entries are removed, so a fork shows only its own work.
- A model is the recorded provider and model, or `unknown`. The same model through two providers makes two rows, because prices can differ. Claude Code records only the model.
- **Compactions by model.** A compaction entry names no model. It counts under the model of the last measured main request before it in the same file, even if that request is outside the window. That is the model whose conversation was shortened. The summary can have been written by another model, which does not decide the row. A compaction with no such request before it, or one whose request names no model, counts under `unknown`. Compactions in subagent files are not counted in any row.

Text tables show percentiles for main requests and up to 20 rows. JSON has the same statistics for side requests and every row.

### Subagents

A subagent works in its own session file, so its requests never appear in the main numbers. Moving work to subagents can therefore make the main session look cheaper while the total rises. Compare the total cost as well as the main cost.

Reverie looks in the directory named after each selected session, and in the same place for each subagent it finds. This follows OMP's own rules, so background copies of a conversation are included too. For Claude Code it reads the session's [`subagents` folder](claude-code.md#where-sessions-live). Transcripts of Claude Code's own side tasks in that folder count as side requests of the main session, not as subagents. Selecting or excluding a session does the same for its subagents.

| Field | Meaning |
| --- | --- |
| `requests.subagents.sessions` | Subagents with at least one selected request |
| `requests.subagents.conversation` | Requests in the subagents' own conversations, with the statistics defined above |
| `requests.subagents.side` | Side requests made for subagents |
| `requests.totalCost` | Recorded cost of main, side and subagent requests together |

- Groups have the same `subagents` and `totalCost` fields. A session row holds the subagents that session started, directly or through another subagent. Week and model come from the subagent's own request.
- Forking a session copies its subagent files as well, and some subagents start with a copy of the main conversation. Each request counts once. Main sessions are read first, so a copied main request stays with the main session. For copied subagent files, the first one in path order counts.
- Everything else in the report covers main sessions only: findings, tool calls, reported tokens and compactions. Claude Code's side-task transcripts are the one exception, for reported tokens. `reverie exposure` does not read subagents.
- With `--last`, a file last modified more than a day before the window is counted as `unmodified` and not opened. This relies on the files only being appended to, as OMP does. A file whose modification time was set back by hand would be missed.
- `subagentScan` lists files that could not be counted. OMP can compress or delete old sessions. Compressed subagent files are counted but not read, and deleted ones leave no sign, so totals for old weeks can be too low. Advisor transcripts are not subagents and are only counted as files.
- These fields are absent when the selected sessions have no subagent files.

### Session cost

Claude Code saves a running total of what a session has cost so far. `requests.sessionCost` adds up what each of these saves added. OMP saves no such totals, so its reports have no such field.

- It covers every request the harness made, including subagents and background requests that no session file shows. Do not add it to `totalCost`, and do not divide it by the number of requests.
- `reported` counts the sessions that added an amount, not requests. Compare it with the sessions analyzed. A session without a saved total is missing, not free.
- It is the harness's own estimate and not a bill.
- Groups by week, session and model have the same field. An amount belongs to the week in which it was saved. `--last` works the same way, so the sum for a short window is approximate. A model can have a row with a cost and no requests when only background requests used it.

[Session cost in Claude Code](claude-code.md#session-cost) explains how totals are matched and what they leave out.

### Reading a change

A setting that limits context raises two separate questions.

1. **Did the limit take effect?** The share above the threshold answers this. A falling share shows the setting works, and nothing more.
2. **Did the work improve?** Compare recorded cost, compactions and signs of repeated work, within the same model and for similar tasks. A smaller context can cost more in total if the agent has to compact more often or look things up again. Session files do not say whether a task succeeded, so that needs a separate check.

Check whether an outlier changes the result before removing it. Run the comparison again with `--exclude` and report both versions.

## Interface and privacy

The Rust `ReflectOptions` fields are `harness` (`Harness::Omp` by default, or `Harness::ClaudeCode`), `sessions` (optional path), `exclude` (vector of names), `last` (optional duration string), `large_output_bytes`, `context_threshold` (optional tokens), `group_by` (vector of dimensions), `show_sources` and an optional `now_ms` end time in epoch milliseconds for reproducible windows. Use `Default::default()` for omitted fields. JSON keeps camelCase keys. See [the CLI](../README.md) for defaults. Supply an explicit directory in scripts to avoid accidental selection. The library rejects invalid inputs with `InputError`. Inspect coverage on every successful return.

Report schema 1 is provisional. It includes `harness` (`"omp"` or `"claude-code"`, directly after `schemaVersion`), `window` (UTC bounds or null), `largeOutputBytes`, `scan`, `summary`, `usage` per field as `{sum, reported}` (null sum if absent), `requests`, `diagnostics`, `findings` and `suggestions` keyed by finding kind. `requests` holds `main`, `side`, `sideByPurpose` and `compactions`. Each set of statistics is `{requests, measured, context, recordedCost}`, where `context` is null if nothing was measured. `contextThreshold`, `overThreshold` and `groups` appear only when requested. In `groups.rows`, `compactions` is always a number. It was null under model grouping before compactions were counted by model. Grouping by model adds recorded provider and model names, which can identify a private deployment. A finding for repeated reads or recurring errors contains `session` and `evidence` with call and result line numbers. Large outputs carry `session`, `result` and `bytes`. `scan.copied`, `diagnostics.copiedEntriesSkipped`, `diagnostics.scriptCallsSkipped` ([Claude Code only](claude-code.md#tools)) and `diagnostics.unpricedSessions` ([Claude Code only](claude-code.md#session-cost)) appear only when nonzero. `sessionCost` in `requests` and in group rows appears only when a harness saved one. `summary.repeatedReadsSameContent` and `summary.repeatedReadsChanged` split the repeats, and any remainder was not comparable. A repeated read's pair carries `sameContent` when it could be compared with the previous one. Text shows the top three per kind and up to four pairs each, listing repeated reads with the most same-content repeats first. JSON keeps all evidence.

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
- The same steps apply to Claude Code with `--harness claude-code`. Record the Claude Code version and any record that differs from the [format notes](claude-code.md), reproduced with invented data.
