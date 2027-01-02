//! The Oh My Pi adapter, the only code that knows where OMP keeps sessions and how
//! it records, trims and compacts them.
//!
//! Read the on-disk journal without initializing OMP or following references.
mod discover;
mod history;

use crate::{
    InputError,
    adapter::{Adapter, Discovery, Replay, Subagents},
    history::History,
    jsonl::{Line, Lines, Object, counter, get, id},
    session::{
        Call, Compaction, Event, Key, Outcome, Record, Request, Session, Start, Tokens, ToolKind,
    },
    shell::missing_commands,
};
use chrono::DateTime;
use serde_json::{Value, value::RawValue};
use sha2::{Digest, Sha256};
use std::{io, ops::RangeInclusive, path::Path};

pub(crate) struct Omp;

impl Adapter for Omp {
    fn discover(
        &self,
        sessions: Option<&Path>,
        exclude: &[String],
    ) -> Result<Discovery, InputError> {
        let root = sessions.map_or_else(discover::default_root, |path| Ok(path.into()))?;
        crate::discover::discover(root, exclude, discover::INVALID_ROOT)
    }

    fn subagents(&self, selected: &Discovery, since: Option<i64>) -> Subagents {
        let mut found = Subagents::default();
        for (top, source) in selected.files.iter().enumerate() {
            discover::subagents(&source.path, top, since, &mut found);
        }
        found
    }

    fn read_session(
        &self,
        path: &Path,
        range: Option<&RangeInclusive<i64>>,
        models: bool,
        subagent: bool,
    ) -> io::Result<Option<Session>> {
        read_session(path, range, models, subagent)
    }
}

impl Replay for Omp {
    fn read_history(&self, path: &Path) -> io::Result<Option<History>> {
        history::read_history(path)
    }
}

// Purposes come from the trace, so only names OMP itself defines may reach a report.
const PURPOSES: &[&str] = &[
    "auto-graph",
    "auto-parallel",
    "auto-thinking",
    "branch-summary",
    "btw",
    "cache-warm",
    "commit",
    "compaction",
    "completion",
    "composer-prediction",
    "discarded-turn",
    "edit-repair",
    "find",
    "image-describe",
    "image-gen",
    "image-question",
    "job-caption",
    "job-widget",
    "judge",
    "judge_batch",
    "magic-edit",
    "mcp-namespace-hint",
    "memory",
    "memory-relevance",
    "omfg",
    "recap",
    "sharpshooter",
    "skill-description",
    "speech-rewrite",
    "stream-retry",
    "task-completion-probe",
    "task-label",
    "title",
    "title-drift",
    "ttsr",
    "unexpected-stop",
    "web-search",
];

/// Drop a detail suffix such as `compaction:remote`. Unknown names become `other`.
fn purpose(raw: Option<&str>) -> &'static str {
    let family = raw.map(|s| s.split_once(':').map_or(s, |(family, _)| family));
    PURPOSES
        .iter()
        .find(|known| Some(**known) == family)
        .copied()
        .unwrap_or("other")
}

fn tool_kind(name: &str) -> ToolKind {
    match name {
        "read" => ToolKind::ReadFile,
        "bash" => ToolKind::Shell,
        _ => ToolKind::Other,
    }
}

/// The tool looks something up in the project or elsewhere. A shell command can do so too
/// and is not recognized.
fn is_lookup(name: &str) -> bool {
    matches!(name, "read" | "grep" | "glob" | "find" | "ast_grep" | "lsp")
}

/// OMP writes messages, notes and settings with the same tools, under addresses such as
/// `agent://`. Files in the temporary folder are mostly scratch.
fn is_project_file(path: &str) -> bool {
    !is_uri(path) && !path.starts_with("/tmp/") && !path.starts_with("/private/tmp/")
}

/// Whether a call edits a project file. A call without a readable target counts.
fn is_edit(name: &str, block: &Object) -> bool {
    if !matches!(name, "edit" | "write" | "ast_edit") {
        return false;
    }
    let Some(args) = get::<Object>(block, "arguments") else {
        return true;
    };
    if let Some(path) = id(&args, "path") {
        return is_project_file(&path);
    }
    // Patch formats of several versions name each file on a line of its own. The oldest
    // one names a single file first, and its mark can also begin a line of content.
    const TARGETS: [&str; 4] = [
        "@@:open ",
        "*** Update File: ",
        "*** Add File: ",
        "*** Delete File: ",
    ];
    let input = id(&args, "input").unwrap_or_default();
    let mut targets = input
        .strip_prefix('[')
        .and_then(|rest| rest.lines().next())
        .into_iter()
        .chain(
            input
                .lines()
                .filter_map(|line| TARGETS.iter().find_map(|t| line.strip_prefix(t))),
        )
        .peekable();
    targets.peek().is_none() || targets.any(|path| is_project_file(path.trim()))
}

/// Follow a conversation up to its first edit.
fn track(start: &mut Start, msg: &Object) {
    for raw in get::<Vec<&RawValue>>(msg, "content").unwrap_or_default() {
        let Ok(block) = serde_json::from_str::<Object>(raw.get()) else {
            continue;
        };
        if id(&block, "type").as_deref() != Some("toolCall") {
            continue;
        }
        let Some(name) = id(&block, "name") else {
            continue;
        };
        if is_edit(&name, &block) {
            start.edited = true;
            start.context = tokens(msg).context();
            return;
        }
        start.calls += 1;
        start.lookups += u64::from(is_lookup(&name));
    }
}

fn timestamp(entry: &Object, message: &Object) -> Option<i64> {
    let value = entry
        .get("timestamp")
        .filter(|v| v.get() != "null")
        .or_else(|| message.get("timestamp"))?
        .get();
    if let Ok(ms) = serde_json::from_str::<f64>(value) {
        return (ms.abs() <= 8.64e15).then_some(ms as i64);
    }
    let mut s: String = serde_json::from_str(value).ok()?;
    if !s.is_ascii() || s.as_bytes().get(10) != Some(&b'T') || s.ends_with('z') {
        return None;
    }
    // OMP usually writes RFC 3339 with milliseconds. The original reader also
    // accepts ISO minute precision and rejects leap seconds.
    if matches!(s.as_bytes().get(16), Some(b'Z' | b'+' | b'-')) {
        s.insert_str(16, ":00");
    }
    if s.get(17..19) == Some("60") {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(&s) {
        return Some(dt.timestamp_millis());
    }

    // Preserve Date.parse normalization for end-of-day and short months.
    let day: u32 = s.get(8..10)?.parse().ok()?;
    if !(1..=31).contains(&day) {
        return None;
    }
    s.replace_range(8..10, "01");
    let midnight = s.get(11..13)? == "24";
    if midnight {
        s.replace_range(11..13, "00");
    }
    let dt = DateTime::parse_from_rfc3339(&s).ok()?;
    if midnight && dt.time() != chrono::NaiveTime::MIN {
        return None;
    }
    Some(dt.timestamp_millis() + i64::from(day - 1 + u32::from(midnight)) * 86_400_000)
}

fn tokens(record: &Object) -> Tokens {
    let Some(usage) = get::<Object>(record, "usage") else {
        return Tokens::default();
    };
    Tokens {
        uncached_input: counter(&usage, "input"),
        output: counter(&usage, "output"),
        cache_read: counter(&usage, "cacheRead"),
        cache_write: counter(&usage, "cacheWrite"),
        total: counter(&usage, "totalTokens"),
    }
}

fn cost(record: &Object) -> Option<f64> {
    let usage: Object = get(record, "usage")?;
    get::<f64>(&get(&usage, "cost")?, "total").filter(|n| n.is_finite() && *n >= 0.0)
}

fn model(record: &Object) -> Option<String> {
    let model = id(record, "model")?;
    Some(match id(record, "provider") {
        Some(provider) => format!("{provider}/{model}"),
        None => model,
    })
}

fn is_uri(path: &str) -> bool {
    path.split_once("://").is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+._-".contains(&b))
    })
}

// Forks and copied journals repeat entries verbatim. Short entry IDs alone could
// collide across sessions, so an entry without its own timestamp has no identity.
fn entry_key(entry: &Object) -> Option<Key> {
    let entry_id = id(entry, "id")?;
    let time = match id(entry, "timestamp") {
        Some(text) => Value::String(text),
        None => Value::from(get::<f64>(entry, "timestamp")?),
    };
    let identity = (entry_id, time);
    Some(Sha256::digest(serde_json::to_vec(&identity).ok()?).into())
}

// Hash only the comparison fields. No command or path survives the record.
fn comparison_key(name: &str, block: &Object) -> Option<Key> {
    let args: Object = get(block, "arguments")?;
    let bytes = match name {
        "read" => {
            if is_uri(&id(&args, "path")?) {
                return None;
            }
            // Sorting keys preserves range distinctions regardless of JSON field order.
            let mut fields = std::collections::BTreeMap::new();
            for (key, raw) in args {
                // OMP's free-text intent label varies between otherwise equal requests.
                if key == "i" {
                    continue;
                }
                if raw.get().starts_with(['[', '{']) {
                    return None;
                }
                let mut value: Value = serde_json::from_str(raw.get()).ok()?;
                if let Some(n) = value.as_f64() {
                    value = Value::from(if n == 0.0 { 0.0 } else { n });
                }
                fields.insert(key, value);
            }
            serde_json::to_vec(&fields).ok()?
        }
        "bash" => {
            let command = id(&args, "command")?;
            let cwd = if args.contains_key("cwd") {
                Some(get::<String>(&args, "cwd")?)
            } else {
                None
            };
            serde_json::to_vec(&(command, cwd)).ok()?
        }
        _ => return None,
    };
    Some(Sha256::digest(bytes).into())
}

// OMP names externalized images by content hash, so equal references mean equal
// images. Pruned results hold a shared placeholder instead of what was returned.
fn read_content(msg: &Object) -> Option<Key> {
    if msg.contains_key("prunedAt") {
        return None;
    }
    let content = get::<Value>(msg, "content").filter(Value::is_array)?;
    Some(Sha256::digest(content.to_string()).into())
}

fn outcome(name: &str, msg: &Object) -> Outcome {
    if name == "bash"
        && let Some(details) = get::<Object>(msg, "details")
    {
        if get(&details, "timedOut") == Some(true) {
            return Outcome::Timeout;
        }
        if get::<f64>(&details, "exitCode").is_some_and(|n| n.fract() == 0.0 && n != 0.0) {
            return Outcome::Error;
        }
    }
    match get(msg, "isError") {
        Some(true) => Outcome::Error,
        Some(false) => Outcome::Success,
        None => Outcome::Unknown,
    }
}

fn message(line: usize, msg: &Object, malformed: &mut usize) -> Option<Event> {
    match id(msg, "role")?.as_str() {
        "assistant" => {
            let mut calls = Vec::new();
            if let Some(blocks) = get::<Vec<&RawValue>>(msg, "content") {
                for raw in blocks {
                    let Ok(block) = serde_json::from_str::<Object>(raw.get()) else {
                        continue;
                    };
                    if id(&block, "type").as_deref() != Some("toolCall") {
                        continue;
                    }
                    if let (Some(id), Some(name)) = (id(&block, "id"), id(&block, "name")) {
                        let key = comparison_key(&name, &block);
                        calls.push(Call {
                            line,
                            id,
                            name,
                            key,
                        });
                    } else {
                        *malformed += 1;
                    }
                }
            } else {
                *malformed += 1;
            }
            Some(Event::Assistant {
                calls,
                usage: tokens(msg),
            })
        }
        "toolResult" => {
            let name = id(msg, "toolName")?;
            let tool = tool_kind(&name);
            let mut bytes = None;
            let mut missing = Vec::new();
            if let Some(blocks) = get::<Vec<&RawValue>>(msg, "content") {
                for raw in blocks {
                    let Ok(block) = serde_json::from_str::<Object>(raw.get()) else {
                        continue;
                    };
                    if id(&block, "type").as_deref() == Some("text")
                        && let Some(text) = get::<String>(&block, "text")
                    {
                        *bytes.get_or_insert(0) += text.len() as u64;
                        if tool == ToolKind::Shell {
                            missing.extend(missing_commands(&text));
                        }
                    }
                }
            }
            Some(Event::Result {
                id: id(msg, "toolCallId")?,
                outcome: outcome(&name, msg),
                content: (name == "read").then(|| read_content(msg)).flatten(),
                tool,
                missing,
                bytes,
                name,
            })
        }
        _ => Some(Event::Other),
    }
}

/// What the header and unreadable lines say about a whole file.
#[derive(Default)]
struct Journal {
    pub parent: bool,
    pub malformed: usize,
    pub oversized: usize,
}

/// Call `each` with the line, type and fields of every entry after the header, and
/// whether the header declares it copied. None means the file is unsupported and
/// anything already collected must be discarded.
fn visit(
    path: &Path,
    mut each: impl FnMut(usize, &str, &Object, bool),
) -> io::Result<Option<Journal>> {
    let mut lines = Lines::open(path)?;
    let mut journal = Journal::default();
    let mut header = false;
    let mut inherited = None;
    for line in 1.. {
        let parsed = match lines.next()? {
            None => break,
            Some(Line::Blank) => continue,
            Some(Line::Oversized) if header => {
                journal.oversized += 1;
                continue;
            }
            Some(Line::Oversized) => return Ok(None),
            Some(Line::Malformed) => None,
            Some(Line::Object(entry)) => id(&entry, "type").map(|kind| (kind, entry)),
        };
        let Some((kind, entry)) = parsed else {
            if !header {
                return Ok(None);
            }
            journal.malformed += 1;
            continue;
        };
        if !header {
            if line == 1 && kind == "title" && get::<f64>(&entry, "v") == Some(1.0) {
                continue;
            }
            if kind != "session"
                || id(&entry, "id").is_none()
                || (entry.contains_key("version")
                    && !matches!(get::<f64>(&entry, "version"), Some(1.0 | 2.0 | 3.0)))
            {
                return Ok(None);
            }
            journal.parent = id(&entry, "parentSession").is_some();
            inherited = id(&entry, "inheritedThroughEntryId");
            let declared = entry.get("inheritedThroughEntryId");
            if inherited.is_none() && declared.is_some_and(|raw| raw.get() != "null") {
                return Ok(None);
            }
            header = true;
            continue;
        }
        if kind == "session" {
            return Ok(None);
        }
        each(line, &kind, &entry, inherited.is_some());
        if inherited.is_some() && id(&entry, "id") == inherited {
            inherited = None;
        }
    }
    Ok((header && inherited.is_none()).then_some(journal))
}

fn read_session(
    path: &Path,
    range: Option<&RangeInclusive<i64>>,
    models: bool,
    subagent: bool,
) -> io::Result<Option<Session>> {
    let mut session = Session::default();
    let mut start: Option<Start> = None;
    let mut conversation = None;
    let selected = |time: Option<i64>| range.is_none_or(|r| time.is_some_and(|ms| r.contains(&ms)));
    let journal = visit(path, |line, kind, entry, inherited| {
        let msg = get::<Object>(entry, "message").unwrap_or_default();
        // Include copied and unselected messages, which a later compaction can follow.
        if models
            && kind == "message"
            && id(&msg, "role").as_deref() == Some("assistant")
            && tokens(&msg).context().is_some()
        {
            conversation = model(&msg);
        }
        if inherited {
            session.inherited += 1;
            return;
        }
        if subagent && kind == "message" {
            let start = start.get_or_insert_with(|| Start {
                key: entry_key(entry),
                time: timestamp(entry, &msg),
                ..Start::default()
            });
            if !start.edited
                && selected(start.time)
                && id(&msg, "role").as_deref() == Some("assistant")
            {
                if models && !start.requested {
                    start.model = model(&msg);
                }
                start.requested = true;
                track(start, &msg);
            }
        }
        if kind == "compaction" {
            let time = timestamp(entry, &Object::new());
            if selected(time) {
                session.compactions.push(Compaction {
                    key: entry_key(entry),
                    time,
                    model: conversation.clone(),
                });
            }
            return;
        }
        let mut malformed = 0;
        let event = match kind {
            "model_usage" => Event::Auxiliary(tokens(entry)),
            "message" => match message(line, &msg, &mut malformed) {
                Some(e) => e,
                None => {
                    session.malformed += 1;
                    return;
                }
            },
            _ => return,
        };
        session.has_activity = true;
        let time = timestamp(entry, &msg);
        if !selected(time) {
            session.malformed += malformed;
            session.undated += usize::from(time.is_none());
            return;
        }
        let request = match &event {
            Event::Assistant { usage, .. } => Some((usage, &msg, None)),
            Event::Auxiliary(usage) => {
                let raw = id(entry, "purpose");
                Some((usage, entry, Some(purpose(raw.as_deref()))))
            }
            _ => None,
        }
        .map(|(usage, record, purpose)| Request {
            purpose,
            context: usage.context(),
            cost: cost(record),
            model: models.then(|| model(record)).flatten(),
        });
        session.records.push(Record {
            key: entry_key(entry),
            time,
            line,
            event,
            request,
            malformed,
        });
    })?;
    Ok(journal.map(|journal| {
        session.parent = journal.parent;
        session.malformed += journal.malformed;
        session.oversized = journal.oversized;
        // Declared history of another session is a head start.
        session.start = start.filter(|s| session.inherited == 0 && s.requested && selected(s.time));
        session
    }))
}
