//! The Codex CLI adapter. docs/codex.md lists the sources for the shapes read here.
use crate::{
    InputError,
    adapter::{Adapter, Discovery, Source, Subagents, Transcript},
    discover::untouched_since,
    jsonl::{Line, Lines, Object, counter, get, id},
    parallel,
    session::{
        Action, Call, Compaction, Event, Key, Outcome, Record, Request, Session, Tokens, ToolKind,
    },
    shell::{self, missing_commands},
};
use chrono::DateTime;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    env, fs, io,
    mem::{replace, take},
    ops::RangeInclusive,
    path::{Path, PathBuf, absolute},
};

const INVALID_ROOT: InputError = InputError(
    "Specify a readable Codex home, sessions directory or rollout file with --sessions.",
);

pub(crate) struct Codex;

impl Adapter for Codex {
    fn discover(
        &self,
        sessions: Option<&Path>,
        exclude: &[String],
    ) -> Result<Discovery, InputError> {
        let root = sessions.map_or_else(default_root, |path| Ok(path.into()))?;
        discover(root, exclude)
    }

    /// Codex keeps subagents among the sessions, each naming its parent in its header.
    fn subagents(&self, selected: &Discovery, since: Option<i64>) -> Subagents {
        let mut found = Subagents::default();
        let files = &selected.candidates;
        let mut threads = Vec::new();
        parallel::in_order(files, |path| header(path), |_, header| threads.push(header));
        let by_id: HashMap<&str, &Thread> = threads
            .iter()
            .flatten()
            .map(|thread| (thread.id.as_str(), thread))
            .collect();
        let paths: HashMap<&Path, usize> = selected
            .files
            .iter()
            .enumerate()
            .map(|(top, source)| (source.path.as_path(), top))
            .collect();
        let tops: HashMap<&str, usize> = files
            .iter()
            .zip(&threads)
            .filter_map(|(path, thread)| {
                Some((thread.as_ref()?.id.as_str(), *paths.get(path.as_path())?))
            })
            .collect();
        for (path, thread) in files.iter().zip(&threads) {
            let Some(thread) = thread else { continue };
            let Role::Agent(purpose) = thread.role else {
                continue;
            };
            // A subagent selected as a single file is already read as a session.
            if paths.contains_key(path.as_path()) {
                continue;
            }
            let session = ancestor(thread, &by_id);
            let Some(top) = session.and_then(|id| tops.get(id)) else {
                // Under an unselected session, or under none that was found.
                found.unattached += usize::from(session.is_none() && !untouched_since(path, since));
                continue;
            };
            if untouched_since(path, since) {
                found.unmodified += 1;
                continue;
            }
            found.files.push(Transcript {
                path: path.clone(),
                top: *top,
                purpose,
            });
        }
        // Names begin with a time, which puts a subagent before those forked from it.
        found
            .files
            .sort_by(|a, b| a.path.file_name().cmp(&b.path.file_name()));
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
    Ok(match env::var_os("CODEX_HOME").filter(|s| !s.is_empty()) {
        Some(dir) => dir.into(),
        None => env::home_dir().ok_or(INVALID_ROOT)?.join(".codex"),
    })
}

/// Codex's home keeps current and archived sessions in two directories.
const STORES: [&str; 2] = ["archived_sessions", "sessions"];

fn real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|info| info.is_dir())
}

fn is_rollout(name: &str) -> bool {
    name.ends_with(".jsonl") || name.ends_with(".jsonl.zst")
}

/// Session files in `dir` and up to `depth` levels below it. Codex sorts them into
/// folders for the year, month and day.
fn walk(dir: &Path, depth: usize, files: &mut Vec<PathBuf>, unreadable: &mut usize) {
    let Ok(listing) = fs::read_dir(dir) else {
        *unreadable += 1;
        return;
    };
    let mut names = HashSet::new();
    for entry in listing.flatten() {
        let (Ok(kind), Ok(name)) = (entry.file_type(), entry.file_name().into_string()) else {
            continue;
        };
        if kind.is_dir() && depth > 0 {
            walk(&entry.path(), depth - 1, files, unreadable);
        } else if kind.is_file() && name.starts_with("rollout-") && is_rollout(&name) {
            names.insert(name);
        }
    }
    // While Codex compresses a file both exist, and the plain one is the live one.
    let current = names.iter().filter(|name| {
        name.strip_suffix(".zst")
            .is_none_or(|plain| !names.contains(plain))
    });
    files.extend(current.map(|name| dir.join(name)));
}

fn rollouts(root: &Path, unreadable: &mut usize) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let stores = STORES.map(|name| root.join(name));
    if stores.iter().any(|dir| real_dir(dir)) {
        for dir in stores.iter().filter(|dir| real_dir(dir)) {
            walk(dir, 3, &mut files, unreadable);
        }
    } else {
        walk(root, 3, &mut files, unreadable);
    }
    files.sort_unstable();
    files
}

/// The home that `root` is or belongs to.
fn home(root: &Path) -> Option<&Path> {
    if STORES.iter().any(|name| real_dir(&root.join(name))) {
        return Some(root);
    }
    let store = root.ancestors().take(5).find(|dir| {
        dir.file_name()
            .is_some_and(|name| STORES.iter().any(|store| name == *store))
            && real_dir(dir)
    })?;
    store.parent()
}

/// Remove excluded files, before any is opened. A name is the file or a folder above it.
fn skip_excluded(
    files: &mut Vec<PathBuf>,
    base: &Path,
    exclude: &[String],
) -> Result<usize, InputError> {
    let names: HashSet<&str> = exclude.iter().map(String::as_str).collect();
    let mut unmatched = names.clone();
    files.retain(|path| {
        let above = path
            .strip_prefix(base)
            .into_iter()
            .flat_map(Path::ancestors);
        let mut keep = true;
        for name in above.filter_map(Path::to_str) {
            // The last name above a file is empty and stands for the root.
            if !name.is_empty() && names.contains(name) {
                unmatched.remove(name);
                keep = false;
            }
        }
        keep
    });
    if !unmatched.is_empty() {
        return Err(InputError(
            "An --exclude name did not match. No session files read. Check spelling and case.",
        ));
    }
    Ok(names.len())
}

fn discover(root: PathBuf, exclude: &[String]) -> Result<Discovery, InputError> {
    // Remove a trailing slash so symlink_metadata checks the link itself.
    let root: PathBuf = absolute(root)
        .map_err(|_| INVALID_ROOT)?
        .components()
        .collect();
    let info = fs::symlink_metadata(&root).map_err(|_| INVALID_ROOT)?;
    if info.is_symlink() {
        return Err(INVALID_ROOT);
    }
    // Paths are compared below, so resolve `..` and links above the root.
    let root = fs::canonicalize(root).map_err(|_| INVALID_ROOT)?;
    let name = root.file_name().and_then(|name| name.to_str());
    let base = if info.is_dir() {
        fs::read_dir(&root).map_err(|_| INVALID_ROOT)?;
        root.as_path()
    } else if info.is_file() && name.is_some_and(is_rollout) {
        root.parent().ok_or(INVALID_ROOT)?
    } else {
        return Err(INVALID_ROOT);
    };
    let mut result = Discovery::default();
    let unreadable = &mut result.unreadable_directories;
    // A subagent can start on a later day than its session or be archived separately,
    // so look through the whole home. Outside one, stay within the root.
    let mut files = match home(&root) {
        Some(home) => rollouts(home, unreadable),
        None if info.is_dir() => rollouts(&root, unreadable),
        None => {
            let mut beside = Vec::new();
            walk(base, 0, &mut beside, unreadable);
            beside.sort_unstable();
            beside
        }
    };
    // A file chosen by name can have any name, or a copy that is still being compressed.
    if info.is_file() && !files.contains(&root) {
        files.push(root.clone());
    }
    result.excluded = skip_excluded(&mut files, base, exclude)?;
    let mut select = |path: &Path| {
        if let Some(relative) = path.strip_prefix(base).ok().and_then(Path::to_str) {
            result.files.push(Source {
                path: path.into(),
                relative: relative.into(),
            });
        }
    };
    if info.is_dir() {
        // Keep a file without a valid header, so that it is reported as rejected.
        parallel::in_order(
            &files,
            |path| !path.starts_with(&root) || header(path).is_some_and(|t| t.role != Role::Main),
            |index, skip| {
                if !skip {
                    select(&files[index]);
                }
            },
        );
    } else if files.contains(&root) {
        // A single file can be a subagent, to look at it on its own.
        Lines::open(&root).map_err(|_| INVALID_ROOT)?;
        select(&root);
    }
    result.candidates = files;
    Ok(result)
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Main,
    /// With a name for a task Codex started itself, None for a subagent.
    Agent(Option<&'static str>),
}

/// The header of a session file.
struct Thread {
    id: String,
    role: Role,
    parent: Option<String>,
    /// The session at the top of the tree, or its own ID.
    session: Option<String>,
}

fn role(source: Option<&Value>) -> Role {
    let Some(Value::Object(source)) = source else {
        return Role::Main;
    };
    let Some(kind) = source.get("subagent").or_else(|| source.get("internal")) else {
        return Role::Main;
    };
    // An unknown task keeps its requests out of the main numbers without naming it.
    Role::Agent(
        match kind.as_str().or_else(|| kind.get("other")?.as_str()) {
            None => None,
            Some("compact") => Some("compaction"),
            Some("guardian") => Some("guardian"),
            Some("memory_consolidation") => Some("memory"),
            Some("review") => Some("review"),
            Some(_) => Some("other"),
        },
    )
}

impl Thread {
    fn new(meta: &Object) -> Option<Self> {
        let source: Option<Value> = get(meta, "source");
        // Older versions named the parent only here.
        let spawned = source.as_ref().and_then(|source| {
            let parent = source.pointer("/subagent/thread_spawn/parent_thread_id")?;
            Some(parent.as_str()?.to_owned())
        });
        Some(Self {
            id: id(meta, "id")?,
            role: role(source.as_ref()),
            parent: id(meta, "parent_thread_id").or(spawned),
            session: id(meta, "session_id"),
        })
    }
}

/// The `session_meta` at the top of a file. None if it is not a Codex session.
fn meta<'a>(line: Option<Line<'a>>) -> Option<Object<'a>> {
    let Some(Line::Object(entry)) = line else {
        return None;
    };
    (id(&entry, "type").as_deref() == Some("session_meta"))
        .then(|| get(&entry, "payload"))
        .flatten()
}

fn header(path: &Path) -> Option<Thread> {
    let mut lines = Lines::open(path).ok()?;
    Thread::new(&meta(lines.next().ok()?)?)
}

/// The session a subagent belongs to, directly or through others. None if it is gone.
fn ancestor<'a>(thread: &'a Thread, by_id: &HashMap<&str, &'a Thread>) -> Option<&'a str> {
    let main = |id: &str| by_id.get(id).filter(|t| t.role == Role::Main);
    let mut current = thread;
    // A damaged file can name itself as its own ancestor.
    for _ in 0..by_id.len() {
        let Some(parent) = current.parent.as_deref().and_then(|id| by_id.get(id)) else {
            break;
        };
        if parent.role == Role::Main {
            return Some(&parent.id);
        }
        current = parent;
    }
    // The session can remain after a subagent in between was deleted.
    let session = thread.session.as_deref().and_then(main)?;
    Some(&session.id)
}

fn digest(value: &impl Serialize) -> Option<Key> {
    Some(Sha256::digest(serde_json::to_vec(value).ok()?).into())
}

/// Input, cached input, cache writes, output and total as Codex wrote them.
type Counts = [Option<u64>; 5];

fn counts(holder: &Object, name: &str) -> Option<Counts> {
    let usage: Object = get(holder, name)?;
    Some(
        [
            "input_tokens",
            "cached_input_tokens",
            "cache_write_input_tokens",
            "output_tokens",
            "total_tokens",
        ]
        .map(|name| counter(&usage, name)),
    )
}

/// What a running total added since an earlier one. None if it started over.
fn added(sum: Counts, before: Counts) -> Option<Counts> {
    let mut added = sum;
    for (count, before) in added.iter_mut().zip(before) {
        *count = match (*count, before) {
            (Some(count), Some(before)) => Some(count.checked_sub(before)?),
            (None, None) => None,
            _ => return None,
        };
    }
    Some(added)
}

/// Codex's input count includes cached tokens.
fn tokens([input, cached, written, output, total]: Counts) -> Tokens {
    let cached_input = cached.unwrap_or(0) + written.unwrap_or(0);
    Tokens {
        uncached_input: input.and_then(|input| input.checked_sub(cached_input)),
        output,
        cache_read: cached,
        cache_write: written,
        total,
    }
}

/// The text of a tool result. None if it has only images.
fn text(output: &Object) -> Option<String> {
    if let Some(text) = get::<String>(output, "output") {
        return Some(text);
    }
    let parts: Vec<Object> = get(output, "output")?;
    parts
        .iter()
        .filter_map(|part| get::<String>(part, "text"))
        .reduce(|all, part| all + &part)
}

fn is_shell(name: &str) -> bool {
    matches!(
        name,
        "exec_command" | "write_stdin" | "shell" | "shell_command"
    )
}

enum Command {
    Exited { code: i64, timeout: bool },
    Running { process: u64 },
}

/// The commands a shell could not find, from the text of a shell tool.
fn missing(text: &str) -> Vec<Key> {
    if !text.contains(shell::MESSAGE) {
        return Vec::new();
    }
    let wrapper: Option<Value> = text
        .starts_with('{')
        .then(|| serde_json::from_str(text).ok())
        .flatten();
    let output = wrapper.as_ref().and_then(|w| w.get("output")?.as_str());
    missing_commands(output.unwrap_or(text))
}

/// What a shell tool says above the output of its command, or in its JSON wrapper.
/// None if the command never ran, for example because a hook blocked it.
fn command(text: &str) -> Option<Command> {
    let exited = |code: i64, output: &str| Command::Exited {
        code,
        timeout: output.starts_with("command timed out after "),
    };
    if text.starts_with('{') {
        let wrapper: Value = serde_json::from_str(text).ok()?;
        let code = wrapper.pointer("/metadata/exit_code")?.as_i64()?;
        return Some(exited(code, wrapper.get("output")?.as_str()?));
    }
    let (header, output) = text.split_once("\nOutput:")?;
    let value = |start: &str| header.lines().find_map(|line| line.strip_prefix(start));
    let code = value("Process exited with code ").or_else(|| value("Exit code: "));
    if let Some(code) = code {
        return Some(exited(code.parse().ok()?, output.trim_start_matches('\n')));
    }
    let process = value("Process running with session ID ")?.parse().ok()?;
    Some(Command::Running { process })
}

/// An item Codex lists once it is done. None for one that is not a tool call, or that
/// the user ran.
fn action(line: usize, time: Option<i64>, script: Option<usize>, item: &Object) -> Option<Action> {
    let tool = match id(item, "type")?.as_str() {
        "CommandExecution" => ToolKind::Shell,
        "FileChange" | "McpToolCall" => ToolKind::Other,
        _ => return None,
    };
    if id(item, "source").as_deref() == Some("user_shell") {
        return None;
    }
    let shell = tool == ToolKind::Shell;
    let declined = id(item, "status").as_deref() == Some("declined");
    let code = get::<i64>(item, "exit_code").filter(|_| !declined);
    let output = get::<String>(item, "aggregated_output")
        .filter(|_| shell)
        .unwrap_or_default();
    let message = code
        .filter(|code| *code != 0 && !output.trim().is_empty())
        .and_then(|code| digest(&(code, &output)));
    Some(Action {
        key: digest(&("script", id(item, "id")?)),
        time,
        script,
        call: line,
        result: line,
        tool,
        command: get::<Value>(item, "command")
            .filter(|command| shell && command.is_array())
            .and_then(|command| digest(&(command, id(item, "cwd")))),
        outcome: match code {
            _ if !shell => Outcome::Success,
            None => Outcome::Unknown,
            Some(0) => Outcome::Success,
            Some(_) => Outcome::Error,
        },
        message,
        missing: missing_commands(&output),
    })
}

/// Calls made so far in a file, and where commands still run in the background.
#[derive(Default)]
struct Calls {
    made: HashMap<String, (String, Option<Key>)>,
    running: HashMap<u64, Option<Key>>,
}

impl Calls {
    /// Hash only the comparison fields. No command or path survives the record.
    fn key(&self, name: &str, call: &Object, cwd: Option<&str>) -> Option<Key> {
        if !is_shell(name) {
            return None;
        }
        let arguments: String = get(call, "arguments")?;
        let arguments: Object = serde_json::from_str(&arguments).ok()?;
        if name == "write_stdin" {
            // Waiting for a command stands for the command itself.
            return *self.running.get(&get(&arguments, "session_id")?)?;
        }
        let command: Value = get(&arguments, "cmd").or_else(|| get(&arguments, "command"))?;
        let folder = id(&arguments, "workdir");
        digest(&(command, folder.as_deref().or(cwd)))
    }

    fn call(&mut self, line: usize, call: &Object, kind: &str, cwd: Option<&str>) -> Option<Call> {
        let call_id = id(call, "call_id")?;
        let name = id(call, "name").unwrap_or_else(|| kind.into());
        let key = self.key(&name, call, cwd);
        self.made.insert(call_id.clone(), (name.clone(), key));
        Some(Call {
            line,
            id: call_id,
            name,
            key,
        })
    }

    fn result(&mut self, output: &Object) -> Option<Event> {
        let id = id(output, "call_id")?;
        // Results do not repeat the tool's name. A call has one result, so move it.
        let made = self.made.get_mut(&id);
        let (name, key) = made.map_or_else(Default::default, |(name, key)| (take(name), *key));
        let text = text(output);
        let shell = is_shell(&name);
        let outcome = if !shell {
            // Codex records no outcome for other tools, and no finding needs one.
            Outcome::Success
        } else {
            match command(text.as_deref().unwrap_or_default()) {
                None => Outcome::Unknown,
                Some(Command::Exited { timeout: true, .. }) => Outcome::Timeout,
                Some(Command::Exited { code: 0, .. }) => Outcome::Success,
                Some(Command::Exited { .. }) => Outcome::Error,
                // It started. A later call reports how it ended.
                Some(Command::Running { process }) => {
                    self.running.insert(process, key);
                    Outcome::Success
                }
            }
        };
        Some(Event::Result {
            id,
            name,
            missing: match &text {
                Some(text) if shell => missing(text),
                _ => Vec::new(),
            },
            tool: if shell {
                ToolKind::Shell
            } else {
                ToolKind::Other
            },
            bytes: text.map(|text| text.len() as u64),
            outcome,
            content: None,
        })
    }
}

/// A file's records so far, with the response whose usage has not been recorded yet.
#[derive(Default)]
struct Log {
    records: Vec<Record>,
    open: Option<usize>,
}

impl Log {
    fn push(&mut self, line: usize, time: Option<i64>, key: Option<Key>, event: Event) -> usize {
        self.records.push(Record {
            key,
            line,
            time,
            event,
            request: None,
            malformed: 0,
        });
        self.records.len() - 1
    }

    /// The calls of a response come before its usage, and their results can too.
    fn response(&mut self, line: usize, time: Option<i64>) -> usize {
        self.open.unwrap_or_else(|| {
            let event = Event::Assistant {
                calls: Vec::new(),
                usage: Tokens::default(),
            };
            let index = self.push(line, time, None, event);
            self.open = Some(index);
            index
        })
    }

    fn finish(
        &mut self,
        line: usize,
        time: Option<i64>,
        key: Option<Key>,
        counts: Counts,
        model: Option<String>,
    ) -> usize {
        let index = self.response(line, time);
        self.open = None;
        let record = &mut self.records[index];
        record.key = key;
        if let Event::Assistant { usage, .. } = &mut record.event {
            *usage = tokens(counts);
        }
        record.request = Some(Request {
            purpose: None,
            context: counts[0].filter(|n| *n > 0),
            cost: None,
            model,
        });
        index
    }
}

fn read_session(
    path: &Path,
    range: Option<&RangeInclusive<i64>>,
    models: bool,
    subagent: bool,
) -> io::Result<Option<Session>> {
    let mut lines = Lines::open(path)?;
    let (thread, start, provider, mut cwd, forked) = {
        let Some(meta) = meta(lines.next()?) else {
            return Ok(None);
        };
        (
            id(&meta, "id"),
            counter(&meta, "subagent_history_start_ordinal").unwrap_or(0),
            id(&meta, "model_provider"),
            id(&meta, "cwd"),
            id(&meta, "forked_from_id").is_some(),
        )
    };
    let mut session = Session {
        parent: forked,
        ..Session::default()
    };
    let mut log = Log::default();
    let mut calls = Calls::default();
    let mut model: Option<String> = None;
    let mut conversation = None;
    // The last token count, and usage that the next one will repeat.
    let mut total = None;
    let mut latest = None;
    let mut recorded: Vec<Counts> = Vec::new();
    let mut last_response: Option<(String, usize, Counts)> = None;
    let mut actions = Vec::new();
    // Where the last script started.
    let mut script = None;
    let mut copied = false;
    for line in 2.. {
        let entry = match lines.next()? {
            None => break,
            Some(Line::Blank) => continue,
            Some(Line::Oversized) => {
                session.oversized += 1;
                continue;
            }
            Some(Line::Malformed) => {
                session.malformed += 1;
                continue;
            }
            Some(Line::Object(entry)) => entry,
        };
        let (Some(kind), Some(payload)) = (id(&entry, "type"), get::<Object>(&entry, "payload"))
        else {
            session.malformed += 1;
            continue;
        };
        // A subagent's file can begin with a copy of its parent's, header included, up
        // to `start`. Codex also set `start` when it upgraded old files. There it covers
        // the subagent's own work, and copies are recognized by their counts instead.
        let inherited = start > 0 && counter(&entry, "ordinal").is_some_and(|n| n < start);
        copied |= inherited && kind == "session_meta";
        let own = !(copied && inherited);
        session.inherited += usize::from(!own);
        let time = id(&entry, "timestamp")
            .and_then(|time| DateTime::parse_from_rfc3339(&time).ok())
            .map(|time| time.timestamp_millis());
        let named = |model: Option<String>| {
            let model = model.filter(|_| models)?;
            Some(match &provider {
                Some(provider) => format!("{provider}/{model}"),
                None => model,
            })
        };
        let subtype = id(&payload, "type").unwrap_or_default();
        match (kind.as_str(), subtype.as_str()) {
            ("turn_context", _) => {
                model = id(&payload, "model").or(model);
                cwd = id(&payload, "cwd").or(cwd);
            }
            ("event_msg", "token_count") => {
                // Also sent to update rate limits, without any new usage.
                let Some(info) = get::<Object>(&payload, "info") else {
                    continue;
                };
                let sum = counts(&info, "total_token_usage");
                let last = counts(&info, "last_token_usage");
                let unchanged = replace(&mut latest, last) == last;
                let before = replace(&mut total, sum);
                if sum == before {
                    continue;
                }
                let Some(last) = last.filter(|_| own) else {
                    continue;
                };
                // A copy in a fork repeats the running total. The session it was forked
                // from can have lost the original when Codex upgraded its file, so other
                // forks in the family count as well.
                let key = digest(&(&thread, sum, last));
                session.family.extend(key.zip(digest(&(sum, last))));
                // A response cut short adds to the total and leaves the last usage alone.
                let usage = sum
                    .zip(before)
                    .filter(|_| unchanged)
                    .and_then(|(sum, before)| added(sum, before))
                    .unwrap_or(last);
                let known = |usage| recorded.iter().position(|known| *known == usage);
                if let Some(index) = known(usage).or_else(|| known(last)) {
                    recorded.remove(index);
                    continue;
                }
                // Without input it is Codex's own estimate and not a request.
                if usage[0].unwrap_or(0) == 0 {
                    continue;
                }
                let model = named(model.clone());
                conversation.clone_from(&model);
                log.finish(line, time, key, usage, model);
                session.has_activity = true;
            }
            _ if !own => {}
            ("token_usage_record", _) => {
                let (Some(usage), Some(response)) =
                    (counts(&payload, "usage"), id(&payload, "response_id"))
                else {
                    session.malformed += 1;
                    continue;
                };
                // The count follows soon. Do not let a damaged file collect these.
                if recorded.len() == 16 {
                    recorded.remove(0);
                }
                recorded.push(usage);
                let model = named(id(&payload, "model").or_else(|| model.clone()));
                conversation.clone_from(&model);
                let index = log.finish(line, time, digest(&response), usage, model);
                last_response = Some((response, index, usage));
                session.has_activity = true;
            }
            ("compacted", _) => {
                let response = id(&payload, "compaction_response_id");
                // Codex records the request that wrote the summary like any other.
                if let Some((known, index, usage)) = &last_response
                    && response.as_ref() == Some(known)
                {
                    // No count repeats it.
                    recorded.retain(|known| known != usage);
                    let record = &mut log.records[*index];
                    if let Event::Assistant { usage, .. } = record.event {
                        record.event = Event::Auxiliary(usage);
                    }
                    if let Some(request) = &mut record.request {
                        request.purpose = Some("compaction");
                    }
                }
                session.compactions.push(Compaction {
                    key: id(&payload, "window_id")
                        .or(response)
                        .and_then(|id| digest(&id)),
                    time,
                    model: conversation.clone(),
                });
            }
            ("event_msg", "task_started" | "turn_aborted") => log.open = None,
            // A safety check can leave its usage only here, in the session it served.
            ("event_msg", "raw_response_completed") => {
                let (Some(guardian), Some(usage)) = (
                    get::<Object>(&payload, "guardian"),
                    counts(&payload, "token_usage"),
                ) else {
                    continue;
                };
                let key = id(&payload, "response_id").and_then(|id| digest(&id));
                let index = log.push(line, time, key, Event::Auxiliary(tokens(usage)));
                log.records[index].request = Some(Request {
                    purpose: Some("guardian"),
                    context: usage[0].filter(|n| *n > 0),
                    cost: None,
                    model: named(id(&guardian, "model")),
                });
                session.has_activity = true;
            }
            ("event_msg", "item_completed") if !subagent => {
                let item = get::<Object>(&payload, "item");
                actions.extend(item.and_then(|item| action(line, time, script, &item)));
            }
            (
                "response_item",
                "function_call" | "custom_tool_call" | "local_shell_call" | "tool_search_call",
            ) => match calls.call(line, &payload, &subtype, cwd.as_deref()) {
                Some(call) => {
                    if call.name == "exec" {
                        script = Some(line);
                    }
                    let index = log.response(line, time);
                    if let Event::Assistant { calls, .. } = &mut log.records[index].event {
                        calls.push(call);
                    }
                    session.has_activity = true;
                }
                // Codex runs some searches on the server, without an ID or a result.
                None if subtype == "tool_search_call" => {}
                None => session.malformed += 1,
            },
            (
                "response_item",
                "function_call_output" | "custom_tool_call_output" | "tool_search_output",
            ) => match calls.result(&payload) {
                Some(event) => {
                    let key = match &event {
                        Event::Result { id, .. } => digest(id),
                        _ => None,
                    };
                    log.push(line, time, key, event);
                    session.has_activity = true;
                }
                None if subtype == "tool_search_output" => {}
                None => session.malformed += 1,
            },
            ("response_item", "message") if id(&payload, "role").as_deref() == Some("user") => {
                log.push(line, time, None, Event::Other);
                session.has_activity = true;
            }
            _ => {}
        }
    }
    session.records = log.records;
    let selected = |time: Option<i64>| range.is_none_or(|r| time.is_some_and(|t| r.contains(&t)));
    // Codex also lists actions of ordinary calls, under the ID of the call.
    if !actions.is_empty() {
        let direct = calls.made.keys().filter_map(|id| digest(&("script", id)));
        let direct: HashSet<_> = direct.collect();
        actions.retain(|a: &Action| !a.key.is_some_and(|key| direct.contains(&key)));
        session.actions = actions;
    }
    if range.is_some() {
        session.undated += session.records.iter().filter(|r| r.time.is_none()).count();
        // A fork dates its copies anew, so they can fall inside the window alone.
        let outside = session.records.iter().filter(|r| !selected(r.time));
        session.outside = outside.filter_map(|record| record.key).collect();
        let outside = session.actions.iter().filter(|a| !selected(a.time));
        session.outside.extend(outside.filter_map(|a| a.key));
        session.actions.retain(|action| selected(action.time));
        session.records.retain(|record| selected(record.time));
        session.compactions.retain(|c| selected(c.time));
    }
    Ok(Some(session))
}
