//! Read a journal as a tree of context changes for replay.
//!
//! This follows the parts of OMP's `buildSessionContext` that persisted records
//! can support. docs/exposure.md lists what it leaves out.
use super::{Journal, Key, Object, context, entry_key, get, id, model, timestamp, tokens, visit};
use serde_json::value::RawValue;
use std::{collections::HashMap, io, ops::Range, path::Path};

/// What a piece of context is. Both names come from fixed lists, never from the trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
pub struct Source {
    pub category: &'static str,
    /// Set for tool results only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<&'static str>,
}

const fn source(category: &'static str) -> Source {
    Source {
        category,
        tool: None,
    }
}

const USER: Source = source("user");
const ASSISTANT: Source = source("assistant");
const TOOL_CALLS: Source = source("toolCalls");
const INJECTED: Source = source("injected");
const SUMMARY: Source = source("summary");
// Stored reasoning can be a digest of what is sent back, and an image has no text size.
const REASONING: Source = source("reasoning");
const IMAGES: Source = source("images");

const TOOLS: &[&str] = &[
    "ask",
    "ast_edit",
    "ast_grep",
    "bash",
    "browser",
    "computer",
    "debug",
    "edit",
    "eval",
    "find",
    "generate_image",
    "glob",
    "grep",
    "learn",
    "lsp",
    "read",
    "task",
    "todo",
    "wait",
    "web_search",
    "write",
];

fn tool(name: Option<&str>) -> Source {
    let known = TOOLS.iter().find(|known| Some(**known) == name);
    Source {
        category: "toolResult",
        tool: Some(known.copied().unwrap_or("other")),
    }
}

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

pub(crate) struct Request {
    pub key: Option<Key>,
    pub time: Option<i64>,
    /// Copied from a parent the header names.
    pub inherited: bool,
    /// The provider reported how much context it received.
    pub confirmed: bool,
    pub model: Option<String>,
    /// Set if this route can replay compactions stored for the same provider.
    pub native: Option<String>,
    /// Reported prompt tokens less OMP's estimate for instructions and tools.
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
    /// Entries whose named parent is missing. Their context starts from nothing.
    pub broken_parents: usize,
    pub unsupported_edits: usize,
    ids: HashMap<String, usize>,
    /// Tool call ID to its part and argument bytes. None if the turn was dropped.
    calls: HashMap<String, Option<(usize, u64)>>,
}

struct Text {
    bytes: Option<u64>,
    images: bool,
    partial: bool,
}

// OMP ends a stored string with this notice when it clips more than 500,000 characters.
const CLIPPED: &str = "[Session persistence truncated large content]";

fn text(record: &Object, field: &str) -> Text {
    let mut out = Text {
        bytes: None,
        images: false,
        partial: false,
    };
    if let Some(text) = get::<String>(record, field) {
        out.partial = text.ends_with(CLIPPED);
        out.bytes = Some(text.len() as u64);
    } else if let Some(blocks) = get::<Vec<&RawValue>>(record, field) {
        let mut sum = 0;
        let mut found = blocks.is_empty();
        for raw in blocks {
            let Ok(block) = serde_json::from_str::<Object>(raw.get()) else {
                continue;
            };
            if id(&block, "type").as_deref() == Some("image") {
                out.images = true;
            } else if let Some(text) = get::<String>(&block, "text") {
                found = true;
                out.partial |= text.ends_with(CLIPPED);
                sum += text.len() as u64;
            }
        }
        out.bytes = found.then_some(sum);
    }
    out
}

fn truthy(record: &Object, field: &str) -> bool {
    record
        .get(field)
        .is_some_and(|raw| !matches!(raw.get(), "null" | "false"))
}

fn length(record: &Object, field: &str) -> u64 {
    get::<String>(record, field).map_or(0, |s| s.len() as u64)
}

// OMP keeps these mode notes out of rebuilt context.
fn hidden(record: &Object) -> bool {
    truthy(record, "excludeFromContext")
        || matches!(
            id(record, "customType").as_deref(),
            Some("plan-mode-context" | "prewalk-plan" | "vibe-mode-context")
        )
}

struct Entry {
    line: usize,
    key: Option<Key>,
}

impl History {
    fn push(&mut self, entry: &Entry, source: Source, bytes: Option<u64>, partial: bool) {
        self.parts.push(Part {
            line: entry.line,
            key: entry.key,
            source,
            bytes,
            partial,
        });
    }

    fn push_text(&mut self, entry: &Entry, source: Source, text: Text) {
        if text.bytes.is_some() || !text.images {
            self.push(entry, source, text.bytes, text.partial);
        }
        if text.images {
            self.push(entry, IMAGES, None, false);
        }
    }

    fn assistant(&mut self, entry: &Entry, msg: &Object) {
        // A failed turn is kept in the journal but not sent again, and neither are its results.
        let dropped = truthy(msg, "retryRecovery")
            || matches!(id(msg, "stopReason").as_deref(), Some("error" | "aborted"));
        let Some(blocks) = get::<Vec<&RawValue>>(msg, "content") else {
            if !dropped {
                self.push(entry, ASSISTANT, None, false);
            }
            return;
        };
        let (mut words, mut calls, mut reasoning) = (0, 0, false);
        let mut found = Vec::new();
        for raw in blocks {
            let Ok(block) = serde_json::from_str::<Object>(raw.get()) else {
                continue;
            };
            match id(&block, "type").as_deref() {
                Some("text") => words += length(&block, "text"),
                Some("thinking" | "redactedThinking") => reasoning = true,
                Some("toolCall") => {
                    let arguments = block
                        .get("arguments")
                        .map_or(0, |raw| raw.get().len() as u64);
                    calls += length(&block, "name") + arguments;
                    found.extend(id(&block, "id").map(|id| (id, arguments)));
                }
                _ => {}
            }
        }
        if dropped {
            self.calls
                .extend(found.into_iter().map(|(id, _)| (id, None)));
            return;
        }
        if words > 0 {
            self.push(entry, ASSISTANT, Some(words), false);
        }
        if calls > 0 {
            let part = self.parts.len();
            self.push(entry, TOOL_CALLS, Some(calls), false);
            self.calls.extend(
                found
                    .into_iter()
                    .map(|(id, bytes)| (id, Some((part, bytes)))),
            );
        }
        if reasoning {
            self.push(entry, REASONING, None, false);
        }
    }

    fn message(&mut self, entry: &Entry, msg: &Object) {
        match id(msg, "role").as_deref() {
            Some("assistant") => self.assistant(entry, msg),
            Some("toolResult") => {
                if let Some(call) = id(msg, "toolCallId")
                    && self.calls.get(&call) == Some(&None)
                {
                    return;
                }
                let mut content = text(msg, "content");
                // Pruned in place: only the notice survives, not what was sent before.
                content.partial |= truthy(msg, "prunedAt");
                self.push_text(entry, tool(id(msg, "toolName").as_deref()), content);
            }
            Some("user") => self.push_text(entry, USER, text(msg, "content")),
            Some("bashExecution" | "pythonExecution") if !hidden(msg) => {
                let bytes = ["command", "code", "output"].map(|field| length(msg, field));
                self.push(entry, USER, Some(bytes.iter().sum()), false);
            }
            Some("fileMention") => {
                let files: Vec<Object> = get(msg, "files").unwrap_or_default();
                let bytes = files.iter().map(|file| length(file, "content")).sum();
                self.push(entry, USER, Some(bytes), false);
            }
            Some("developer" | "custom" | "hookMessage") if !hidden(msg) => {
                self.push_text(entry, INJECTED, text(msg, "content"));
            }
            _ => {}
        }
    }

    fn compaction(&mut self, entry: &Entry, record: &Object) -> Action {
        let preserved: Object = get(record, "preserveData").unwrap_or_default();
        let remote: Object = get(&preserved, "openaiRemoteCompaction").unwrap_or_default();
        let replacement: Option<Vec<Object>> = get(&remote, "replacementHistory");
        let target = |field| id(record, field).and_then(|id| self.ids.get(&id).copied());
        let first = id(record, "firstKeptEntryId");
        // These two forms already carry the kept turns inside the replacement.
        let keep = if replacement.is_some() || first.is_none() {
            target("providerReplayThroughEntryId").map_or(Keep::Nothing, Keep::After)
        } else {
            target("firstKeptEntryId").map_or(Keep::Nothing, Keep::From)
        };
        let reader = replacement.as_ref().and_then(|_| id(&remote, "provider"));
        if let Some(items) = replacement {
            // The provider's own summary is encrypted. Only the kept messages have a size.
            let bytes = items.iter().filter_map(|i| text(i, "content").bytes).sum();
            self.push(entry, SUMMARY, Some(bytes), true);
        } else {
            self.push(entry, SUMMARY, text(record, "summary").bytes, false);
        }
        let frames = get::<Object>(&preserved, "snapcompact")
            .and_then(|archive| get::<Vec<&RawValue>>(&archive, "frames"));
        if frames.is_some_and(|frames| !frames.is_empty()) {
            self.push(entry, IMAGES, None, false);
        }
        Action::Compact { keep, reader }
    }

    /// OMP records later reductions of earlier entries as `shake-delta-v1` edits.
    fn edits(&mut self, record: &Object) -> Vec<(usize, Change)> {
        let delta: Object = get(record, "data").unwrap_or_default();
        let ops: Vec<Object> = get(&delta, "ops").unwrap_or_default();
        let mut edits = Vec::new();
        for op in &ops {
            let kind = id(op, "kind").unwrap_or_default();
            let Some(&node) = id(op, "entryId").and_then(|id| self.ids.get(&id)) else {
                self.unsupported_edits += 1;
                continue;
            };
            let find = |wanted: &dyn Fn(Source) -> bool| {
                self.nodes[node]
                    .parts
                    .clone()
                    .find(|part| wanted(self.parts[*part].source))
            };
            let written = find(&|s| ![TOOL_CALLS, REASONING, IMAGES].contains(&s));
            let replacement = length(op, "replacement");
            let edit = match kind.as_str() {
                "thinking" => find(&|s| s == REASONING).map(|part| (part, Change::Remove)),
                "images" => find(&|s| s == IMAGES).map(|part| (part, Change::Remove)),
                "suppressNote" => written.map(|part| (part, Change::Remove)),
                "prune" => written.map(|part| (part, Change::Set(length(op, "notice")))),
                "toolResult" => written.map(|part| (part, Change::Set(replacement))),
                "toolExchange" => {
                    // The call keeps its name and loses its arguments.
                    let call = id(op, "toolCallId").and_then(|id| self.calls.get(&id));
                    if let Some(Some((part, arguments))) = call {
                        let removed = *arguments;
                        edits.push((*part, Change::Splice { removed, added: 2 }));
                    }
                    written.map(|part| (part, Change::Set(replacement)))
                }
                "block" | "prose" => {
                    let at = |field| get::<u64>(op, field);
                    let removed = at("end").zip(at("start"));
                    removed.zip(written).map(|((end, start), part)| {
                        // Offsets count UTF-16 units, so this is exact for ASCII only.
                        let removed = end.saturating_sub(start);
                        let added = replacement;
                        (part, Change::Splice { removed, added })
                    })
                }
                _ => {
                    self.unsupported_edits += 1;
                    None
                }
            };
            edits.extend(edit);
        }
        edits
    }

    fn add(&mut self, line: usize, kind: &str, record: &Object, inherited: bool) {
        let parent = match record.get("parentId") {
            // Early journals have no links and are a single chain.
            None => self.nodes.len().checked_sub(1),
            Some(raw) if raw.get() == "null" => None,
            Some(_) => {
                let parent = id(record, "parentId").and_then(|id| self.ids.get(&id).copied());
                self.broken_parents += usize::from(parent.is_none());
                parent
            }
        };
        let first = self.parts.len();
        let entry = Entry {
            line,
            key: entry_key(record),
        };
        let mut action = Action::None;
        match kind {
            "message" => {
                let msg: Object = get(record, "message").unwrap_or_default();
                if id(&msg, "role").as_deref() == Some("assistant") {
                    action = Action::Request(request(record, &msg, entry.key, inherited));
                }
                self.message(&entry, &msg);
            }
            "custom_message" if !hidden(record) => {
                self.push_text(&entry, INJECTED, text(record, "content"));
            }
            "branch_summary" => {
                self.push(&entry, SUMMARY, text(record, "summary").bytes, false);
            }
            "compaction" => action = self.compaction(&entry, record),
            "reset_boundary" => action = Action::Clear,
            "custom" if id(record, "customType").as_deref() == Some("shake-delta-v1") => {
                action = Action::Edit(self.edits(record));
            }
            _ => {}
        }
        if let Some(id) = id(record, "id") {
            self.ids.insert(id, self.nodes.len());
        }
        self.nodes.push(Node {
            parent,
            parts: first..self.parts.len(),
            action,
        });
    }
}

fn request(record: &Object, msg: &Object, key: Option<Key>, inherited: bool) -> Request {
    let snapshot: Object = get(msg, "contextSnapshot").unwrap_or_default();
    let prompt = get::<u64>(&snapshot, "promptTokens");
    let fixed = get::<u64>(&snapshot, "nonMessageTokens");
    let responses = matches!(
        id(msg, "api").as_deref(),
        Some("openai-responses" | "azure-openai-responses" | "openai-codex-responses")
    );
    Request {
        key,
        time: timestamp(record, msg),
        inherited,
        confirmed: context(&tokens(msg)).is_some(),
        model: model(msg),
        native: id(msg, "provider").filter(|_| responses),
        conversation_tokens: prompt
            .zip(fixed)
            .and_then(|(prompt, fixed)| prompt.checked_sub(fixed))
            .filter(|n| *n > 0),
    }
}

/// None when the journal is unsupported, as for `read_session`.
pub(crate) fn read(path: &Path) -> io::Result<Option<(Journal, History)>> {
    let mut history = History::default();
    let journal = visit(path, |line, kind, entry, inherited| {
        history.add(line, kind, entry, inherited);
    })?;
    Ok(journal.map(|journal| (journal, history)))
}
