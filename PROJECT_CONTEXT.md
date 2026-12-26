# Reverie — Project Context & Vision

> **Turning yesterday's experience into tomorrow's intelligence.**

## 1. Project Overview

**Reverie** is a personal, vendor-neutral framework for continuously improving the effectiveness, efficiency, and reliability of AI agent harnesses through retrospective analysis, automated experimentation, and empirical evaluation.

The project explores a fundamental question.

> Can an AI agent become better at performing its work by systematically reflecting on its previous experiences, experimenting with alternative execution strategies, and improving the harness through which it operates?

Reverie aims to establish a continuous improvement loop around existing AI agents while keeping the underlying language models interchangeable.

The project's primary focus is the software engineering workflow, particularly terminal-based coding agents such as:

- Oh My Pi (OMP)
- OpenAI Codex CLI
- Anthropic Claude Code

The architecture should eventually accommodate other agent runtimes, custom agent frameworks, and locally hosted language models.

**Project name:** Reverie

**Internal codename for the autonomous optimization engine:** Somnia

**Initial product form:** Local-first CLI and reusable library

**Development stage:** v0.1 Observe, experimental

---

## 2. Origin and Motivation

The initial idea emerged from an observation about temporary usage promotions offered by AI model providers.

During certain promotional periods, providers occasionally increase usage limits, reset quotas, or offer additional inference capacity.

This creates an interesting engineering opportunity.

Instead of consuming temporary inference capacity exclusively on immediate development tasks, could we invest that capacity in improvements that continue to provide value after the promotion ends?

Examples include:

- Application performance optimization
- Build time reduction
- Automated testing infrastructure
- Development tooling
- Reusable agent skills
- Evaluation datasets
- Agent harness optimization

Among these possibilities, agent harness optimization presents a particularly compelling opportunity because improvements can benefit every subsequent development task.

For example, if an agent can accomplish the same task with fewer unnecessary context retrievals, fewer redundant tool calls, and a higher success rate, the benefits persist across future sessions.

This led to the broader concept behind Reverie.

> Use available intelligence today to improve the infrastructure through which future intelligence operates.

Although temporary inference promotions inspired the project, Reverie's long-term purpose extends far beyond promotional periods.

It should eventually become a continuous improvement system capable of learning from everyday agent usage.

---

## 3. Operating context

A developer may work across several independent repositories and concurrent terminal sessions, choosing OMP, Codex CLI or Claude Code according to task, model availability and native capabilities. The workflow should still be useful with one agent. Preserve direct control over context, orchestration, delegation, model routing, local inference, programmatic tool calls, memory and evaluation.

Two possible integration scenarios illustrate the boundaries.

- A desktop companion could coordinate agents through OMP, Codex App Server, Claude Agent SDK or OpenAI Agents SDK adapters. Reverie should also run independently of any graphical application.
- An on-premises analysis and reporting agent might have constrained local inference capacity and strict privacy requirements. Real traces require explicit permission and must stay within their processing boundary.

These are possible evaluation scenarios. Neither system is required to run Reverie.

---

## 4. Core Problem

Modern AI coding agents repeatedly perform expensive operations during everyday development.

Common examples include:

- Rediscovering repository structure
- Reading the same files multiple times
- Retrieving irrelevant context
- Producing excessively large tool outputs
- Repeating unsuccessful implementation strategies
- Performing unnecessary tool calls
- Misunderstanding project conventions
- Inefficiently delegating work to subagents
- Applying unsuitable verification strategies
- Failing to reuse previously acquired knowledge

Many of these inefficiencies originate from the interaction between the model, its tools, its instructions, its available context, and its execution environment.

Improvements in foundation models may reduce some of these problems. Significant opportunities also exist in the surrounding software infrastructure.

Reverie should make these opportunities observable, measurable, and actionable.

---

## 5. Foundational Concepts

### 5.1 Agent Harness

An agent harness is the surrounding software infrastructure that determines how a language model interacts with its environment and performs tasks.

It may include:

- System instructions
- Project-specific instructions
- Context construction
- Tool definitions
- Tool execution
- Tool result processing
- Retrieval strategies
- Memory management
- Context compaction
- Task decomposition
- Subagent delegation
- Retry policies
- Verification strategies
- Termination conditions

These components collectively influence the agent's effective capabilities.

### 5.2 Meta-Harness

A meta-harness is a higher-level system that analyzes, generates, evaluates, and improves agent harnesses.

The central idea is to treat the harness itself as an optimization target.

A meta-agent can inspect previous implementations, execution traces, evaluation results, and observed failure patterns to generate new candidate harnesses.

These candidates can then be evaluated under controlled conditions.

Where practical, the underlying model should remain fixed during individual optimization experiments so that observed improvements can be attributed to harness changes.

### 5.3 Retrospective Harness Optimization

Everyday agent usage generates a substantial amount of potentially valuable experience.

This includes:

- User requests
- Agent responses
- Tool calls
- Tool results
- Failed approaches
- Successful solutions
- User corrections
- Execution durations
- Token consumption
- Verification outcomes

Reverie should explore how these existing execution trajectories can be transformed into actionable improvements.

This is particularly valuable because manually constructing comprehensive benchmark datasets is expensive.

Historical sessions can help identify recurring problems, generate evaluation tasks, and guide optimization experiments.

Historical sessions must be treated as observations of agent behavior. A previous successful outcome does not automatically establish that every step taken during the session was correct or necessary.

### 5.4 Sleep-Time Optimization

Reverie is conceptually inspired by the relationship between experience, reflection, and memory consolidation.

During active development, agents accumulate experience.

During idle periods, Reverie may revisit those experiences, identify inefficiencies, explore alternative approaches, and evaluate potential improvements.

The autonomous optimization subsystem is internally named **Somnia**.

Somnia is a software engineering abstraction inspired by sleep-time learning and retrospective computation. The biological analogy serves as a design metaphor.

---

## 6. Long-Term Vision

Imagine the following interaction.

The developer has been using several coding agents throughout the week.

Reverie analyzes the accumulated sessions and discovers that a significant portion of context consumption originates from repeated repository exploration and redundant file reads.

It generates several candidate improvements:

1. A repository structure index.
2. A task-aware context retrieval strategy.
3. A reusable project-specific skill.
4. A structured tool output summarizer.
5. A modified agent instruction set.

Reverie then evaluates these candidates against representative development tasks.

The following is an illustrative example of a future optimization report.

| Metric | Baseline | Candidate 17 | Candidate 32 |
|---|---:|---:|---:|
| Task success rate | 84% | 86% | 89% |
| Average input tokens | 94,000 | 63,000 | 57,000 |
| Average tool calls | 38 | 29 | 24 |
| Average execution time | 213s | 182s | 158s |
| Redundant file reads | 14 | 6 | 3 |

Reverie presents its findings to the developer.

It explains which changes contributed to the improvement, where regressions occurred, and which configuration is recommended for each workload.

The developer may then:

- Apply the recommended improvements.
- Apply improvements selectively.
- Request additional experiments.
- Inspect candidate implementations.
- Reject the proposed changes.
- Restore a previous configuration.

The entire process should be transparent, reproducible, and reversible.

---

## 7. Design Philosophy

### 7.1 Experience Should Accumulate Value

Every meaningful agent interaction should have the potential to improve future interactions.

A completed task may produce more than its immediate deliverable.

It may also produce:

- A reusable solution
- A new skill
- A benchmark task
- A failure pattern
- A better tool
- A more efficient workflow

Reverie should help preserve and compound this value.

### 7.2 Empirical Improvement Over Assumptions

Optimization decisions should be supported by measurable evidence whenever possible.

For example, shorter prompts do not necessarily produce better outcomes. More tools do not necessarily improve capability. Additional subagents do not necessarily improve productivity.

Reverie should provide the infrastructure to investigate these questions experimentally.

Correctness and task success should remain primary considerations throughout optimization.

### 7.3 Vendor Neutrality

Reverie should avoid unnecessary coupling to any specific:

- Model provider
- Agent runtime
- Inference API
- Subscription plan
- Operating system
- Cloud infrastructure provider

Provider-specific behavior should be isolated behind well-defined adapters.

Native capabilities should remain accessible where useful. The common abstraction should accommodate runtime-specific extensions without forcing every agent into an artificially identical execution model.

### 7.4 Local-First Architecture

Reverie should be useful on a developer's personal machine without requiring a dedicated server or external database.

A local-first architecture is particularly important because agent execution traces may contain proprietary source code, private conversations, confidential project information, and sensitive operational data.

The system should support:

- Local storage
- Offline analysis where practical
- Configurable retention
- Selective session collection
- Sensitive data filtering
- Explicit external processing boundaries

Cloud infrastructure may be introduced later when justified by concrete requirements.

### 7.5 Human Decision-Making Authority

Reverie should preserve the developer's ability to make meaningful decisions.

When multiple viable optimization strategies exist, the system should provide:

- Available alternatives
- Measured improvements
- Known regressions
- Relevant trade-offs
- A recommended option
- The reasoning behind that recommendation

Autonomous experimentation and autonomous deployment should be treated as separate capabilities.

The system may eventually receive permission to perform extensive experiments independently while requiring approval before modifying the developer's active environment.

### 7.6 Reversibility

Every applied optimization should be versioned and reversible.

The system should preserve:

- Previous configurations
- Candidate implementations
- Experiment results
- Evaluation conditions
- Applied changes
- Rollback information

An unsuccessful optimization should be recoverable without manual reconstruction of the previous environment.

### 7.7 Progressive Complexity

One maintainer should be able to sustain Reverie alongside other work.

Project sustainability is a first-class design constraint.

Each development milestone should provide independent practical value.

Avoid introducing infrastructure, abstractions, dependencies, or distributed systems in anticipation of hypothetical future requirements.

A small, reliable system that is actively used is preferable to an ambitious architecture that becomes difficult to maintain.

### 7.8 Self-Hosting and Recursive Improvement

Reverie should eventually be capable of participating in its own development and improvement.

Potential optimization targets include:

- Its own analysis prompts
- Its candidate generation strategies
- Its execution adapters
- Its evaluation scheduling
- Its context retrieval strategies
- Its development workflows
- Its own agent-facing tools

This creates an opportunity for recursive improvement.

Evaluation integrity, permission boundaries, and approval policies must remain independently controlled.

---

## 8. Conceptual Architecture

The following architecture represents a possible long-term direction. It is intentionally provisional.

```mermaid
flowchart TD
    U[Developer] --> A[Existing Coding Agents]

    A --> B[Session Collector]
    B --> C[Trace Normalizer]
    C --> D[(Experience Store)]

    D --> E[Retrospective Analyzer]
    E --> F[Improvement Hypotheses]

    F --> G[Somnia Optimization Engine]
    G --> H[Candidate Generator]
    H --> I[Evaluation Runner]

    I --> J[Independent Verifier]
    J --> K[(Experiment History)]

    K --> G
    K --> L[Recommendation Engine]

    L --> M[Human Review]
    M --> N[Configuration Manager]
    N --> A
```

### 8.1 Session Collector

Collect execution records from supported agent runtimes.

The initial implementation should prioritize existing local session formats wherever possible.

Potential data sources include:

- Agent session files
- Structured CLI output
- Agent lifecycle events
- Extension hooks
- Execution logs
- Git history

The system should avoid requiring users to change their existing development workflows unnecessarily.

### 8.2 Trace Normalizer

Convert provider-specific execution records into a common internal representation.

Possible normalized entities include:

- Session
- Task
- Turn
- Message
- Tool call
- Tool result
- File operation
- Model usage
- Verification outcome
- User intervention

Preserve original records where appropriate to support future analysis.

Missing provider-specific data should remain explicitly unavailable rather than being silently fabricated or interpreted as zero.

### 8.3 Experience Store

Maintain historical information required for retrospective analysis and experimentation.

Potential storage choices include:

- JSONL
- SQLite
- Local filesystem artifacts

A simple storage model is preferred initially.

### 8.4 Retrospective Analyzer

Identify patterns and opportunities for improvement from historical sessions.

Potential analysis targets include:

- Redundant context retrieval
- Repeated file reads
- Large tool outputs
- Repeated failed commands
- Inefficient task decomposition
- Common user corrections
- Missing reusable skills
- Repeated temporary scripts
- Verification failures
- Unnecessary model invocations

Initial analysis may combine deterministic heuristics with optional LLM-assisted interpretation.

### 8.5 Somnia

Somnia is the provisional name for Reverie's autonomous optimization engine.

Its eventual responsibilities may include:

- Selecting representative historical tasks
- Generating optimization hypotheses
- Producing candidate harness modifications
- Scheduling experiments
- Evaluating competing implementations
- Learning from unsuccessful candidates
- Identifying promising optimization strategies

Somnia should be capable of operating within explicit resource budgets.

### 8.6 Candidate Generator

Generate alternative implementations of configurable harness components.

Examples include:

- Revised `AGENTS.md` files
- Revised `CLAUDE.md` files
- New agent skills
- Context providers
- Helper scripts
- Tool descriptions
- Tool result processors
- OMP extensions
- Retrieval algorithms
- Agent execution strategies

Each candidate should have a recorded hypothesis describing the expected improvement and potential trade-offs.

### 8.7 Evaluation Runner

Execute candidate harnesses against representative tasks in controlled environments.

Potential execution environments include temporary repository snapshots, Git worktrees, and isolated containers.

The evaluation runner should support reproducible configuration, controlled concurrency, timeouts, and execution budgets.

### 8.8 Independent Verifier

Evaluate task outcomes independently of the candidate harness.

Possible verification mechanisms include:

- Unit tests
- Integration tests
- End-to-end tests
- Type checking
- Build verification
- Static analysis
- Deterministic assertions
- Human review
- LLM-assisted evaluation where appropriate

Candidate implementations must not be allowed to redefine their own success criteria.

### 8.9 Recommendation Engine

Compare evaluated candidates across multiple objectives and present meaningful alternatives.

The system should eventually support Pareto-efficient candidate selection, allowing different operating profiles such as:

- Economy
- Balanced
- Maximum reliability

The developer should retain the ability to inspect and select individual improvements.

---

## 9. Optimization Targets

Reverie should eventually explore improvements across several dimensions.

| Category | Potential Optimization Targets |
|---|---|
| Instructions | System prompts, AGENTS.md, CLAUDE.md |
| Context | Retrieval, repository maps, context budgets |
| Tools | Tool schemas, descriptions, result processing |
| Skills | Skill generation, selection, refinement |
| Memory | Failure memory, reusable knowledge, retrieval |
| Execution | Retry strategies, planning, delegation |
| Verification | Test selection, validation procedures |
| Runtime | Extensions, middleware, harness-specific behavior |
| Efficiency | Token consumption, latency, tool calls |
| Reliability | Success rate, regressions, human intervention |

The project should distinguish between portable improvements that apply across multiple runtimes and runtime-specific improvements that depend on native integration capabilities.

---

## 10. Evaluation Principles

### Primary Metrics

- Task success rate
- Functional correctness
- Regression rate
- Reliability across repeated executions

### Secondary Metrics

- Input token consumption
- Output token consumption
- Cached token usage
- Execution duration
- Tool call count
- Redundant operations
- Human intervention frequency
- Estimated or measured inference cost

### Evaluation Integrity

Reverie should account for the following methodological concerns:

- Benchmark overfitting
- Evaluation data leakage
- Stochastic model behavior
- Provider-specific token accounting
- Model version changes
- Environmental differences
- Biased LLM-based evaluation
- Incorrectly attributed improvements
- Reward hacking
- Hidden regressions

Where practical, experiments should separate search tasks, validation tasks, and final holdout tasks.

Candidate evaluation should use comparable execution conditions.

The optimizer should never receive unrestricted access to final evaluation answers or the mechanisms responsible for enforcing evaluation integrity.

Performance claims must distinguish measured results from estimates and hypotheses.

---

## 11. Proposed Development Roadmap

The following roadmap is intentionally incremental.

The immediate objective is to establish a useful and maintainable foundation.

### v0.1 — Observe

**Goal:** Understand how an existing agent behaves during everyday development.

Initial target runtime:

- Oh My Pi (OMP)

Potential capabilities:

- Discover existing OMP session records.
- Parse historical sessions.
- Normalize essential execution events.
- Calculate basic usage statistics where available.
- Detect repeated file reads.
- Identify unusually large tool outputs.
- Identify recurring failed commands.
- Generate a readable retrospective report.
- Suggest potential improvements.

Example CLI:

```bash
reverie reflect --last 7d
```

Example output:

```text
Reverie — Weekly Retrospective

Sessions analyzed        143
Tool calls             2,847
Repeated file reads      312
Failed commands           87

Potential improvements

1. Reduce repeated repository exploration.
2. Introduce structured type-check summaries.
3. Extract a reusable frontend verification skill.
```

All numbers above are illustrative.

#### Definition of Done

The developer can run a single local command against real OMP session history and receive a useful, evidence-backed report identifying opportunities for improvement.

The system operates in a read-only manner with respect to the developer's existing agent configuration.

No autonomous optimization engine, web dashboard, or external service is required for this milestone.

---

### v0.2 — Reflect

**Goal:** Transform observed inefficiencies into actionable improvement proposals.

Potential capabilities:

- LLM-assisted retrospective analysis
- Recurring failure classification
- Improvement hypothesis generation
- Project instruction recommendations
- AGENTS.md improvement proposals
- Human-readable configuration diffs
- Evidence references for each recommendation

Example CLI:

```bash
reverie reflect --project example
reverie suggest
reverie diff
```

All modifications remain reviewable proposals by default.

---

### v0.3 — Evaluate

**Goal:** Establish empirical evidence for proposed improvements.

Potential capabilities:

- Benchmark task definitions
- Baseline execution
- Candidate execution
- Isolated evaluation environments
- Deterministic verification
- Token and duration comparisons
- Experiment history
- Basic regression detection

Example CLI:

```bash
reverie benchmark baseline
reverie benchmark candidate-001
reverie compare baseline candidate-001
```

---

### v0.4 — Distill

**Goal:** Convert recurring experience into reusable capabilities.

Potential capabilities:

- Automatic skill proposal
- Reusable CLI generation
- Helper script extraction
- Failure pattern memory
- Skill evaluation
- Context optimization experiments

The system should identify opportunities to replace repeatedly generated ad hoc solutions with tested, reusable tools.

---

### v0.5 — Generalize

**Goal:** Extend the system across multiple agent runtimes.

Potential integrations:

- Codex CLI
- Claude Code
- Additional coding agents
- Custom agent harnesses

Potential capabilities:

- Cross-agent session normalization
- Shared evaluation suites
- Runtime-specific configuration adapters
- Comparative performance analysis
- Portable skill management

---

### v0.6 — Evolve

**Goal:** Introduce controlled optimization of executable harness components.

Potential capabilities:

- OMP extension generation
- Context provider optimization
- Tool output processing
- Retrieval strategy optimization
- Candidate lineage
- Automated hypothesis testing
- Multi-objective candidate selection

This milestone introduces the initial implementation of Somnia.

---

### v1.0 — Continuous Improvement

**Goal:** Establish a complete, reliable, and sustainable improvement loop.

Potential capabilities:

- Continuous experience collection
- Scheduled retrospective analysis
- Budget-aware optimization
- Autonomous experimentation
- Historical experiment analysis
- Pareto-efficient recommendations
- Human-approved deployment
- Configuration rollback
- Optional desktop companion integration

A possible future workflow:

```bash
reverie collect

reverie reflect --last 7d

reverie evolve --target omp --rounds 10

reverie compare

reverie apply candidate-032

reverie rollback
```

The CLI syntax is provisional and should evolve based on actual implementation experience.

---

## 12. Implementation policy

Rust is the primary language for Reverie. Build the CLI and reusable library from one Cargo package. Core development, tests and analysis work without Node.js, Bun, Python or a running agent. Preserve standalone distribution. Use synchronous file processing while it meets the workload. Revisit concurrency and storage only with a specific need.

Runtime-native extensions can be independent clients. For example, a TypeScript extension for OMP or Pi could use JSONL over a subprocess. Keep the extension thin and separately installable. Do not duplicate normalization or analysis. Experimental candidates can use the language most appropriate to their target. Research tooling and any future interfaces can choose their own runtimes without imposing them on the core.

See [current decisions](docs/decisions.md#rust-first-core) for rationale and the original behavioral reference.

Additional design preferences

- CLI-first interface
- Local-first execution
- Minimal operational dependencies
- Explicit data models
- Small, composable modules
- Structured machine-readable output
- Reproducible experiments
- Incremental extensibility
- Git-friendly configuration
- Straightforward installation and maintenance

A monorepo, separate services, plugin framework, web dashboard, or distributed execution system should only be introduced when justified by actual requirements.

---

## 13. Existing Research and Open-Source References

Several existing projects explore related problems.

The implementation agent should investigate these resources before independently implementing substantial overlapping functionality.

### Stanford Meta-Harness

https://github.com/stanford-iris-lab/meta-harness

The foundational research reference for automated search over executable agent harnesses.

Relevant concepts:

- Candidate harness generation
- Execution trace analysis
- Automated harness evolution
- Search history
- Fixed-model optimization

### Retro-Harness

https://github.com/wbopan/retro-harness

A particularly relevant reference for retrospective optimization using historical agent trajectories.

Relevant concepts:

- Historical session analysis
- Representative task selection
- Retrospective execution
- Label-free optimization
- Skill and instruction refinement

### Meta-Harness Studio

https://github.com/engn-dev/meta-harness-studio

A reference for portable harness configuration and multi-runtime optimization.

Relevant concepts:

- Shared harness configuration
- Runtime-specific projection
- Candidate snapshots
- Multi-objective evaluation
- Pareto-efficient selection

### Harness Arena

https://github.com/danaug23/harness-arena

A reference for evaluating multiple coding-agent harnesses under comparable model conditions.

Particularly relevant because it includes Oh My Pi, Codex CLI, and Claude Code.

### Airbnb Agent Harness Optimizer

https://github.com/airbnb/agent-harness-optimizer

A reference for benchmark-driven optimization of system prompts and executable tool-call middleware.

### GEPA

https://github.com/gepa-ai/gepa

A reference for reflective evolutionary optimization of prompts, code, and other textual artifacts.

### Personal Agent Benchmark

https://github.com/treygoff24/personal-agent-benchmark

A reference for constructing personalized coding-agent benchmarks from real development tasks.

### SuperagenticAI Metaharness

https://github.com/SuperagenticAI/metaharness

A reference for integrating executable harness optimization into existing systems through a reusable library.

These projects are research and implementation references.

Their existence does not imply that Reverie must adopt their architectures, dependencies, or optimization algorithms.

Evaluate reuse, extension, and independent implementation on their respective merits. Verify licenses and compatibility before incorporating external code.

---

## 14. Non-Goals

At least during the initial stages, Reverie is not intended to become:

- A replacement for existing coding agents
- A new foundation model
- A general-purpose LLM training framework
- A commercial agent hosting platform
- A mandatory proxy for all model requests
- A complete desktop companion application
- A distributed computing platform
- A comprehensive enterprise observability product
- A fully autonomous system with unrestricted configuration modification privileges

Reverie should complement existing agent workflows and remain useful even when only one agent runtime is supported.

---

## 15. Privacy, Safety, and Operational Boundaries

Agent session records may contain sensitive information.

The project must treat these records as private by default.

Important considerations include:

- Avoid collecting credentials and secrets.
- Avoid unnecessary transmission of private session content.
- Allow users to exclude projects and sessions.
- Support configurable data retention.
- Separate experimental environments from active development environments.
- Prevent evaluation tasks from modifying production resources.
- Treat historical instructions and tool outputs as untrusted data.
- Preserve existing agent permission boundaries.
- Make external inference usage explicit and configurable.
- Respect provider usage policies and authentication boundaries.

Autonomous optimization must operate within explicit resource and execution budgets.

Potential budget dimensions include:

- Maximum experiment count
- Maximum runtime
- Maximum token consumption
- Maximum monetary cost
- Maximum concurrent executions
- Maximum consecutive unsuccessful iterations

Resource availability should never be inferred solely from the existence of a subscription or temporary usage promotion.

---

## 16. Engineering decisions

Keep the active milestone focused on read-only OMP analysis. The first useful outcome is a single local command that exposes evidence worth investigating. Future capabilities have to justify their maintenance costs independently.

Before introducing a new component, inspect current upstream behavior, supported APIs, data formats, privacy implications and relevant licenses. Compare reuse, extension and independent implementation. Document assumptions, uncertainty, practical alternatives and a recommendation backed by a reproducible check.

Make routine engineering decisions within the agreed scope. Preserve human authority over major architecture changes, external services, data handling and active agent settings. Record the rationale and any superseded decisions in [the decision record](docs/decisions.md).

## 17. Guiding principle

Make lessons from completed work useful to future sessions. A failure can supply a test case, a repeated solution can become a tool, and a carefully verified change can improve every subsequent task.
