//! What an adapter reports about one session for patterns and request statistics.
//!
//! Shared code reads these types and never a harness's own names or file format.

use std::collections::{HashMap, HashSet};

/// Identity or comparison digest. The original text does not survive in it.
pub(crate) type Key = [u8; 32];

/// One request, never cumulative. None means the counter was not recorded.
#[derive(Clone, Copy, Default)]
pub(crate) struct Tokens {
    /// Input excluding tokens read from or written to cache.
    pub uncached_input: Option<u64>,
    /// Generated tokens, including reasoning.
    pub output: Option<u64>,
    /// Input served from cache.
    pub cache_read: Option<u64>,
    /// Input written to cache.
    pub cache_write: Option<u64>,
    /// Reported total, not a sum reconstructed from the other fields.
    pub total: Option<u64>,
}

impl Tokens {
    /// All three input counters are needed, and a call that failed early or a local
    /// helper reports only zeros. Neither says how large the context was.
    pub fn context(&self) -> Option<u64> {
        Some(self.uncached_input? + self.cache_read? + self.cache_write?).filter(|n| *n > 0)
    }
}

/// What a tool does, whatever the harness calls it.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ToolKind {
    ReadFile,
    Shell,
    Other,
}

pub(crate) struct Call {
    /// Where the call itself is recorded, which can follow the start of its response.
    pub line: usize,
    pub id: String,
    /// The harness's own tool name, used only to match a result to its call.
    pub name: String,
    /// Equal for calls that repeat the same request. None if not comparable.
    pub key: Option<Key>,
}

#[derive(PartialEq)]
pub(crate) enum Outcome {
    Success,
    Error,
    Timeout,
    Unknown,
}

pub(crate) enum Event {
    Assistant {
        calls: Vec<Call>,
        usage: Tokens,
    },
    /// A model call outside the conversation.
    Auxiliary(Tokens),
    Result {
        id: String,
        name: String,
        tool: ToolKind,
        bytes: Option<u64>,
        outcome: Outcome,
        /// Digest of what a read returned. None when it cannot be compared.
        content: Option<Key>,
        /// For a shell command, those the shell said it could not find.
        missing: Vec<Key>,
    },
    Other,
}

pub(crate) struct Request {
    /// None for a main request. Otherwise a name from the adapter's fixed list,
    /// never text from the trace.
    pub purpose: Option<&'static str>,
    /// Context tokens measured by the adapter. None when not measured.
    pub context: Option<u64>,
    pub cost: Option<f64>,
    /// Kept only when grouping by model.
    pub model: Option<String>,
}

pub(crate) struct Record {
    pub key: Option<Key>,
    pub line: usize,
    pub time: Option<i64>,
    pub event: Event,
    pub request: Option<Request>,
    pub malformed: usize,
}

/// A recorded event that shortened the conversation. Not activity on its own.
pub(crate) struct Compaction {
    pub key: Option<Key>,
    pub time: Option<i64>,
    /// The model of the last measured main request before it in the file, whose
    /// context it shortened. Another model can have written the summary. Kept only
    /// when grouping by model.
    pub model: Option<String>,
}

/// A running total of cost that the harness saves now and then. It can continue in
/// the file of another session, such as a fork.
pub(crate) struct CostTotal {
    /// Equal for totals that continue each other.
    pub run: Key,
    /// The last dated entry before it, if it has no date of its own.
    pub time: Option<i64>,
    /// Kept only when grouping by model.
    pub model: Option<String>,
    pub cost: f64,
}

/// A tool call made by a script the model wrote. Its result went to the script, so it is
/// neither a call the model made nor output the model saw.
pub(crate) struct Action {
    /// Never equal to the key of a record.
    pub key: Option<Key>,
    pub time: Option<i64>,
    /// Equal for actions of one script, which can repeat a command in a loop. None if
    /// no script was recorded before it.
    pub script: Option<usize>,
    /// Both the same line if the harness writes one record for call and result.
    pub call: usize,
    pub result: usize,
    pub tool: ToolKind,
    /// For a shell command, equal for the same command in the same directory.
    pub command: Option<Key>,
    pub outcome: Outcome,
    /// Digest of what a failed command printed and its exit code. None if it printed
    /// nothing.
    pub message: Option<Key>,
    /// Commands the shell said it could not find.
    pub missing: Vec<Key>,
}

/// How a subagent began, read from its whole file and not only the window. Calls after
/// its first edit are not counted.
#[derive(Default)]
pub(crate) struct Start {
    /// Of its first message, which is a copy if it began with the history of another.
    pub key: Option<Key>,
    pub time: Option<i64>,
    pub requested: bool,
    /// Of its first request. Kept only when grouping by model.
    pub model: Option<String>,
    pub calls: u64,
    /// Calls that read or searched, a part of `calls`.
    pub lookups: u64,
    pub edited: bool,
    /// Context tokens of the request that made the first edit.
    pub context: Option<u64>,
}

#[derive(Default)]
pub(crate) struct Session {
    pub records: Vec<Record>,
    pub compactions: Vec<Compaction>,
    /// Keys of records outside the window, if a copy can carry a later date.
    pub outside: Vec<Key>,
    /// By record key, a second identity that copies share, for a harness whose copies do
    /// not keep the first. Only meaningful within one session and its subagents.
    pub family: HashMap<Key, Key>,
    /// Inside and outside the window. An earlier total is needed to tell what a
    /// later one added.
    pub costs: Vec<CostTotal>,
    /// A selected total includes a model whose price the harness did not know.
    pub unpriced: bool,
    pub has_activity: bool,
    /// Forked from another session, so it can hold copies.
    pub parent: bool,
    pub malformed: usize,
    pub oversized: usize,
    pub inherited: usize,
    pub undated: usize,
    /// Selected actions inside scripts, apart from the records.
    pub actions: Vec<Action>,
    /// None for a main session, for one that began outside the window or with the history
    /// of another, and for a harness whose edits are not recognized.
    pub start: Option<Start>,
}

impl Session {
    /// Merge an accepted file in discovery order. Only earlier files own copies.
    /// `family` holds the second identities of its session and that one's subagents.
    /// Returns the number of copied records, without copied script actions.
    pub fn merge(&mut self, seen: &mut HashSet<Key>, family: &mut HashSet<Key>) -> usize {
        let before = self.records.len();
        self.records.retain(|record| {
            let copy = |key: Key| {
                let shared = self.family.get(&key).filter(|_| self.parent);
                seen.contains(&key) || shared.is_some_and(|key| family.contains(key))
            };
            if record.key.is_some_and(copy) {
                return false;
            }
            self.malformed += record.malformed;
            self.undated += usize::from(record.time.is_none());
            true
        });
        self.compactions
            .retain(|c| !c.key.is_some_and(|key| seen.contains(&key)));
        self.actions
            .retain(|a| !a.key.is_some_and(|key| seen.contains(&key)));
        self.start
            .take_if(|s| s.key.is_some_and(|key| seen.contains(&key)));
        // Repeated identities within this file all count.
        seen.extend(self.records.iter().filter_map(|record| record.key));
        seen.extend(self.compactions.iter().filter_map(|c| c.key));
        seen.extend(self.actions.iter().filter_map(|a| a.key));
        seen.extend(self.outside.drain(..));
        family.extend(self.family.drain().map(|(_, shared)| shared));
        before - self.records.len()
    }
}
