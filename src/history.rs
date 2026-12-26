//! A session as a tree of context changes, the input to exposure replay.
//!
//! Each harness builds, trims and compacts context by its own rules. An adapter
//! applies those rules while reading and describes the outcome with these types.
use crate::session::Key;
use std::ops::Range;

/// What a piece of context is. Both names come from fixed lists, never from the trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
pub struct Source {
    pub category: &'static str,
    /// Set for tool results only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<&'static str>,
}

impl Source {
    const fn plain(category: &'static str) -> Self {
        Self {
            category,
            tool: None,
        }
    }

    /// `tool` must come from the adapter's fixed list.
    pub(crate) const fn tool_result(tool: &'static str) -> Self {
        Self {
            category: "toolResult",
            tool: Some(tool),
        }
    }
}

pub(crate) const USER: Source = Source::plain("user");
pub(crate) const ASSISTANT: Source = Source::plain("assistant");
pub(crate) const TOOL_CALLS: Source = Source::plain("toolCalls");
pub(crate) const INJECTED: Source = Source::plain("injected");
pub(crate) const SUMMARY: Source = Source::plain("summary");
// Stored reasoning can be a digest of what is sent back, and an image has no text size.
pub(crate) const REASONING: Source = Source::plain("reasoning");
pub(crate) const IMAGES: Source = Source::plain("images");

/// One entry's content of one kind.
pub(crate) struct Part {
    pub line: usize,
    pub key: Option<Key>,
    pub source: Source,
    /// UTF-8 bytes of model-facing text. None when the record cannot tell.
    pub bytes: Option<u64>,
    /// The record is known to hold less than the model received.
    pub partial: bool,
}

/// A main request, placed where its answer was recorded.
pub(crate) struct Request {
    pub key: Option<Key>,
    pub time: Option<i64>,
    /// Declared as copied from a parent session.
    pub inherited: bool,
    /// The provider reported how much context it received.
    pub confirmed: bool,
    pub model: Option<String>,
    /// Matches the `reader` of a compaction this route can replay.
    pub native: Option<String>,
    /// Reported prompt tokens less the harness's estimate for instructions and tools.
    pub conversation_tokens: Option<u64>,
}

pub(crate) enum Keep {
    Nothing,
    From(usize),
    After(usize),
}

#[derive(Clone, Copy)]
pub(crate) enum Change {
    Remove,
    Set(u64),
    Splice { removed: u64, added: u64 },
}

pub(crate) enum Action {
    None,
    Request(Request),
    /// Replace everything before the kept entries with this node's own parts.
    Compact {
        keep: Keep,
        /// Only requests with this native route can read the summary.
        reader: Option<String>,
    },
    Clear,
    /// Change parts of earlier nodes from here on.
    Edit(Vec<(usize, Change)>),
}

pub(crate) struct Node {
    /// Always an earlier node, so the tree cannot contain a cycle.
    pub parent: Option<usize>,
    pub parts: Range<usize>,
    pub action: Action,
}

#[derive(Default)]
pub(crate) struct History {
    pub nodes: Vec<Node>,
    pub parts: Vec<Part>,
    pub malformed: usize,
    pub oversized: usize,
    /// Entries whose named parent is missing. Their context starts from nothing.
    pub broken_parents: usize,
    pub unsupported_edits: usize,
}
