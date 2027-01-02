//! The Claude Code adapter. Its transcript format is internal to Claude Code and not
//! documented. docs/claude-code.md lists the sources for the shapes read here.
use crate::{
    InputError,
    adapter::{Adapter, Discovery, Subagents, Transcript},
    discover::{discover, untouched_since},
    jsonl::{Line, Lines, Object, counter, get, id},
    session::{
        Action, Call, Compaction, CostTotal, Event, Key, Outcome, Record, Request, Session, Tokens,
        ToolKind,
    },
    shell::{self, missing_commands},
};
use chrono::DateTime;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    env, fs, io,
    ops::RangeInclusive,
    path::{Path, PathBuf},
};

const INVALID_ROOT: InputError =
    InputError("Specify a readable Claude Code projects directory or .jsonl file with --sessions.");

pub(crate) struct ClaudeCode;

impl Adapter for ClaudeCode {
    fn discover(
        &self,
        sessions: Option<&Path>,
        exclude: &[String],
    ) -> Result<Discovery, InputError> {
        let root = sessions.map_or_else(default_root, |path| Ok(path.into()))?;
        discover(root, exclude, INVALID_ROOT)
    }

    fn subagents(&self, selected: &Discovery, since: Option<i64>) -> Subagents {
        let mut found = Subagents::default();
        for (top, source) in selected.files.iter().enumerate() {
            let session = source.path.with_extension("");
            let dir = session.join("subagents");
            // The leaf checks keep a symlinked directory from leading elsewhere.
            let real = |dir| fs::symlink_metadata(dir).is_ok_and(|info| info.is_dir());
            if real(&session) && real(&dir) {
                transcripts(&dir, top, since, &mut found);
            }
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

fn default_root() -> Result<PathBuf, InputError> {
    let config = match env::var_os("CLAUDE_CONFIG_DIR").filter(|s| !s.is_empty()) {
        Some(dir) => dir.into(),
        None => env::home_dir().ok_or(INVALID_ROOT)?.join(".claude"),
    };
    Ok(config.join("projects"))
}

/// Claude Code's own side tasks save transcripts next to those of subagents, with
/// the task's name after `agent-a`.
const SIDE_TASKS: &[(&str, &str)] = &[
    ("agent-acompact-", "compaction"),
    ("agent-aprompt_suggestion-", "prompt-suggestion"),
    ("agent-asession_memory-", "session-memory"),
    ("agent-aside_question-", "side-question"),
];

/// Subagents of subagents share the directory. Workflows add folders inside it.
fn transcripts(dir: &Path, top: usize, since: Option<i64>, found: &mut Subagents) {
    let Ok(listing) = fs::read_dir(dir) else {
        found.unreadable_directories += 1;
        return;
    };
    let mut entries: Vec<_> = listing
        .flatten()
        .filter_map(|entry| {
            Some((
                entry.file_name().into_string().ok()?,
                entry.file_type().ok()?,
            ))
        })
        .collect();
    entries.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
    for (name, kind) in entries {
        let path = dir.join(&name);
        if kind.is_dir() {
            transcripts(&path, top, since, found);
        } else if kind.is_file() && name.starts_with("agent-") && name.ends_with(".jsonl") {
            if untouched_since(&path, since) {
                found.unmodified += 1;
                continue;
            }
            let task = SIDE_TASKS.iter().find(|(start, _)| name.starts_with(start));
            found.files.push(Transcript {
                path,
                top,
                purpose: task.map(|(_, purpose)| *purpose),
            });
        }
    }
}

fn digest(value: &impl Serialize) -> Option<Key> {
    Some(Sha256::digest(serde_json::to_vec(value).ok()?).into())
}

fn timestamp(entry: &Object) -> Option<i64> {
    let time = DateTime::parse_from_rfc3339(&id(entry, "timestamp")?).ok()?;
    Some(time.timestamp_millis())
}

fn tokens(usage: &Object) -> Tokens {
    Tokens {
        uncached_input: counter(usage, "input_tokens"),
        output: counter(usage, "output_tokens"),
        cache_read: counter(usage, "cache_read_input_tokens"),
        cache_write: counter(usage, "cache_creation_input_tokens"),
        total: None,
    }
}

/// A response that consults the advisor takes several calls, and its counters add
/// them up. The largest call says how large the context was.
fn largest_call(usage: &Object) -> Option<u64> {
    let calls: Vec<Object> = get(usage, "iterations").unwrap_or_default();
    calls
        .iter()
        .filter(|call| id(call, "type").as_deref() == Some("message"))
        .filter_map(|call| tokens(call).context())
        .max()
        .or_else(|| tokens(usage).context())
}

fn dollars(object: &Object, key: &str) -> Option<f64> {
    get::<f64>(object, key).filter(|n| n.is_finite() && *n >= 0.0)
}

/// Totals since `startTime`, for every request Claude Code made, background requests
/// and subagents included.
fn cost_totals(entry: &Object, time: Option<i64>, models: bool) -> Vec<CostTotal> {
    let Some(run) = get::<u64>(entry, "startTime").and_then(|start| digest(&start)) else {
        return Vec::new();
    };
    let total = |model, cost| CostTotal {
        run,
        time,
        model,
        cost,
    };
    if models {
        let usage: BTreeMap<String, Object> = get(entry, "modelUsage").unwrap_or_default();
        return usage
            .into_iter()
            .filter_map(|(model, usage)| Some(total(Some(model), dollars(&usage, "costUSD")?)))
            .collect();
    }
    dollars(entry, "totalCostUSD")
        .map(|cost| total(None, cost))
        .into_iter()
        .collect()
}

// Lines of one response repeat its usage. An early one can hold a partial output count.
fn larger(a: Tokens, b: Tokens) -> Tokens {
    Tokens {
        uncached_input: a.uncached_input.max(b.uncached_input),
        output: a.output.max(b.output),
        cache_read: a.cache_read.max(b.cache_read),
        cache_write: a.cache_write.max(b.cache_write),
        total: None,
    }
}

// Compaction can copy the last response into the next transcript with its counters
// set to zero. No real response reports that.
fn zeroed(usage: &Tokens) -> bool {
    usage.uncached_input == Some(0)
        && [usage.output, usage.cache_read, usage.cache_write]
            .iter()
            .all(|n| n.unwrap_or(0) == 0)
}

// Hash only the comparison fields. No command or path survives the record.
fn comparison_key(name: &str, block: &Object, entry: &Object) -> Option<Key> {
    match name {
        // Value keeps object keys sorted, whatever their order in the file.
        "Read" => digest(&get::<Value>(block, "input").filter(Value::is_object)?),
        "Bash" => {
            let input: Object = get(block, "input")?;
            digest(&(id(&input, "command")?, id(entry, "cwd")))
        }
        _ => None,
    }
}

fn calls(line: usize, message: &Object, entry: &Object, malformed: &mut usize) -> Vec<Call> {
    let Some(blocks) = get::<Vec<Object>>(message, "content") else {
        *malformed += 1;
        return Vec::new();
    };
    let tools = blocks
        .iter()
        .filter(|block| id(block, "type").as_deref() == Some("tool_use"));
    tools
        .filter_map(|block| {
            let (Some(id), Some(name)) = (id(block, "id"), id(block, "name")) else {
                *malformed += 1;
                return None;
            };
            let key = comparison_key(&name, block, entry);
            Some(Call {
                line,
                id,
                name,
                key,
            })
        })
        .collect()
}

/// The text of a tool result. None if it has only images or references.
fn text(block: &Object) -> Option<String> {
    if let Some(text) = get::<String>(block, "content") {
        return Some(text);
    }
    let parts: Vec<Object> = get(block, "content")?;
    parts
        .iter()
        .filter(|part| id(part, "type").as_deref() == Some("text"))
        .filter_map(|part| get::<String>(part, "text"))
        .reduce(|all, part| all + &part)
}

/// A failed command starts with its exit code. Any other error on a command means it
/// was refused, blocked or interrupted, which says nothing about the command. A timeout
/// without its notice looks like any other failure.
fn outcome(name: &str, block: &Object, text: Option<&str>) -> Outcome {
    if get(block, "is_error") != Some(true) {
        return Outcome::Success;
    }
    if name != "Bash" {
        return Outcome::Error;
    }
    let mut lines = text.unwrap_or_default().lines();
    if !lines.next().is_some_and(|s| s.starts_with("Exit code ")) {
        Outcome::Unknown
    } else if lines
        .take(2)
        .any(|s| s.starts_with("Command timed out after "))
    {
        Outcome::Timeout
    } else {
        Outcome::Error
    }
}

/// The commands a shell could not find during an action inside a script. The message
/// holds the output only if the action failed. Otherwise it is in the details.
fn missing_inside(text: Option<&str>, entry: &Object) -> Vec<Key> {
    let mut missing = missing_commands(text.unwrap_or_default());
    if entry
        .get("toolUseResult")
        .is_some_and(|raw| raw.get().contains(shell::MESSAGE))
    {
        let detail: Object = get(entry, "toolUseResult").unwrap_or_default();
        for stream in ["stdout", "stderr"] {
            let output: String = get(&detail, stream).unwrap_or_default();
            missing.extend(missing_commands(&output));
        }
    }
    missing
}

fn tool(name: &str) -> ToolKind {
    match name {
        "Read" => ToolKind::ReadFile,
        "Bash" => ToolKind::Shell,
        _ => ToolKind::Other,
    }
}

fn result(block: &Object, entry: &Object, names: &HashMap<String, String>) -> Option<Event> {
    let call = id(block, "tool_use_id")?;
    // Results do not repeat the tool's name.
    let name = names.get(&call).cloned().unwrap_or_default();
    let text = text(block);
    let outcome = outcome(&name, block, text.as_deref());
    let tool = tool(&name);
    // For content it already showed, Claude Code can return a short note instead.
    let note = get::<Object>(entry, "toolUseResult")
        .is_some_and(|detail| id(&detail, "type").as_deref() == Some("file_unchanged"))
        || text
            .as_deref()
            .is_some_and(|text| text.starts_with("<identical to result ["));
    let content = (name == "Read" && !note)
        .then(|| block.get("content"))
        .flatten()
        .map(|raw| Sha256::digest(raw.get()).into());
    let missing = match &text {
        Some(text) if tool == ToolKind::Shell => missing_commands(text),
        _ => Vec::new(),
    };
    Some(Event::Result {
        id: call,
        name,
        tool,
        missing,
        bytes: text.map(|text| text.len() as u64),
        outcome,
        content,
    })
}

#[derive(PartialEq, Eq, Hash)]
enum Identity {
    Request(String, String),
    /// Without a request ID. Some gateways also reuse one message ID for every
    /// response, so the input counts have to tell them apart.
    Counts(String, [Option<u64>; 3]),
}

fn read_session(
    path: &Path,
    range: Option<&RangeInclusive<i64>>,
    models: bool,
    subagent: bool,
) -> io::Result<Option<Session>> {
    let mut lines = Lines::open(path)?;
    let mut session = Session::default();
    let mut recognized = false;
    // Where each response was recorded, or None if it was not selected.
    let mut responses: HashMap<Identity, Option<usize>> = HashMap::new();
    let mut names = HashMap::new();
    // Actions without a result so far, and the last script that returned.
    let mut running: HashMap<String, (usize, String)> = HashMap::new();
    let mut script = None;
    let mut conversation = None;
    let mut latest = None;
    let selected = |time: Option<i64>| range.is_none_or(|r| time.is_some_and(|t| r.contains(&t)));
    for line in 1.. {
        let parsed = match lines.next()? {
            None => break,
            Some(Line::Blank) => continue,
            Some(Line::Oversized) if recognized => {
                session.oversized += 1;
                continue;
            }
            Some(Line::Oversized | Line::Malformed) => None,
            Some(Line::Object(entry)) => id(&entry, "type").map(|kind| (kind, entry)),
        };
        let Some((kind, entry)) = parsed else {
            if !recognized {
                return Ok(None);
            }
            session.malformed += 1;
            continue;
        };
        // An OMP or Codex file, which would otherwise look like a session without activity.
        if kind == "session" || kind == "session_meta" {
            return Ok(None);
        }
        recognized = true;
        if kind == "cost-state" {
            session.costs.extend(cost_totals(&entry, latest, models));
            session.unpriced |=
                selected(latest) && get(&entry, "hasUnknownModelCost") == Some(true);
            continue;
        }
        let compaction =
            kind == "system" && id(&entry, "subtype").as_deref() == Some("compact_boundary");
        if !compaction && kind != "assistant" && kind != "user" {
            continue;
        }
        let time = timestamp(&entry);
        latest = time.or(latest);
        let uuid = id(&entry, "uuid").and_then(|uuid| digest(&uuid));
        // A branch copies its parent's entries and names their origin.
        let copied = get::<Object>(&entry, "forkedFrom")
            .is_some_and(|from| id(&from, "sessionId") != id(&entry, "sessionId"));
        session.parent |= copied;
        session.inherited += usize::from(copied);
        if compaction {
            if !copied && selected(time) {
                session.compactions.push(Compaction {
                    key: uuid,
                    time,
                    model: conversation.clone(),
                });
            }
            continue;
        }
        // A call made inside a REPL script. Its result went to the script, not to the
        // model. The result of the script itself is an ordinary entry, which Claude Code
        // writes before the script's actions.
        let inside = get(&entry, "isVirtual") == Some(true);
        if inside && (subagent || copied) {
            continue;
        }
        let Some(message) = get::<Object>(&entry, "message") else {
            session.malformed += 1;
            continue;
        };
        if inside && kind == "user" {
            let blocks: Vec<Object> = get(&message, "content").unwrap_or_default();
            for block in &blocks {
                let made = id(block, "tool_use_id").and_then(|id| running.remove(&id));
                if let Some((index, name)) = made {
                    let action = &mut session.actions[index];
                    action.result = line;
                    let text = text(block);
                    action.outcome = outcome(&name, block, text.as_deref());
                    if action.tool == ToolKind::Shell {
                        action.missing = missing_inside(text.as_deref(), &entry);
                    }
                    // The first line is only the exit code.
                    action.message = text
                        .filter(|_| action.outcome == Outcome::Error)
                        .filter(|text| text.lines().skip(1).any(|line| !line.trim().is_empty()))
                        .and_then(|text| digest(&text));
                }
            }
            continue;
        }
        if inside {
            if !selected(time) {
                continue;
            }
            for call in calls(line, &message, &entry, &mut session.malformed) {
                let tool = tool(&call.name);
                session.actions.push(Action {
                    key: digest(&("script", &call.id)),
                    time,
                    script,
                    call: line,
                    result: line,
                    tool,
                    command: call.key.filter(|_| tool == ToolKind::Shell),
                    outcome: Outcome::Unknown,
                    message: None,
                    missing: Vec::new(),
                });
                running.insert(call.id, (session.actions.len() - 1, call.name));
            }
            continue;
        }
        if kind == "user" {
            if copied {
                continue;
            }
            session.has_activity = true;
            let blocks: Vec<Object> = get(&message, "content").unwrap_or_default();
            let mut events = Vec::new();
            let mut malformed = 0;
            for block in &blocks {
                if id(block, "type").as_deref() == Some("tool_result") {
                    match result(block, &entry, &names) {
                        Some(event) => events.push(event),
                        None => malformed += 1,
                    }
                }
            }
            let returned =
                |event: &Event| matches!(event, Event::Result { name, .. } if name == "REPL");
            if events.iter().any(returned) {
                script = Some(line);
            }
            if !selected(time) {
                session.malformed += malformed;
                session.undated += usize::from(time.is_none());
                continue;
            }
            if events.is_empty() {
                events.push(Event::Other);
            }
            for event in events {
                session.records.push(Record {
                    key: match &event {
                        Event::Result { id, .. } => digest(id),
                        _ => uuid,
                    },
                    line,
                    time,
                    event,
                    request: None,
                    malformed: std::mem::take(&mut malformed),
                });
            }
            continue;
        }

        // A notice from Claude Code itself, such as an API error.
        let model = id(&message, "model");
        if model.as_deref() == Some("<synthetic>") {
            continue;
        }
        let counters = get::<Object>(&message, "usage").unwrap_or_default();
        let usage = tokens(&counters);
        let side = !subagent && get(&entry, "isSidechain") == Some(true);
        // Include copied and unselected messages, which a later compaction can follow.
        if models && !side && usage.context().is_some() {
            conversation = model.clone();
        }
        let mut malformed = 0;
        let found = calls(line, &message, &entry, &mut malformed);
        names.extend(
            found
                .iter()
                .map(|call| (call.id.clone(), call.name.clone())),
        );
        if copied {
            continue;
        }
        session.has_activity = true;
        // Claude Code writes one line per content block of a response.
        let message_id = id(&message, "id");
        let identity = message_id
            .clone()
            .map(|message| match id(&entry, "requestId") {
                Some(request) => Identity::Request(message, request),
                None => Identity::Counts(
                    message,
                    [usage.uncached_input, usage.cache_read, usage.cache_write],
                ),
            });
        let known = identity.as_ref().and_then(|i| responses.get(i).copied());
        let slot = known.unwrap_or_else(|| {
            let slot = selected(time).then_some(session.records.len());
            if slot.is_some() {
                session.records.push(Record {
                    key: uuid,
                    line,
                    time,
                    event: Event::Assistant {
                        calls: Vec::new(),
                        usage: Tokens::default(),
                    },
                    request: Some(Request {
                        purpose: side.then_some("sidechain"),
                        context: None,
                        cost: None,
                        model: model.filter(|_| models),
                    }),
                    malformed: 0,
                });
            } else {
                session.undated += usize::from(time.is_none());
            }
            if let Some(identity) = identity {
                responses.insert(identity, slot);
            }
            slot
        });
        let Some(record) = slot.map(|i| &mut session.records[i]) else {
            session.malformed += malformed;
            continue;
        };
        record.malformed += malformed;
        let (
            Event::Assistant {
                calls,
                usage: total,
            },
            Some(request),
        ) = (&mut record.event, &mut record.request)
        else {
            unreachable!("responses only point to assistant records");
        };
        *total = larger(*total, usage);
        for call in found {
            if calls.iter().all(|known| known.id != call.id) {
                calls.push(call);
            }
        }
        request.context = request.context.max(largest_call(&counters));
        request.cost = dollars(&entry, "costUSD").or(request.cost);
        // A side transcript can replay a response under another request ID, so copies
        // in other files are recognized by message ID and input counts.
        if let Some(message_id) = message_id {
            record.key = digest(&(
                message_id,
                total.uncached_input,
                total.cache_read,
                total.cache_write,
            ));
        }
    }
    session
        .records
        .retain(|r| !matches!(&r.event, Event::Assistant { usage, .. } if zeroed(usage)));
    Ok(recognized.then_some(session))
}
