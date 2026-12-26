//! What an adapter reports about one session for patterns and request statistics.
//!
//! Shared code reads these types and never a harness's own names or file format.

/// Identity or comparison digest. The original text does not survive in it.
pub(crate) type Key = [u8; 32];

/// Input, output, cache read, cache write and total. None when not recorded.
pub(crate) type Tokens = [Option<u64>; 5];

/// What a tool does, whatever the harness calls it.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ToolKind {
    ReadFile,
    Shell,
    Other,
}

pub(crate) struct Call {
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
    },
    Other,
}

pub(crate) struct Request {
    pub time: Option<i64>,
    /// None for a main request. Otherwise a name from the adapter's fixed list,
    /// never text from the trace.
    pub purpose: Option<&'static str>,
    /// Input, cache read and cache write tokens. None when not measured.
    pub context: Option<u64>,
    pub cost: Option<f64>,
    /// Kept only when grouping by model.
    pub model: Option<String>,
}

#[derive(Default)]
pub(crate) struct Session {
    /// Selected events with their line in the source file.
    pub events: Vec<(usize, Event)>,
    pub requests: Vec<Request>,
    /// Times of compactions. They are not activity on their own.
    pub compactions: Vec<Option<i64>>,
    pub has_activity: bool,
    pub parent: bool,
    pub malformed: usize,
    pub oversized: usize,
    pub inherited: usize,
    pub copied: usize,
    pub undated: usize,
}
