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
| Vendor neutrality | Isolate OMP details. Preserve native features and missing values. Distinguish portable ideas from changes that require a particular runtime. |
| Local first | Offline analysis works on one machine. Minimize data, permit narrow selection and define any retention, redaction and outbound processing policy before adding it. |
| Human authority | Present alternatives, costs, regressions and reasons. The developer can apply a subset, defer, ask for another experiment or reject everything. Permission to experiment does not authorize deployment. |
| Reversibility | Before applying anything, capture the baseline, candidate, conditions, results, exact change and tested restoration procedure. |
| Progressive complexity | Every milestone must justify its own maintenance burden. Keep the one-developer workflow useful even if development stops at Observe. |
| Self-improvement under independent control | Eventually study Reverie's own prompts, tools and workflows. Keep verification, permissions and approval independent of the optimizer. |

## Initial engineering proposals

These are **working defaults** exercised in the prototype. The owner can revise them. They imply no product licensing, hosting, runtime exclusivity or retention commitments.

1. **Use TypeScript and Node.js 22+ in one private package.** OMP exposes TypeScript types. A strict build makes normalized events and nullability visible across the CLI and library. Compiled JavaScript requires no runtime packages. The cost is a build step. Python's standard library would also handle JSONL well and may suit research tooling later. Rust could lower memory or startup cost at the price of more platform packaging. Reconsider with measured bottlenecks or an evaluation library that materially reduces work.
2. **Read existing JSONL directly and discard derived state on exit.** This works with old sessions and keeps line references. OMP's loader could supply branch fidelity but brings Bun and normalization behavior. Hooks would change the active setup and miss earlier sessions. SQLite would speed repeated queries but add another sensitive copy, migration, deletion and invalidation work. Revisit only after measuring real scan cost or identifying an unsupported storage need. See [the OMP investigation](omp.md).
3. **Prefer a few deterministic checks.** An identical successful read is easy to audit. A model might distinguish a necessary refresh from a wasteful one, at the cost of inference, nondeterminism and a new processing boundary. First learn which evidence the developer actually uses. Every heuristic should explain a plausible benign case and suggest a check.
4. **Use local line references with optional filenames.** Raw paths and commands would make reports quicker to interpret and much easier to leak. Hiding all evidence would make them hard to trust. Session aliases plus opt-in relative filenames trade an extra lookup for less exposure. Measure the effort to verify findings before exposing more detail.
5. **Keep the abstraction small.** One selection step, one OMP reader, one analysis pass, one report and two presentations. Use concrete types until another adapter reveals which concepts actually transfer. Avoid a registry or universal event schema based on speculation. The [research review](research.md) identifies techniques worth testing later and why existing frameworks add unnecessary scope today.

## Development sequence

| Stage | Useful outcome and condition for moving on |
| --- | --- |
| **v0.1 Observe · in development** | One read-only command finds credible leads in real OMP history. Complete the [local trial](observe.md#local-trial), check false positives and document unsupported cases. Stop here if this meets the need. |
| v0.2 Reflect | Evidence-linked proposals and inspectable diffs, with any LLM assistance explicitly chosen. Keep live files unchanged. |
| v0.3 Evaluate | Compare baseline and candidate in isolation against representative tasks with independent verification and recorded regressions. |
| v0.4 Distill | Extract recurring work into reviewable skills, scripts or tools. Test them against the original workflow. |
| v0.5 Generalize | Add Codex CLI, Claude Code or another runtime when useful. Document portable versus native behavior and accounting limits. |
| v0.6 Evolve | Introduce Somnia only after budgets, lineage, isolation and verification controls can be enforced. |
| v1.0 Continuous improvement | Scheduled, budgeted exploration with trade-off reports, selective human approval and reliable rollback. Desktop integration remains optional. |

The detailed capability lists and example commands in §11 of the project brief are possibilities. Future search should keep the model fixed where practical and record model version, tasks, environment, tools, repeated runs and full conditions. Separate search, validation and withheld final checks. Look for leakage, overfitting, noisy or biased judges, reward hacking and hidden regressions. Distinguish measured cost from estimates and compare provider counters only when definitions match. Put correctness, success and repeatability before tokens, latency or call counts. Offer workload-specific alternatives where no candidate dominates. Keep production resources inaccessible and cap experiments, runtime, tokens, money, concurrency and consecutive failures explicitly.
