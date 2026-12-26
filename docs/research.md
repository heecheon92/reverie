# What can Reverie borrow?

**Recommendation for Observe** — read existing Oh My Pi (OMP) records through a small local adapter. Keep a way to find the original evidence. Leave the agent, its configuration and its session store alone. None of the eight projects below documents a standalone, read-only OMP retrospective that would justify adopting its runtime for v0.1.

This is a source review of the references in [the project brief, §13](../PROJECT_CONTEXT.md). The links pin the revisions inspected. I checked each project's README and root license, plus the linked implementation details for the two closest projects. I did not run their code or reproduce their performance claims. No upstream code or datasets were imported.

## Two close alternatives

### Extend [Retro-Harness (RHO)](https://github.com/wbopan/retro-harness/tree/2045f294813d52db7a9abbbec3b7719934de0c3f) · MIT

RHO selects diverse tasks from prior trajectories, attempts them repeatedly and uses the agent's own pairwise preferences to rank proposed changes. Its [Codex workflow](https://github.com/wbopan/retro-harness/blob/2045f294813d52db7a9abbbec3b7719934de0c3f/codex/retrospection.py#L203-L226) checks the working directory in rollout metadata, skips small and recently modified files, then favors the largest sessions. This is useful for finding rich examples. It can skew a report on typical behavior by omitting quick successes and short failures.

[Selection and application](https://github.com/wbopan/retro-harness/blob/2045f294813d52db7a9abbbec3b7719934de0c3f/codex/retrospection.py#L592-L635) can fall back to comparing harnesses when replay is infeasible. A positive mean preference can trigger a live update unless explicitly disabled. Extending this workflow would bring in agent execution, judgment and deployment before Reverie needs any of them.

**Borrow now** — distinguish selection from analysis and make the scope of the evidence visible. **Revisit for experiments** — compare diverse sampling against a simple random baseline. Label preference as a hypothesis signal. Require independently checked outcomes to claim improvement and separate permission to deploy.

### Build on [Meta-Harness Studio](https://github.com/engn-dev/meta-harness-studio/tree/0888b25c9ba50614f09e6fb3c1eb55eab9069503) · MIT

Studio projects a shared configuration into native agent files. Its [registry](https://github.com/engn-dev/meta-harness-studio/blob/0888b25c9ba50614f09e6fb3c1eb55eab9069503/src/targets/registry.ts) includes Pi. That alone does not establish OMP session compatibility. Its [variant store](https://github.com/engn-dev/meta-harness-studio/blob/0888b25c9ba50614f09e6fb3c1eb55eab9069503/src/optimize/store.ts) keeps snapshots, lineage, scores, diagnostics and raw task logs. Copying those logs by default would enlarge the privacy boundary of a personal observer.

Its [offline evaluator](https://github.com/engn-dev/meta-harness-studio/blob/0888b25c9ba50614f09e6fb3c1eb55eab9069503/src/optimize/evaluate.ts) estimates instruction tokens from character count. Its [Pareto comparison](https://github.com/engn-dev/meta-harness-studio/blob/0888b25c9ba50614f09e6fb3c1eb55eab9069503/src/optimize/pareto.ts) substitutes zero for absent objectives. Applied to incomplete historical traces, that could make a run with unknown cost appear cheapest.

**Borrow now** — isolate runtime-specific assumptions, distinguish measured usage from proxies and preserve unknown values. **Revisit for multiple runtimes** — compare native projections and capability reporting before designing shared configuration. Only rank candidates on comparable evidence.

## Other references by next decision

| Decision | Inspected source and root license | Takeaway |
| --- | --- | --- |
| How to build a personal benchmark | [Personal Agent Benchmark](https://github.com/treygoff24/personal-agent-benchmark/tree/4e52657f6743254e82ef535194cc1f8952001fef) · MIT with separate fixture terms | Repeats real tasks, uses hidden regression tests and documents corrections for environment blocks and grader errors. Record exclusions and denominators alongside scores. Build private fixtures with permission. |
| How to compare runtimes | [Harness Arena](https://github.com/danaug23/harness-arena/tree/95ba6d84ae4b2b3f609d77073ad7d70e66d6d91b) · Apache-2.0 | Runs OMP, Codex CLI and Claude Code among others against a common model on Harbor benchmarks. Match model, task set and judge roles. Its containerized runner adds little to historical reporting. |
| How to propose changes | [Airbnb Agent Harness Optimizer](https://github.com/airbnb/agent-harness-optimizer/tree/0d7652b42296c8df07532fa3787fc956250741e7) · Apache-2.0 | Separates proposer and evaluated agent. Tracks changes to system prompts and executable tool middleware. Compare changes to each independently before combining them. |
| How to test harness search | [Stanford Meta-Harness](https://github.com/stanford-iris-lab/meta-harness/tree/58628b7db8421af94e1cb1b23bb743e8451b200b) · MIT | Searches over code around a fixed model. The template includes an offline mock proposer. Evaluate it as a baseline for Somnia once a controlled verifier exists. |
| When to introduce evolutionary search | [GEPA](https://github.com/gepa-ai/gepa/tree/a1c0d0339aaac1b547448c3b7f0aa7eab63ecc47) · MIT | Uses trace feedback to mutate textual artifacts and retain alternatives across competing objectives. Compare with simple proposals under equal budgets before adding an optimizer. Any model access to traces needs explicit consent. |
| How to bound candidate edits | [SuperagenticAI Metaharness](https://github.com/SuperagenticAI/metaharness/tree/b8deaf6ba62cd2acac4b0a5b30f9f2d1c21ef71f) · FSL-1.1-ALv2 | Its Python library records environment snapshots and supports declared write scopes. Study those controls before experimenting with executable changes. Keep verification and approval outside candidate control. |

## Before adopting code or data

Recheck the exact version, dependency terms, attribution and distribution requirements. [Personal Agent Benchmark's license](https://github.com/treygoff24/personal-agent-benchmark/blob/4e52657f6743254e82ef535194cc1f8952001fef/LICENSE) calls out separate project licenses for initial states. [SuperagenticAI's license](https://github.com/SuperagenticAI/metaharness/blob/b8deaf6ba62cd2acac4b0a5b30f9f2d1c21ef71f/LICENSE) restricts competing commercial uses and grants Apache-2.0 terms on the second anniversary of availability of each version. Check the applicable date and intended use before considering that source-available implementation. No license choice for Reverie follows from this survey.
