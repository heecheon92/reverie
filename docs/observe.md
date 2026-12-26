# Observe reference

## What enters a report

The CLI delegates to `reflect(options)` in [src/index.ts](../src/index.ts). It returns a promise for the same report that `--json` serializes. The analysis uses no network or storage outside the selected history. `formatReport(report)` renders the text view. The package is private and under development.

1. [Discovery](../src/discover.ts) selects one root. Explicit `--sessions` wins. Otherwise the usual root is `~/.omp/agent/sessions`. Discovery considers `OMP_PROFILE` (then `PI_PROFILE`), `PI_CONFIG_DIR`, the default profile's `PI_CODING_AGENT_DIR` and existing Linux/macOS `XDG_DATA_HOME/omp` profile directories. It does not load OMP, source environment files or search other accounts. Specify the exact path for custom storage layouts.
2. For a directory, select regular `.jsonl` files directly inside it and one directory down, in relative path order. Skip a child directory named after the stem of a sibling journal and skip symlink entries. Choose a single file to inspect a child explicitly. Use trusted local directories. Symlink checks do not protect against a hostile process replacing parent paths during the scan.
3. Apply `--exclude` before opening session files. Use exact, case-sensitive names relative to this root, with forward slashes. For example, `--exclude project-a --exclude project-b/one.jsonl` skips a directory and a file. Use the basename for a single file. No globs, trailing slashes or traversal. Every distinct exclusion must match a selectable entry. Each excluded directory counts once. A time filter still requires reading the selected files.
4. [The OMP reader](../src/omp.ts) streams UTF-8 JSONL, optionally starting with a v1 title slot. It requires a session header with a nonempty ID, accepting absent or numeric 1–3 versions. A second header, unknown version or missing declared inheritance boundary rejects the file. Other malformed data and lines over 16 MiB are counted and skipped where possible. A truncated final entry can appear while OMP is writing. Retry against a stable file.
5. Each journal with selected activity counts as a session. Read all recorded branches in file order, skipping the copied prefix through `inheritedThroughEntryId` when present. There is no active-leaf reconstruction, deduplication across files or subagent rollup. Forks, copied journals and imported records can overlap. A parent warning calls attention to that risk. No blob, artifact, custom database or linked location is opened.
6. Activity means a message or auxiliary model usage record. `--last 7d` includes both endpoints of the preceding 168 hours using entry timestamps, falling back to message timestamps when absent. Supported values are timezone-qualified ISO dates with time or epoch milliseconds. Undated activity counts only without a window. Older calls and later results can fall on opposite sides of the window. Neither file mtime nor session creation time is a filter.

## How to interpret a finding

[Analysis](../src/analyze.ts) pairs a result to a preceding outstanding assistant tool call in the same selection by ID and tool name. Multiple open calls with the same ID are ambiguous. Unmatched calls and results remain visible in coverage. Parallel calls can share a call line. Every reference is a one-based physical JSONL line including titles and blank lines.

| Finding | Evidence and unit | Possible explanation to check |
| --- | --- | --- |
| Repeated read | Group paired successful `read` requests with the same scalar argument map, including literal path, range and limits. Count occurrences after the first per group. Skip nested arguments and paths with a URI scheme followed by `://`. | File changes, different branches or lost context can justify rereading. Paths are never resolved. Aliases and different selectors can hide overlap. A read may target a directory. |
| Recurring bash error | Group at least two paired `bash` errors by exact command and optional working directory within a session. Count groups. The same command with a different timeout can still match. | Check for an intentional failing test, a diagnostic exit status or a retry after edits. An OMP error can also describe interruption before an outcome was known. |
| Large output | Sum UTF-8 bytes of stored inline text blocks per tool result. Flag each total at or above the configured threshold, even without a paired call. Exclude images, details and sidecars. | A long diagnostic may be essential. Clipping and compaction can hide larger originals. Byte size is neither a token measurement nor a saving. |

The summary counts successful read results and recorded bash errors even if the call is unavailable. An explicit `isError: false` indicates success. A true flag or an integer nonzero bash exit code indicates a tool error. A marked bash timeout takes precedence and counts separately. Missing outcomes are unknown. Commands entered by the user as `bashExecution` messages never count as agent calls.

**Token coverage.** For each field, sum nonnegative safe integer counters across assistant messages and auxiliary `model_usage` records together. The denominator is the number of those records in scope. A missing field contributes no observation. Zero is retained. A partial sum describes only reporting records. Never reconstruct `totalTokens` from components. OMP or a provider may already have estimated or filled values. Compare only compatible accounting conventions. These figures cannot establish billing, full context, success or savings.

## Interface and privacy

The `ReflectOptions` fields are `sessions`, `exclude` (array), `last`, `largeOutputBytes`, `showSources`, and an optional `now` Date for reproducible windows. All are optional. See [the CLI](../README.md) for defaults. Supply an explicit directory in scripts to avoid accidental selection. The library rejects invalid inputs with `InputError`. Inspect coverage on every successful return.

Report schema 1 is provisional. It includes `window` (UTC bounds or null), `largeOutputBytes`, `scan`, `summary`, `usage` per field as `{sum, reported}` (null sum if absent), `diagnostics`, `findings` and `suggestions` keyed by finding kind. A group contains `session` and `evidence` with call and result line numbers. Large outputs carry `session`, `result` and `bytes`. Text shows the top three per kind and up to four pairs each. JSON keeps all evidence.

Aliases such as `S2` refer to positions in the selected file list before parsing or filtering by time. They may change between runs. Use `--show-sources` to include the private `sources` map for analyzed sessions. Even a relative filename can contain a project path, timestamp or user-assigned title. Handle every report as private. The reader decodes full records transiently and keeps compact events for one file at a time, including temporary comparison digests. Memory also grows with file count and the number of findings. Reverie keeps no persistent index. Shell history, terminal scrollback and redirected files remain under the user's control.

CLI exit codes are 0 for a completed scan (including empty selections and partial coverage), 1 for analysis failure or when all discovered inputs are unreadable or rejected, and 2 for invalid options or source selection. A partial scan reports omissions. An all-rejected scan still prints its report.

## Local trial

The 20 initial tests passed on Linux with Node.js 22.22.0 and 24.22.3. They use invented fixtures and never download or search for personal sessions. In a separate local run, each of the two [upstream test histories](omp.md#independent-reference-counts) matched the independent counts. In combination, 821 of 845 calls had matched results. We observed 15 repeated reads, 27 recorded bash errors and 12 outputs at or above 16 KiB. Only 484 of 937 assistant messages supplied `totalTokens`. This is a compatibility check. No estimate of avoidable cost follows from it.

For the first personal trial on a machine that already has OMP history, select a representative project with permission. Run `node dist/cli.js reflect --sessions /path/to/project-directory --last 7d --show-sources` in the checkout. Keep the output local.

- Verify session selection against the intended profile. Explain skipped files and incomplete coverage. Record only nonsensitive aggregate counts and the OMP version.
- Inspect a few referenced lines privately. Check ranges, intervening edits, branch changes, expected failures and output truncation. Record useful leads, false positives and missed cases separately. Reproduce format problems with invented data.
- Identify one experiment worth considering or explain why none was supported. Record scan time and how hard evidence was to find. This is the decision point for refining Observe. No performance claim or automatic change follows from a finding.
