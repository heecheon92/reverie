# Reverie

Local retrospectives for coding agents.

Reverie looks back at coding sessions to find changes worth testing in the agent's instructions, context, tools and workflow. The long-term aim is to improve the harness while keeping the model interchangeable and the developer in control.

**v0.1 · Observe** is a standalone native CLI and reusable Rust library for Oh My Pi (OMP) session files. It shows commands the shell could not find, repeated read requests, recurring bash tool errors, large inline outputs, reported token usage and context size per model request. Each finding points back to evidence in the original file. Analysis runs offline without an LLM, database, agent extension or running OMP process. `reflect` reads three harnesses: OMP, [Claude Code](#read-claude-code-sessions) and [Codex](#read-codex-sessions).

A second command, `reverie exposure`, estimates which stored content later requests kept carrying. It is an estimate from saved history, not a measurement of what was sent. It reads OMP sessions only.

## Try it with synthetic data

Build from the repository root with Rust 1.90+, Cargo and a C compiler, which the zstd library for compressed Codex sessions needs. No JavaScript or Python toolchain is required.

```sh
cargo build --locked --release
./target/release/reverie reflect --sessions tests/fixtures/demo.jsonl --large-output-bytes 100
cargo test --locked
```

Cargo downloads dependencies on the first build. To prepare for disconnected development, run `cargo fetch --locked` while connected, then use `--offline` with the Cargo commands. The binary itself works offline. On Windows the executable is `target\release\reverie.exe`.

The demo uses [eight invented records](tests/fixtures/demo.jsonl) and a 100-byte threshold so you can inspect all three patterns. A piece of its report reads

```text
Recurring bash errors
  2 occurrences in S1 · 3→4, 6→8
  Compare the first error with later attempts. If the cause persisted, try a prerequisite check before retrying.
```

Here the two tool calls on lines 3 and 6 both ran `npm test`. The results on lines 4 and 8 say the script is missing. The intervening read shows the package has a `check` script. A small experiment would be to check the available scripts before retrying. A real repository might have changed between attempts, so verify the context first.

## Reflect on your machine

Run the binary where your OMP history already lives. Use the executable built above or install it on your Cargo path with `cargo install --locked --path .`. Start with one file or project directory. Without `--sessions`, Reverie uses the OMP environment and typically reads under `~/.omp/agent/sessions`.

```sh
reverie reflect --sessions /path/to/session.jsonl
reverie reflect --last 7d
reverie reflect --sessions /path/to/project-directory --json
reverie reflect --last 28d --group-by week,model --context-threshold 200000
reverie reflect --last 28d --split-at 2026-03-02 --group-by model
reverie exposure --sessions /path/to/session.jsonl
reverie exposure --last 7d --json
reverie --help
```

Both commands accept the first five options. The other five belong to `reflect`. `exposure` rejects them, except `--harness omp`.

| Option | Effect |
| --- | --- |
| `--sessions PATH` | Choose one local file, project directory or sessions root. |
| `--exclude NAME` | Skip an exact relative file or project directory. Repeat as needed. A missed match stops analysis. |
| `--last 7d` | Select events within a rolling window, in days or hours. Default is all dates. |
| `--json` | Include every finding or element and structured coverage counts. |
| `--show-sources` | Include private relative filenames to map S numbers to files. |
| `--harness NAME` | `reflect` only. Whose sessions to read, `omp`, `claude-code` or `codex`. Default is `omp`. |
| `--large-output-bytes N` | `reflect` only. Flag inline text at or above N UTF-8 bytes. Default is 16,384. |
| `--context-threshold N` | `reflect` only. Also count requests whose context is above N tokens. There is no default, because a useful limit depends on the model and setup. |
| `--group-by LIST` | `reflect` only. Add request statistics by `week`, `session` or `model`. Join them with commas to combine, as in `week,model`. Grouping by model shows the recorded provider and model names. |
| `--split-at WHEN` | `reflect` only. Also split request statistics into before and after a change. A date such as `2026-03-02` means 00:00 UTC. A time needs its offset, as in `2026-03-02T09:00:00+09:00`. Works alone or with `--group-by`. |

**Read exposure as presence.** `reverie exposure` replays each session and adds up, for every stored piece of content, its size in each request that carried it. A small result that stayed for hundreds of requests can rank above a large one that soon left. A high number is a place to look, not proof of waste. [Context exposure](docs/exposure.md) defines the unit, the built-in check and what the estimate leaves out.

**Compare like with like.** The report separates the main agent's requests from side requests such as titles, recaps and compaction. Models differ in price and context size, so use `--group-by week,model` when comparing costs across weeks. Costs are OMP's estimates from catalog prices, not your bill. [Request statistics](docs/observe.md#request-statistics) defines every number.

**Compare before and after a change.** Weeks count back from the end of the report, so they rarely line up with the day you changed something. `--split-at` puts the boundary where the change was. For OMP the report also shows what subagents did [before their first edit](docs/observe.md#first-edit), a hint at how easily a new agent finds its way in the project.

**Watch the total when work moves to subagents.** Their requests have their own section and never enter the main numbers. A cheaper main session can hide a higher total, so check the total cost too. [Subagents](docs/observe.md#subagents) explains what is counted.

**Keep reports private.** Reverie reads selected files in memory. It never executes their contents, changes agent settings, saves a copy or sends data out. Both formats omit commands, read targets, conversations, tool output, IDs and filenames by default. Counts, line references and time windows can still reveal activity. See [scope and interpretation](docs/observe.md) before comparing results.

To save a report while working in this checkout, use the ignored `.reverie/` directory. Anywhere else, check that the destination is not tracked or synced.

```sh
mkdir -p .reverie
reverie reflect --last 7d --json > .reverie/report.json
```

## Read Claude Code sessions

OMP is the default. Add `--harness claude-code` to `reflect` to read Claude Code's transcripts instead. Without `--sessions`, Reverie reads `$CLAUDE_CONFIG_DIR/projects` if that variable is set and `~/.claude/projects` otherwise.

```sh
reverie reflect --harness claude-code --last 7d
reverie reflect --harness claude-code --sessions /path/to/project-directory --group-by week,model
```

Four things differ from an OMP report.

- **Cost is known per session, not per request.** Current Claude Code versions save a running total for each session, which the report shows as **Session cost**. It includes subagents and background requests. Like the cost in Claude Code's `/usage`, it is an estimate and not your bill. The cost of single requests is usually unavailable, and Reverie does not estimate it.
- **Side requests are incomplete.** Claude Code does not save its background requests for titles, suggestions and most other tasks, so the side count is a lower bound.
- **Tool calls inside a script are reported apart.** When Claude works through its REPL tool, the script gets the results of its calls, not the model. They stay out of the summary and have their own line, **Inside scripts**, and their own finding for a command that failed in two or more scripts of a session. Claude Code saves the output of a successful call inside a script empty, so sizes and repeated reads are not reported there.
- **`exposure` is not available.** `reverie exposure --harness claude-code` stops with `exposure reads OMP sessions only.`

Claude Code's transcript format is undocumented and can change with any release. The adapter has been checked against real sessions on one machine. [Reading Claude Code history](docs/claude-code.md) lists what is read, the source for each shape and what is missing.

## Read Codex sessions

Add `--harness codex` to `reflect` to read the sessions of OpenAI's Codex CLI. Without `--sessions`, Reverie reads `$CODEX_HOME` if that variable is set and `~/.codex` otherwise, current and archived sessions together.

```sh
reverie reflect --harness codex --last 7d
reverie reflect --harness codex --last 28d --group-by week,model
reverie reflect --harness codex --sessions ~/.codex/sessions/2026/12 --exclude 24
```

`--sessions` takes the Codex home, any folder inside it or one session file. `--exclude` takes a path relative to that root, a file or a folder. Old sessions that Codex has compressed to `.jsonl.zst` are read like the others.

Five things differ from an OMP report.

- **There is no cost.** Codex records none, and Reverie does not estimate it. Compare context and tokens instead.
- **Repeated reads are not reported.** Codex has no tool for reading files. The model reads with shell commands. Recurring command errors and large outputs are reported as usual.
- **Actions inside a script are reported apart.** Newer Codex versions work mostly through a script tool. Commands a script runs return to the script, not the model. They stay out of the summary and have their own line, **Inside scripts**, and their own finding for a command that failed in two or more scripts of a session. Not every Codex version records them, so these counts are lower bounds.
- **Side requests depend on the version.** Reviews, memory and similar tasks that Codex runs in a session file of their own count as side requests. The request that writes a compaction summary is recorded only by newer versions.
- **`exposure` is not available.** `reverie exposure --harness codex` stops with `exposure reads OMP sessions only.`

Subagents are found across the whole Codex home and reported in their own section. A subagent whose session was deleted or excluded cannot be counted, and the report says how many such files there are.

Codex's session files are its own storage and change between versions. The adapter was written from Codex's source at one commit and checked against real sessions on one machine. [Reading Codex history](docs/codex.md) lists what is read, the source for each shape and what is missing.

## Use the library

The same Cargo package exposes synchronous analysis and formatting. This example assumes the checkout as the working directory.

```rust
use reverie::{ReflectOptions, format_report, reflect};

fn main() -> Result<(), reverie::InputError> {
    let options = ReflectOptions {
        sessions: Some("tests/fixtures/demo.jsonl".into()),
        large_output_bytes: 100,
        ..Default::default()
    };
    let report = reflect(&options)?;
    println!("{}", format_report(&report));
    Ok(())
}
```

For callers in other languages, use the CLI with `--json`. The [migration record](docs/decisions.md#rust-first-core) explains the transition from the original TypeScript API.

## Project guide

- [Project context](PROJECT_CONTEXT.md) covers the motivation, philosophy, operating constraints and roadmap.
- [Agent guide](AGENTS.md) sets boundaries for contributors and future coding agents.
- [Decisions and roadmap](docs/decisions.md) explains the principles, working choices and gates for changing them.
- [Observe reference](docs/observe.md) defines the metrics, limitations and local validation procedure.
- [Context exposure reference](docs/exposure.md) defines the exposure estimate, how replay works and its known errors.
- [OMP source investigation](docs/omp.md), [Claude Code format notes](docs/claude-code.md), [Codex format notes](docs/codex.md) and [research comparison](docs/research.md) record the evidence behind the design.

The prototype has been checked against synthetic tests and two upstream OMP histories. The Claude Code and Codex adapters have each been checked against synthetic tests and against real sessions on one machine. Personal usefulness still needs a trial on the developer's own machine. Somnia, the proposed optimization engine, belongs to a later milestone.
