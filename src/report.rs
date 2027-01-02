//! Schema 1. Field and insertion order also preserve the reference CLI's pretty JSON.
use indexmap::IndexMap;
use serde::Serialize;

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub schema_version: u8,
    pub harness: Harness,
    pub window: Option<Window>,
    pub large_output_bytes: u64,
    pub scan: Scan,
    /// None when the selected sessions have no subagent files.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subagent_scan: Option<SubagentScan>,
    pub summary: Summary,
    /// None when the selected sessions have no actions inside scripts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scripts: Option<Scripts>,
    pub usage: Usage,
    pub requests: Requests,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub groups: Option<Groups>,
    pub diagnostics: Diagnostics,
    pub findings: Vec<Finding>,
    pub suggestions: IndexMap<&'static str, &'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sources: Option<IndexMap<String, String>>,
}

/// The program that wrote the session files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Harness {
    #[default]
    Omp,
    ClaudeCode,
    Codex,
}

#[derive(Debug, Serialize)]
pub struct Window {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scan {
    pub files: usize,
    pub excluded: usize,
    pub unreadable_directories: usize,
    pub outside_window: usize,
    pub empty: usize,
    /// Files whose selected activity was all counted from earlier files. JSON omits zero.
    #[serde(skip_serializing_if = "is_zero")]
    pub copied: usize,
}

/// Coverage of the transcripts that belong to subagents of the selected files.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentScan {
    pub files: usize,
    /// Not opened, because they were last modified before the window.
    pub unmodified: usize,
    /// Advisor transcripts, which are not subagents and are not counted.
    pub advisor_files: usize,
    /// Compressed transcripts, which are not read. Their requests are missing.
    pub compressed_files: usize,
    /// Subagents of a session that is gone or excluded. Their requests are missing.
    /// JSON omits zero.
    #[serde(skip_serializing_if = "is_zero")]
    pub unattached_files: usize,
    pub rejected_files: usize,
    pub unreadable_files: usize,
    pub unreadable_directories: usize,
    pub malformed: usize,
    pub oversized: usize,
    pub missing_timestamp: usize,
    pub copied_entries_skipped: usize,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub sessions: usize,
    pub assistant_messages: usize,
    pub auxiliary_calls: usize,
    pub tool_calls: usize,
    pub tool_results: usize,
    pub matched: usize,
    pub successful_reads: usize,
    pub repeated_reads: usize,
    /// Repeats that returned the same content as the previous matching read.
    pub repeated_reads_same_content: usize,
    /// Repeats that returned different content. The rest could not be compared.
    pub repeated_reads_changed: usize,
    pub bash_errors: usize,
    pub bash_timeouts: usize,
    pub recurring_bash_groups: usize,
    pub measured_outputs: usize,
    pub large_outputs: usize,
}

/// Tool calls made by scripts the model wrote. Their results went to the script and not
/// to the model, so none of them are part of the summary.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scripts {
    pub actions: usize,
    /// Actions that ran a shell command. Only these are checked for failures.
    pub commands: usize,
    pub errors: usize,
    pub timeouts: usize,
    pub unknown_outcomes: usize,
    /// Commands that failed in at least two scripts of one session.
    pub recurring_groups: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct TokenMeasure {
    /// None when no record reported this counter. A reported zero is meaningful.
    pub sum: Option<u128>,
    pub reported: usize,
}

impl TokenMeasure {
    fn add(&mut self, n: Option<u64>) {
        if let Some(n) = n {
            *self.sum.get_or_insert(0) += u128::from(n);
            self.reported += 1;
        }
    }
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub input: TokenMeasure,
    pub output: TokenMeasure,
    pub cache_read: TokenMeasure,
    pub cache_write: TokenMeasure,
    pub total_tokens: TokenMeasure,
}

impl Usage {
    pub(crate) fn record(&mut self, usage: crate::session::Tokens) {
        self.input.add(usage.uncached_input);
        self.output.add(usage.output);
        self.cache_read.add(usage.cache_read);
        self.cache_write.add(usage.cache_write);
        self.total_tokens.add(usage.total);
    }
}

/// Recorded model requests. Main requests advance the conversation. Side requests are
/// other calls the harness made for it. Those it does not record are missing.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Requests {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_threshold: Option<u64>,
    pub main: RequestStats,
    pub side: RequestStats,
    pub side_by_purpose: IndexMap<&'static str, RequestStats>,
    /// Compaction entries, which are events and not requests.
    pub compactions: usize,
    /// None when the selected sessions have no subagent files.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subagents: Option<Subagents>,
    /// Main, side and subagent requests together. Present with `subagents`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_cost: Option<CostMeasure>,
    /// What running totals saved by the harness added, unrelated to the costs of the
    /// requests above. `reported` counts sessions. None if it saves no such totals.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_cost: Option<CostMeasure>,
}

/// Requests made by subagents, at any depth below a selected session.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Subagents {
    /// Subagents with at least one selected request.
    pub sessions: usize,
    /// Assistant messages in their own conversations.
    pub conversation: RequestStats,
    pub side: RequestStats,
    /// None when no selected subagent has a known start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_edit: Option<FirstEdit>,
}

/// What subagents did before their first edit of a file. Each began without the history
/// of another session.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirstEdit {
    /// Subagents that began in the window, including those that never edited.
    pub started: usize,
    /// The ones that edited, which the numbers below describe.
    pub edited: usize,
    pub calls: Option<Typical>,
    /// Calls that read or searched, a part of `calls`.
    pub lookups: Option<Typical>,
    /// Context tokens of the request that made the edit.
    pub context: Option<Typical>,
}

/// Nearest-rank percentiles, so each one is an observed value.
#[derive(Debug, Serialize)]
pub struct Typical {
    pub measured: usize,
    pub p50: u64,
    pub p90: u64,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestStats {
    pub requests: usize,
    /// Requests with a usable context size, the denominator for `context`.
    pub measured: usize,
    /// None when nothing was measured.
    pub context: Option<ContextStats>,
    pub recorded_cost: CostMeasure,
}

/// Input, cache read and cache write tokens per measured request.
/// Percentiles use the nearest rank, so each one is an observed value.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextStats {
    pub sum: u128,
    pub p50: u64,
    pub p90: u64,
    pub p95: u64,
    pub max: u64,
    /// Measured requests strictly above the chosen threshold.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub over_threshold: Option<usize>,
}

/// US dollars as the harness estimated them from list prices. Not a bill.
#[derive(Debug, Default, Serialize)]
pub struct CostMeasure {
    /// Unrounded until presentation. None if missing or the sum overflowed.
    #[serde(serialize_with = "serialize_cost")]
    pub sum: Option<f64>,
    pub reported: usize,
}

impl CostMeasure {
    fn include(&mut self, sum: Option<f64>, reported: usize) {
        if reported == 0 {
            return;
        }
        // A missing sum with reported values means overflow, not zero.
        let previous = if self.reported == 0 {
            Some(0.0)
        } else {
            self.sum
        };
        self.sum = previous
            .zip(sum)
            .map(|(a, b)| a + b)
            .filter(|n| n.is_finite());
        self.reported += reported;
    }

    pub(crate) fn add(&mut self, cost: Option<f64>) {
        if cost.is_some() {
            self.include(cost, 1);
        }
    }

    pub(crate) fn merge(mut self, other: &Self) -> Self {
        self.include(other.sum, other.reported);
        self
    }

    pub(crate) fn rounded_sum(&self) -> Option<f64> {
        self.sum.map(round_cost)
    }
}

// Use the same precision in both reports, only after combining component costs.
fn round_cost(n: f64) -> f64 {
    let scaled = n * 1e6;
    if scaled.is_finite() {
        scaled.round() / 1e6
    } else {
        n
    }
}

fn serialize_cost<S: serde::Serializer>(
    sum: &Option<f64>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    sum.map(round_cost).serialize(serializer)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GroupBy {
    Week,
    Session,
    Model,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Groups {
    pub by: Vec<GroupBy>,
    /// The instant between the two periods.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub split_at: Option<String>,
    /// Records without a place in the requested grouping, such as undated ones.
    pub ungrouped: usize,
    pub rows: Vec<Group>,
}

/// Which side of a chosen instant a record is on. The instant itself is after.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Period {
    Before,
    After,
}

/// One row, with a field for each requested dimension.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub period: Option<Period>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub week: Option<Window>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// `provider/model` as recorded. Untrusted text from the trace.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub main: RequestStats,
    pub side: RequestStats,
    /// Under the model whose conversation was shortened, not the one that wrote the
    /// summary.
    pub compactions: usize,
    /// Under the session that started them, directly or through another subagent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subagents: Option<Subagents>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_cost: Option<CostMeasure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_cost: Option<CostMeasure>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostics {
    pub rejected_files: usize,
    pub unreadable_files: usize,
    pub malformed: usize,
    pub oversized: usize,
    pub missing_timestamp: usize,
    pub parent_sessions: usize,
    pub inherited_entries_skipped: usize,
    /// Entries already counted from an earlier file. JSON omits zero.
    #[serde(skip_serializing_if = "is_zero")]
    pub copied_entries_skipped: usize,
    /// Sessions whose saved cost can be wrong, because the harness did not know the
    /// price of a model. JSON omits zero.
    #[serde(skip_serializing_if = "is_zero")]
    pub unpriced_sessions: usize,
    pub unmatched_calls: usize,
    pub unmatched_results: usize,
    pub unknown_outcomes: usize,
}

/// Physical one-based line numbers within the same journal.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pair {
    pub call: usize,
    pub result: usize,
    /// For a repeated read, whether it returned what the previous one did. For an error
    /// inside scripts, whether it printed what the previous one did. None for the first
    /// one, other findings and content that cannot be compared.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub same_content: Option<bool>,
}

/// A result in any of the selected sessions.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub session: String,
    pub result: usize,
    /// The harness recorded the whole command as successful.
    pub succeeded: bool,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Finding {
    /// The shell could not find the same command in at least two results.
    MissingCommand {
        sessions: usize,
        /// Results recorded as successful, which hide that something did not run.
        succeeded: usize,
        evidence: Vec<Place>,
    },
    RepeatedRead {
        session: String,
        evidence: Vec<Pair>,
    },
    RecurringBashError {
        session: String,
        evidence: Vec<Pair>,
    },
    /// The same command failed in at least two scripts of one session.
    RecurringScriptError {
        session: String,
        /// All failures of the command, including repeats within one script.
        failures: usize,
        /// Runs of the same command that succeeded, before or after a failure.
        successes: usize,
        /// The first failure in each script.
        evidence: Vec<Pair>,
    },
    LargeOutput {
        session: String,
        result: usize,
        bytes: u64,
    },
}

impl Finding {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::MissingCommand { .. } => "missingCommand",
            Self::RepeatedRead { .. } => "repeatedRead",
            Self::RecurringBashError { .. } => "recurringBashError",
            Self::RecurringScriptError { .. } => "recurringScriptError",
            Self::LargeOutput { .. } => "largeOutput",
        }
    }

    pub fn suggestion(&self) -> &'static str {
        match self {
            Self::MissingCommand { .. } => {
                "Check whether the command is installed and can be found from the agent's shell. Where the result was recorded as successful, check what did not run."
            }
            Self::RepeatedRead { .. } => {
                "Start with repeats that returned the same content. If neither compaction nor a deliberate recheck explains them, try reusing the earlier result."
            }
            Self::RecurringBashError { .. } => {
                "Compare the first error with later attempts. If the cause persisted, try a prerequisite check before retrying."
            }
            Self::RecurringScriptError { .. } => {
                "Check whether the failure was expected, such as a wait for something to be ready. If it was not, compare the scripts to see what changed between them."
            }
            Self::LargeOutput { .. } => {
                "Check which lines informed the next step. Try a narrower query while keeping full diagnostics available."
            }
        }
    }
}
