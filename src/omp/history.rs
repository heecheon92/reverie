//! Read a journal as a tree of context changes for replay.
//!
//! This follows the parts of OMP's `buildSessionContext` that persisted records
//! can support. docs/exposure.md lists what it leaves out.
use super::{context, entry_key, model, timestamp, tokens, visit};
use crate::{
    history::{
        ASSISTANT, Action, Change, History, IMAGES, INJECTED, Keep, Node, Part, REASONING, Request,
        SUMMARY, Source, TOOL_CALLS, USER,
    },
    jsonl::{Object, get, id},
    session::Key,
};
use serde_json::value::RawValue;
use std::{collections::HashMap, io, path::Path};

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
    Source::tool_result(known.copied().unwrap_or("other"))
}

#[derive(Default)]
struct Reader {
    history: History,
    ids: HashMap<String, usize>,
    /// Tool call ID to its part and argument bytes. None if the turn was dropped.
    calls: HashMap<String, Option<(usize, u64)>>,
}

#[derive(Default)]
struct Text {
    bytes: Option<u64>,
    missing: bool,
    images: bool,
    partial: bool,
}

impl Text {
    fn add(&mut self, value: Option<&str>) {
        if let Some(s) = value {
            *self.bytes.get_or_insert(0) += s.len() as u64;
            self.partial |= s.ends_with(CLIPPED);
        } else {
            self.missing = true;
        }
    }
}

// OMP ends a stored string with this notice when it clips more than 500,000 characters.
const CLIPPED: &str = "[Session persistence truncated large content]";

fn text(record: &Object, field: &str) -> Text {
    let mut out = Text::default();
    if let Some(s) = get::<String>(record, field) {
        out.add(Some(&s));
    } else if let Some(blocks) = get::<Vec<&RawValue>>(record, field) {
        for raw in blocks {
            let Ok(block) = serde_json::from_str::<Object>(raw.get()) else {
                continue;
            };
            match id(&block, "type").as_deref() {
                Some("image" | "input_image") => out.images = true,
                Some("text" | "input_text" | "output_text") => {
                    out.add(get::<String>(&block, "text").as_deref())
                }
                _ => {}
            }
        }
    }
    out
}

fn truthy(record: &Object, field: &str) -> bool {
    record
        .get(field)
        .is_some_and(|raw| !matches!(raw.get(), "null" | "false"))
}

// The journal records a planning placeholder. OMP writes its own notice instead.
fn collapsed_bytes(tool: &str, replacement: &str) -> u64 {
    let url = replacement
        .split_once("— recover: ")
        .and_then(|(_, rest)| rest.split(char::is_whitespace).next())
        .filter(|url| !url.is_empty());
    ("[collapsed 1 tool call ()]".len()
        + tool.len()
        + url.map_or(0, |s| " — recover: ".len() + s.len())) as u64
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

impl Reader {
    fn push(&mut self, entry: &Entry, source: Source, bytes: Option<u64>, partial: bool) {
        self.history.parts.push(Part {
            line: entry.line,
            key: entry.key,
            source,
            bytes,
            partial,
        });
    }

    fn push_text(&mut self, entry: &Entry, source: Source, text: Text) {
        if text.bytes.is_some() || text.missing || !text.images {
            let bytes = text.bytes.filter(|_| !text.missing);
            self.push(entry, source, bytes, text.partial);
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
                self.push_text(entry, ASSISTANT, text(msg, "content"));
            }
            return;
        };
        let (mut words, mut calls, mut reasoning) = (Text::default(), Text::default(), false);
        let mut found = Vec::new();
        for raw in blocks {
            let Ok(block) = serde_json::from_str::<Object>(raw.get()) else {
                continue;
            };
            match id(&block, "type").as_deref() {
                Some("text") => words.add(get::<String>(&block, "text").as_deref()),
                Some("thinking" | "redactedThinking") => reasoning = true,
                Some("toolCall") => {
                    let args = block.get("arguments").map(|raw| raw.get());
                    calls.add(get::<String>(&block, "name").as_deref());
                    calls.add(args);
                    calls.partial |= args.is_some_and(|s| s.contains(CLIPPED));
                    found.extend(
                        id(&block, "id").map(|id| (id, args.map_or(0, |s| s.len() as u64))),
                    );
                }
                _ => {}
            }
        }
        if dropped {
            self.calls
                .extend(found.into_iter().map(|(id, _)| (id, None)));
            return;
        }
        if words.bytes.is_some() || words.missing {
            self.push_text(entry, ASSISTANT, words);
        }
        if calls.bytes.is_some() || calls.missing {
            let part = self.history.parts.len();
            self.push_text(entry, TOOL_CALLS, calls);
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
            Some(role @ ("bashExecution" | "pythonExecution")) if !hidden(msg) => {
                let mut content = Text::default();
                let input = if role == "bashExecution" {
                    "command"
                } else {
                    "code"
                };
                for field in [input, "output"] {
                    content.add(get::<String>(msg, field).as_deref());
                }
                content.images =
                    get::<Vec<&RawValue>>(msg, "images").is_some_and(|v| !v.is_empty());
                self.push_text(entry, USER, content);
            }
            Some("fileMention") => {
                let mut content = Text::default();
                for file in get::<Vec<Object>>(msg, "files").unwrap_or_default() {
                    content.add(get::<String>(&file, "content").as_deref());
                    content.images |= truthy(&file, "image");
                }
                self.push_text(entry, USER, content);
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
        let provider = id(&remote, "provider");
        let replacement: Option<Vec<Object>> = provider
            .as_ref()
            .and_then(|_| get(&remote, "replacementHistory"));
        let target = |field| id(record, field).and_then(|id| self.ids.get(&id).copied());
        let first = id(record, "firstKeptEntryId");
        // These two forms already carry the kept turns inside the replacement.
        let keep = if replacement.is_some() || first.is_none() {
            target("providerReplayThroughEntryId").map_or(Keep::Nothing, Keep::After)
        } else {
            target("firstKeptEntryId").map_or(Keep::Nothing, Keep::From)
        };
        let reader = replacement.as_ref().and(provider);
        let mut images = false;
        if let Some(items) = replacement {
            // The provider's own summary is encrypted. Only the kept messages have a size.
            let mut bytes = Some(0);
            for item in items {
                let kept = text(&item, "content");
                images |= kept.images;
                bytes = bytes
                    .filter(|_| !kept.missing)
                    .map(|n| n + kept.bytes.unwrap_or(0));
            }
            self.push(entry, SUMMARY, bytes, true);
        } else {
            self.push_text(entry, SUMMARY, text(record, "summary"));
        }
        let frames = get::<Object>(&preserved, "snapcompact")
            .and_then(|archive| get::<Vec<&RawValue>>(&archive, "frames"));
        if images || frames.is_some_and(|frames| !frames.is_empty()) {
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
            if self.edit(op, &mut edits).is_none() {
                self.history.unsupported_edits += 1;
            }
        }
        edits
    }

    fn edit(&mut self, op: &Object, edits: &mut Vec<(usize, Change)>) -> Option<()> {
        let node = &self.history.nodes[*self.ids.get(&id(op, "entryId")?)?];
        let kind = id(op, "kind")?;
        let find = |wanted: fn(Source) -> bool| {
            node.parts
                .clone()
                .find(|p| wanted(self.history.parts[*p].source))
        };
        let (part, change) = match kind.as_str() {
            "thinking" => (find(|s| s == REASONING)?, Change::Remove),
            "images" if !matches!(node.action, Action::Compact { .. }) => {
                (find(|s| s == IMAGES)?, Change::Remove)
            }
            "suppressNote" => (find(|s| s == INJECTED)?, Change::Remove),
            "prune" | "toolResult" | "toolExchange" => {
                let part = find(|s| s.tool.is_some())?;
                let text: String = match kind.as_str() {
                    "prune" => get(op, "notice")?,
                    _ => get(op, "replacement")?,
                };
                let bytes = if kind == "toolExchange" {
                    let tool = get::<String>(op, "toolName")?;
                    let &(call, removed) = self.calls.get(&id(op, "toolCallId")?)?.as_ref()?;
                    edits.push((call, Change::Splice { removed, added: 2 }));
                    collapsed_bytes(&tool, &text)
                } else {
                    text.len() as u64
                };
                if kind != "toolResult"
                    && let Some(image) = find(|s| s == IMAGES)
                {
                    edits.push((image, Change::Remove));
                }
                self.history.parts[part].partial |= text.ends_with(CLIPPED);
                (part, Change::Set(bytes))
            }
            "block" | "prose" => {
                let part = find(|s| ![TOOL_CALLS, REASONING, IMAGES, SUMMARY].contains(&s))?;
                // Offsets count UTF-16 units, so this is exact for ASCII only.
                let removed = get::<u64>(op, "end")?.saturating_sub(get(op, "start")?);
                let text = get::<String>(op, "replacement")?;
                self.history.parts[part].partial |= text.ends_with(CLIPPED);
                let added = text.len() as u64;
                (part, Change::Splice { removed, added })
            }
            _ => return None,
        };
        edits.push((part, change));
        Some(())
    }

    fn add(&mut self, line: usize, kind: &str, record: &Object, inherited: bool) {
        let parent = match record.get("parentId") {
            // Early journals have no links and are a single chain.
            None => self.history.nodes.len().checked_sub(1),
            Some(raw) if raw.get() == "null" => None,
            Some(_) => {
                let parent = id(record, "parentId").and_then(|id| self.ids.get(&id).copied());
                self.history.broken_parents += usize::from(parent.is_none());
                parent
            }
        };
        let first = self.history.parts.len();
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
                if id(record, "customType").as_deref() == Some("rewind-report")
                    && let Some(previous) = parent.map(|p| &self.history.nodes[p])
                    && matches!(previous.action, Action::None)
                    && let Some(part) = previous.parts.clone().next()
                    && self.history.parts[part].source == SUMMARY
                {
                    action = Action::Edit(vec![(part, Change::Remove)]);
                }
                self.push_text(&entry, INJECTED, text(record, "content"));
            }
            "branch_summary" => self.push_text(&entry, SUMMARY, text(record, "summary")),
            "compaction" => action = self.compaction(&entry, record),
            "reset_boundary" => action = Action::Clear,
            "custom" if id(record, "customType").as_deref() == Some("shake-delta-v1") => {
                action = Action::Edit(self.edits(record));
            }
            _ => {}
        }
        if let Some(id) = id(record, "id") {
            self.ids.insert(id, self.history.nodes.len());
        }
        self.history.nodes.push(Node {
            parent,
            parts: first..self.history.parts.len(),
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
pub(super) fn read_history(path: &Path) -> io::Result<Option<History>> {
    let mut reader = Reader::default();
    let journal = visit(path, |line, kind, entry, inherited| {
        reader.add(line, kind, entry, inherited);
    })?;
    Ok(journal.map(|journal| History {
        malformed: journal.malformed,
        oversized: journal.oversized,
        ..reader.history
    }))
}
