# Decisions and direction

## Authority and purpose

[Project context](../PROJECT_CONTEXT.md) describes the founding goals. This record separates commitments in the project brief from provisional implementation choices. New decisions should name the change, owner, evidence, alternatives, trade-offs and what would prompt another look. Keep superseded reasoning available.

**Turning yesterday's experience into tomorrow's intelligence.** Temporary inference promotions sparked a question about what would keep paying off after extra capacity expired. A better way to retrieve context or check a change could improve every later task. Regular work across multiple projects and terminals makes real sessions a valuable source of questions. Free capacity alone grants no permission to spend, collect or deploy.

A harness shapes how a model works through instructions, context, tools, memory, retries, delegation and verification. A meta-harness studies and improves those choices. Reverie starts with the evidence a developer already has. Somnia is the codename for eventual budgeted experimentation during idle periods. Sleep is a design analogy.

## Commitments carried forward from the discussion

| Principle | Consequence for a change |
| --- | --- |
| Experience accumulates value | Leave inspectable evidence, a test, a reusable capability or a better question. Preserve failures as well as successes. |
| Empirical improvement | Verify outcomes and regressions first. A smaller input, shorter run or higher preference score alone cannot justify a recommendation. |
| Vendor neutrality | Isolate each harness's details. Preserve native features and missing values. Distinguish portable ideas from changes that require a particular runtime. |
| Local first | Offline analysis works on one machine. Minimize data, permit narrow selection and define any retention, redaction and outbound processing policy before adding it. |
| Human authority | Present alternatives, costs, regressions and reasons. The developer can apply a subset, defer, ask for another experiment or reject everything. Permission to experiment does not authorize deployment. |
| Reversibility | Before applying anything, capture the baseline, candidate, conditions, results, exact change and tested restoration procedure. |
| Progressive complexity | Every milestone must justify its own maintenance burden. Keep the one-developer workflow useful even if development stops at Observe. |
| Self-improvement under independent control | Eventually study Reverie's own prompts, tools and workflows. Keep verification, permissions and approval independent of the optimizer. |

## Rust-first core

**Accepted by the project owner for v0.1.** Rust is the primary implementation language. One Cargo package builds a reusable library and a standalone CLI. All normalization, measurement and report generation live in Rust. The native executable runs without Cargo, Node.js, Bun, Python, a model or a database.

**Why now.** The TypeScript prototype had a small dependency footprint and fit the OMP extension ecosystem. Its file format, analysis and reporting used no live OMP APIs. That made the implementation portable at low cost while the public surface was small. Rust supports a native deployment model for local files and resource control. It also leaves room for incremental scans, local storage, concurrent experiments, child-process supervision, bounded background work and Rust desktop clients. These are design considerations. The migration makes no speed or memory claim and adds none of those services.

**Costs and alternatives.** Keeping Node.js would preserve the original asynchronous library interface and one portable JavaScript build. It would also require a runtime or bundled interpreter. Rust adds compile time, a crate dependency graph and a separate executable for each platform. A dual core would require keeping measurements and privacy behavior synchronized indefinitely. The synchronous Rust API replaces the JavaScript imports. External callers can consume schema 1 with `reverie reflect --json`. The original CLI contract is covered by [reference tests](../tests/baseline.rs).

**Boundaries.** Keep runtime-specific clients optional, independently installed and limited to native access and transport. JSON, JSONL, a subprocess or IPC can carry structured data. OMP and Pi extensions may use TypeScript. Python research, future TypeScript interfaces and candidate code in any suitable language remain outside core requirements. An optimization engine should be able to evaluate a candidate regardless of the language each uses.

**When to reconsider.** Each call is synchronous and reads files on several threads. A second independently released library could justify a workspace. A measured I/O bottleneck could justify async execution. Demonstrate the cost first. A persistent index would also require retention and deletion policies. Keep Tokio, SQLite, background services and plugin frameworks out of Observe.

## Implementation choices for Observe

1. **One native build.** Commit Cargo.lock. Serde and serde_json provide the schema and borrowed record fields. Chrono handles UTC conversion without its clock or timezone database. IndexMap preserves first-seen evidence order. SHA-256 comparison keys avoid retaining raw command and read arguments. Unix file opens use libc flags to reject symlink leaves. Temporary test directories use a dev-only dependency.
2. **Read existing JSONL directly and discard derived state on exit.** This works with old sessions and keeps line references. OMP's loader could supply branch fidelity but brings Bun and normalization behavior. Hooks would change the active setup and miss earlier sessions. SQLite would speed repeated queries but add another sensitive copy, migration, deletion and invalidation work. Revisit only after measuring real scan cost or identifying an unsupported storage need. See [the OMP investigation](omp.md).
3. **Prefer a few deterministic checks.** An identical successful read is easy to audit. A model might distinguish a necessary refresh from a wasteful one, at the cost of inference, nondeterminism and a new processing boundary. First learn which evidence the developer actually uses. Every heuristic should explain a plausible benign case and suggest a check.
4. **Use local line references with optional filenames.** Raw paths and commands would make reports quicker to interpret and much easier to leak. Hiding all evidence would make them hard to trust. Session aliases plus opt-in relative filenames trade an extra lookup for less exposure. Measure the effort to verify findings before exposing more detail.
5. **Keep the abstraction small.** Keep harness-specific reading behind [one boundary](#harness-boundary): two internal traits with four functions between them. The second adapter needed no plug-in registry, table of capabilities or universal event schema. Keep avoiding them until an adapter shows a need. The [research review](research.md) identifies techniques worth testing later and why existing frameworks add unnecessary scope today.
6. **Count copied entries once.** The first local trial found forks that copied their parent's history without declaring an inherited boundary, which substantially inflated every total. Reverie now skips an entry whose ID and timestamp were already counted from an earlier file. Skipping every session with a parent would lose the fork's new work, and matching IDs alone risks collisions between short IDs. The cost is one digest in memory per selected entry, and attribution that depends on file order. The same trial showed that OMP's intent label hid most repeated reads, so matching ignores it. Reconsider if OMP changes entry identity or starts declaring the boundary in every fork.
7. **Separate unchanged repeats from refreshes.** In the first local trial, most repeated reads returned different content, typically images that had changed between reads. Listing them together buried the useful leads, so each repeat is compared with the previous matching read and unchanged ones rank first. A digest is enough for this, so no content is kept. Comparing with any earlier read would mislabel a file that changed and changed back.
8. **Measure context per request, with main and side requests apart.** Requested by the project owner after a local trial. Dividing one combined token total by one kind of request gave a misleading average, and the most frequent side requests were not the expensive ones. Percentiles replace the average. Model names appear only when asked for, and side request purposes come from a fixed list, because both are text from the trace. The list needs an update when OMP adds a purpose. Until then the new one shows as `other`.
9. **Combine grouping dimensions.** A change in model mix can look like a change in cost, so week and model must be available together. One option that accepts a list costs little more than single dimensions. Tags for excluding experiments would need durable storage and are not planned, because `--exclude` already removes a session by name.
10. **Leave the context threshold to the developer.** A useful limit depends on the model, prices and setup. Reverie has no default and suggests none.
11. **Replay saved context instead of assuming it.** Treating everything before a request as its context is simple and wrong. In a local trial, estimates followed provider-reported tokens closely only when both compactions and recorded trims were applied. Ignoring trims was clearly wrong. Reproduce the rules that persisted records support and document the rest. Do not reimplement OMP's runtime. An independent audit later found rare cases the replay gets wrong. Following all of them more than doubled the OMP replay code and hardly changed a real result, so the simple ones were fixed and the others are listed as known errors. See [how replay works](exposure.md#how-replay-works).
12. **Give exposure its own command.** It has a different unit and needs a replay of each whole file, so `reflect` stays unchanged. There is no `--group-by` for it yet.
13. **Report bytes, not tokens.** Bytes per token varied strongly between model families in a local trial, so a conversion would add an error that depends on the model mix. Reverie also does not split reported tokens across elements.
14. **Leave out requests the replay cannot follow, and count them.** When a compaction is bound to one provider and another reads the session, OMP falls back to older history. Following that would need replay state that depends on the model. Reconsider if these requests become a large share.
15. **Measure the estimator now, with counts already in the journal.** The [built-in check](exposure.md#built-in-accuracy-check) needs no new collection. An OMP extension that observes real context stays a future, separate and opt-in decision, because new collection needs the owner's approval. [Future validation](exposure.md#future-validation) lists what it would compare.
16. **Report subagents beside the main numbers, not inside them.** Requested by the project owner. In a local trial subagents made several times as many requests as the main sessions, so a rule that moves work to them could look like a saving. A combined total alone would hide which side changed, and mixing their requests into the main percentiles would break comparison with earlier reports. The cost is reading many more files. Skipping files not modified since the window began keeps short windows quick. Patterns inside subagent sessions are not analyzed yet, because no question has needed them.
17. **Read files in parallel, combine them in order.** A week of real history took long enough to discourage use, with one core doing all the work. Files are now read on every core with standard library threads. Results are combined one at a time in path order, so timing cannot change a report. The cost is more memory while reading. Copied entries are now parsed before they are dropped, which also takes more processor time when a selection has many forks. No async runtime or dependency was needed.
18. **Add Claude Code as a second adapter, for `reflect` only.** Requested by the project owner. The [project context](../PROJECT_CONTEXT.md) expects work to move between OMP, Codex CLI and Claude Code, and the boundary had only been checked against descriptions of other formats. A working adapter tests it. Claude Code's documented interfaces do not cover this use: `/export` renders a transcript for a person, and hooks, `claude -p` output and the Agent SDK report a run as it happens. Past sessions with their usage exist only in the transcript files, whose format is internal and can change with any release. The cost is tracking that format from [limited sources](claude-code.md#sources). A local trial with the owner's permission compared it with a separate count of real sessions. The main numbers matched, and two mistakes that invented sessions could not reveal were [found and fixed](claude-code.md). The development sequence listed other runtimes under v0.5. Only this adapter has been brought forward. Reconsider the approach if Claude Code documents a stable format or a supported way to read past usage.
19. **Keep OMP the default harness.** Existing commands and scripts keep reading the same files without a new option. Reverie does not guess the harness from the files or read both at once, because the two count side requests and cost differently and one combined report would add numbers that are not comparable. Each reader rejects the other's files, so a wrong choice shows as rejected files instead of wrong numbers.
20. **Keep `exposure` for OMP only.** The estimate replays how the harness rebuilds the context of each request. For OMP those rules were read from its source and [checked against reported tokens](exposure.md#built-in-accuracy-check). Claude Code does not document how it rebuilds context after compaction or after clearing old tool results, and its current builds are compiled. A replay built on guesses would produce an estimate that looks like OMP's and means less. Replay is therefore a separate trait that only the OMP adapter implements, and `reverie exposure --harness claude-code` stops with an explanation. Reconsider when those rules are documented or can be observed.
21. **Report recorded cost only. Do not estimate prices.** Current Claude Code versions write no cost per request, so most Claude Code reports show it as unavailable. Filling the gap needs a price table for every model, cache duration and date, which goes stale and still would not match a bill under a subscription. It would also put an estimate by Reverie in a field that holds what the harness recorded. The cost of this choice is that Claude Code sessions can be compared by context and requests but rarely by cost. Tools that maintain price tables already exist for that question. The running total that current versions save per session is recorded and not estimated by Reverie, so it is reported on its own, as choice 23 explains. Reconsider estimates only with the owner's decision, and then as a separately named number.
22. **Count a compaction under the model whose conversation it shortened.** Compaction entries name no model, so rows grouped by model used to show no count. The question behind the count is whether a model, with its context size and settings, has to compact more often, which is a fact about the conversation. The model that wrote the summary can be a smaller model or a remote service that makes no main requests, and counting there would hide the compactions from the rows being compared. The rule is the model of the last measured main request before the compaction in the same file, or `unknown` without one. It is an inference. After a model switch, a compaction counts under the new model even if the old one filled the context. In JSON, `compactions` in a group row changed from null to a number under model grouping.
23. **Report the cost a harness saves per session as its own number.** Requested by the project owner. A local trial showed that Claude Code saves running totals, which is the only recorded cost for most of its sessions. They cover requests that no transcript shows, so adding them to `totalCost` or dividing them by requests would mix two different counts. `sessionCost` therefore stands alone and counts sessions instead of requests. Simply adding the last total of every session counts money twice when a fork continues the count of its original, so Reverie adds what each save contributed. That also allows grouping by week and model. The cost is precision: an amount is dated by when it was saved, and spending after the last save is missing. OMP records cost per request and saves no such totals, so its reports are unchanged.

The estimate of how long content stays in context, once a candidate here, is now `reverie exposure`. The [exposure reference](exposure.md) defines when an element enters and leaves context. Validation against observed context remains a candidate.

### Harness boundary

**Accepted by the project owner.** Reverie works with any model that a supported harness records. The code separates what depends on the harness from what does not, so another harness can be added without rewriting the analysis.

Two adapters exist. OMP is the default and serves both commands. Claude Code serves `reflect` only. Choices 18 to 20 above give the reasons.

| Part | Files | Responsibility |
| --- | --- | --- |
| Interface | [`src/adapter.rs`](../src/adapter.rs) | `Adapter`, the three functions every adapter provides for `reflect`, and `Replay`, the fourth, for a harness whose files say enough to rebuild context. Also what they must guarantee |
| OMP adapter | [`src/omp.rs`](../src/omp.rs), `src/omp/` | Find sessions and their subagents, parse them, classify requests and tools, and turn compactions and trims into context changes |
| Claude Code adapter | [`src/claude_code.rs`](../src/claude_code.rs) | Find sessions, subagents and side tasks, merge the lines of one response, and classify requests and tools. It does not implement `Replay`. See [the format notes](claude-code.md) |
| Shared file access | [`src/discover.rs`](../src/discover.rs), [`src/jsonl.rs`](../src/jsonl.rs), [`src/parallel.rs`](../src/parallel.rs) | Select session files in a root and its project folders, open a local JSONL file safely, read it line by line within a size limit, and read many files at once |
| Shared model | [`src/session.rs`](../src/session.rs), [`src/history.rs`](../src/history.rs) | What an adapter hands over: events and requests for `reflect`, a tree of context changes for `exposure` |
| Shared analysis | `src/analyze.rs`, `src/requests.rs`, `src/exposure.rs`, `src/report.rs`, `src/format.rs`, `src/format/` | Patterns, percentiles, groups, replay, exposure totals, reports |
| Entry points | [`src/lib.rs`](../src/lib.rs) | Choose the adapter in one place and connect it to the analysis. The only shared file that may name an adapter |

Context rules differ between harnesses, so an adapter applies its own and hands over the result. The shared replay only sees content added, changed, removed, summarized or cleared.

The interface was first checked against public descriptions of the Codex and Claude Code session formats. The Claude Code adapter has since been written against it. Codex is still untested. Three differences shaped it:

- **Counters have one fixed meaning.** Codex includes cached tokens in its input count, while OMP and Claude Code do not. Each adapter converts its counters to the definitions in `src/session.rs`. A counter that was not recorded stays unavailable and never becomes zero.
- **Adapters find subagents, shared code only receives them.** OMP and Claude Code keep them in a directory beside the session. Codex keeps them among ordinary sessions and names the parent in the file header.
- **Each file is read on its own.** An adapter reports a request once per file, even when the harness writes one response on several lines, as Claude Code does. Shared code then removes copies across files in a fixed order.

To add a harness, implement `Adapter`, and `Replay` if its files support it, then add it to the choice in `src/lib.rs`. Expect to revise the shared model. The second adapter changed it in three places: file selection moved out of the OMP adapter, replay became a separate trait, and a transcript found beside a session can be marked as one of the harness's own side tasks.

The second adapter settled one question. A user selects a harness with `--harness`, and a report names it in its `harness` field and in the title of the text view.

These remain open:

- Report wording and field names that still come from OMP, such as `bashErrors` and the suggestions.
- Whether `estimatorVersion` needs to identify the adapter's rules as well as the replay. It matters once a second harness can be replayed.
- How to show a number the harness provides only in part. Missing tokens and costs are unavailable, never zero. Claude Code's side requests are a lower bound, which the text report says in a sentence and the JSON report does not mark.
- Which numbers are comparable. Harnesses can count tokens, cost and side requests differently. Task success is not in the session files, so it needs separate evidence.

## Principles for analysis

These apply to Reverie's reports and to every experiment that uses them.

- **Check whether an outlier changes the result before removing it.** Unusual activity can be intended and can leave the result unchanged. Compare with and without it, report both, and keep it unless there is a reason beyond being unusual.
- **Separate compliance from outcome.** Showing that a setting took effect is not evidence that it helped. Fewer requests above a context limit confirm the limit. Whether the work became cheaper or better is a separate measurement.
- **Compare like with like.** Hold the model fixed, or group by it, before attributing a difference in cost or context to anything else.
- **State the unit and the denominator.** Every rate names what it counts, what it divides by and what is missing.
- **High exposure is evidence of accumulated presence, not of waste.** Content that stayed in context may have been needed the whole time. Check the evidence before changing anything.
- **Keep an estimate distinguishable from an observation.** A report names its method and estimator version, so a replayed number is never mistaken for a recorded one.
- **Missing information stays unknown.** It never becomes zero. An unmeasured size is reported as unknown and counted as unmeasured.
- **The accuracy of an estimator must itself be measurable.** Ship a check with the estimate, and say what the check cannot detect.

## Public project, private evidence

The repository is public, so anything committed is published, including its history. Personal experience guides the project without becoming part of it.

| Keep in the repository | Keep out of it |
| --- | --- |
| Analysis engine and evaluation code | Real session files and saved reports |
| Invented fixtures and their reference reports | Personal benchmark data and experiment records |
| General methods and algorithms | Excerpts from real projects |
| Example skills and configuration templates | Personal memory and usage statistics |

When a real session exposes a problem, reproduce it with invented data and describe the finding without the numbers. Git ignores `.jsonl`, `.json` and `.txt` files outside the named synthetic ones. That catches common mistakes but not every filename, so review the diff before each commit.

A home for private data outside the checkout, such as `~/.reverie/`, is a candidate for v0.2. It is undecided, because durable storage first needs retention and deletion rules.

## Development sequence

| Stage | Useful outcome and condition for moving on |
| --- | --- |
| **v0.1 Observe · in development** | Read-only commands find credible leads in real OMP history. `reflect` also reads Claude Code sessions, so far checked against invented ones only. Complete the [local trial](observe.md#local-trial), check false positives and document unsupported cases. Stop here if this meets the need. |
| v0.2 Reflect | Evidence-linked proposals and inspectable diffs, with any LLM assistance explicitly chosen. Keep live files unchanged. |
| v0.3 Evaluate | Compare baseline and candidate in isolation against representative tasks with independent verification and recorded regressions. |
| v0.4 Distill | Extract recurring work into reviewable skills, scripts or tools. Test them against the original workflow. |
| v0.5 Generalize | Add Codex CLI or another runtime when useful. The Claude Code adapter for `reflect` arrived during v0.1. What remains for it is a check against real sessions and a way to estimate exposure. Document portable versus native behavior and accounting limits. |
| v0.6 Evolve | Introduce Somnia only after budgets, lineage, isolation and verification controls can be enforced. |
| v1.0 Continuous improvement | Scheduled, budgeted exploration with trade-off reports, selective human approval and reliable rollback. Desktop integration remains optional. |

The detailed capability lists and example commands in §11 of the project brief are possibilities. Future search should keep the model fixed where practical and record model version, tasks, environment, tools, repeated runs and full conditions. Separate search, validation and withheld final checks. Look for leakage, overfitting, noisy or biased judges, reward hacking and hidden regressions. Distinguish measured cost from estimates and compare provider counters only when definitions match. Put correctness, success and repeatability before tokens, latency or call counts. Offer workload-specific alternatives where no candidate dominates. Keep production resources inaccessible and cap experiments, runtime, tokens, money, concurrency and consecutive failures explicitly.
