//! Read-only, local retrospectives of coding agent sessions.
//!
//! ```
//! use reverie::{ReflectOptions, reflect, format_report};
//! let options = ReflectOptions {
//!     sessions: Some("tests/fixtures/demo.jsonl".into()),
//!     ..Default::default()
//! };
//! let report = reflect(&options)?;
//! assert_eq!(report.summary.repeated_reads, 1);
//! println!("{}", format_report(&report));
//! # Ok::<(), reverie::InputError>(())
//! ```
mod adapter;
mod analyze;
mod claude_code;
mod codex;
mod discover;
mod exposure;
mod format;
mod history;
mod jsonl;
mod omp;
mod parallel;
mod report;
mod requests;
mod session;
mod shell;

use adapter::{Adapter, Replay, Transcript};
use chrono::{DateTime, SecondsFormat, Utc};
use exposure::Collector;
use indexmap::IndexMap;
use requests::SubagentRequest;
use session::Event;
use std::{collections::HashSet, fmt, ops::RangeInclusive, path::PathBuf, time::SystemTime};

pub use exposure::*;
pub use format::{exposure::format_exposure, format_report};
pub use history::Source;
pub use report::*;

const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

#[derive(Debug)]
pub struct ReflectOptions {
    pub harness: Harness,
    /// A local file or directory. None selects the harness's active data root.
    pub sessions: Option<PathBuf>,
    pub exclude: Vec<String>,
    /// A rolling event window, e.g. "7d" or "24h". None includes all dates.
    pub last: Option<String>,
    /// Fixed end of the window in epoch milliseconds for reproducible reports.
    pub now_ms: Option<i64>,
    pub large_output_bytes: u64,
    /// Count requests whose context is above this many tokens. None skips the count.
    pub context_threshold: Option<u64>,
    /// Dimensions for request statistics. Combine them to compare like with like.
    /// Grouping by model opts in to recorded provider and model names.
    pub group_by: Vec<GroupBy>,
    /// An instant in epoch milliseconds, such as a change to the setup. Request
    /// statistics are then also split into before and after it.
    pub split_at_ms: Option<i64>,
    /// Opt in to private, relative source filenames.
    pub show_sources: bool,
}

impl Default for ReflectOptions {
    fn default() -> Self {
        Self {
            harness: Harness::default(),
            sessions: None,
            exclude: Vec::new(),
            last: None,
            now_ms: None,
            large_output_bytes: 16_384,
            context_threshold: None,
            group_by: Vec::new(),
            split_at_ms: None,
            show_sources: false,
        }
    }
}

/// Only static messages are surfaced to callers. Never include private input.
#[derive(Debug, Clone, Copy)]
pub struct InputError(pub(crate) &'static str);

impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for InputError {}

fn window(last: &str, end: i64) -> Result<RangeInclusive<i64>, InputError> {
    const BAD: InputError = InputError("Use a positive duration such as --last 7d or --last 24h.");
    let (digits, unit) = if let Some(days) = last.strip_suffix('d') {
        (days, 86_400_000)
    } else if let Some(hours) = last.strip_suffix('h') {
        (hours, 3_600_000)
    } else {
        return Err(BAD);
    };
    if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BAD);
    }
    let delta = digits
        .parse::<i64>()
        .ok()
        .and_then(|n| n.checked_mul(unit))
        .ok_or(BAD)?;
    let start = end.checked_sub(delta).ok_or(BAD)?;
    Ok(start..=end)
}

fn iso(ms: i64) -> Result<String, InputError> {
    DateTime::from_timestamp_millis(ms)
        .map(|t| t.to_rfc3339_opts(SecondsFormat::Millis, true))
        .ok_or(InputError(
            "Use a positive duration such as --last 7d or --last 24h.",
        ))
}

/// The end of the report and the optional window before it.
struct Selection {
    end: i64,
    range: Option<RangeInclusive<i64>>,
    window: Option<Window>,
}

impl Selection {
    fn new(last: Option<&str>, now_ms: Option<i64>) -> Result<Self, InputError> {
        let end =
            now_ms.unwrap_or_else(|| DateTime::<Utc>::from(SystemTime::now()).timestamp_millis());
        let range = last.map(|last| window(last, end)).transpose()?;
        let window = match &range {
            Some(r) => Some(Window {
                from: iso(*r.start())?,
                to: iso(*r.end())?,
            }),
            None => None,
        };
        Ok(Self { end, range, window })
    }
}

/// Scan a selection synchronously. Inspect scan and diagnostics for incomplete coverage.
/// No model calls, writes, agent activation or persistent index.
pub fn reflect(options: &ReflectOptions) -> Result<Report, InputError> {
    match options.harness {
        Harness::Omp => reflect_with(&omp::Omp, options),
        Harness::ClaudeCode => reflect_with(&claude_code::ClaudeCode, options),
        Harness::Codex => reflect_with(&codex::Codex, options),
    }
}

fn reflect_with(adapter: &impl Adapter, options: &ReflectOptions) -> Result<Report, InputError> {
    let Selection { end, range, window } = Selection::new(options.last.as_deref(), options.now_ms)?;
    if !(1..=MAX_SAFE_INTEGER).contains(&options.large_output_bytes) {
        return Err(InputError(
            "--large-output-bytes requires a positive integer.",
        ));
    }
    if options
        .context_threshold
        .is_some_and(|n| !(1..=MAX_SAFE_INTEGER).contains(&n))
    {
        return Err(InputError(
            "--context-threshold requires a positive integer.",
        ));
    }
    let by = &options.group_by;
    if (1..by.len()).any(|i| by[..i].contains(&by[i])) {
        return Err(InputError("--group-by accepts each dimension once."));
    }
    let found = adapter.discover(options.sessions.as_deref(), &options.exclude)?;
    let mut report = Report {
        schema_version: 1,
        harness: options.harness,
        window,
        large_output_bytes: options.large_output_bytes,
        scan: Scan {
            files: found.files.len(),
            excluded: found.excluded,
            unreadable_directories: found.unreadable_directories,
            ..Scan::default()
        },
        subagent_scan: None,
        summary: Summary::default(),
        scripts: None,
        usage: Usage::default(),
        requests: Requests::default(),
        groups: None,
        diagnostics: Diagnostics::default(),
        findings: Vec::new(),
        suggestions: Default::default(),
        sources: options.show_sources.then(Default::default),
    };
    let mut seen = HashSet::new();
    let mut log = requests::Log::default();
    let mut missing = analyze::Missing::default();
    let models = by.contains(&GroupBy::Model);
    let since = range.as_ref().map(|r| *r.start());
    // A subagent can have activity even if its parent is unreadable or outside the window.
    let subagents = adapter.subagents(&found, since);
    let mut families = vec![HashSet::new(); found.files.len()];
    let read_main = |source: &adapter::Source| {
        adapter.read_session(&source.path, range.as_ref(), models, false)
    };
    parallel::in_order(&found.files, read_main, |index, result| {
        let d = &mut report.diagnostics;
        let mut session = match result {
            Ok(Some(s)) => s,
            Ok(None) => {
                d.rejected_files += 1;
                return;
            }
            Err(_) => {
                d.unreadable_files += 1;
                return;
            }
        };
        let copied = session.merge(&mut seen, &mut families[index]);
        d.malformed += session.malformed;
        d.oversized += session.oversized;
        d.inherited_entries_skipped += session.inherited;
        d.copied_entries_skipped += copied;
        d.unpriced_sessions += usize::from(session.unpriced);
        d.missing_timestamp += session.undated;
        // A selected compaction belongs to this file even without selected activity.
        let number = index + 1;
        if (!session.records.is_empty() || !session.compactions.is_empty())
            && let Some(sources) = &mut report.sources
        {
            sources.insert(format!("S{number}"), found.files[index].relative.clone());
        }
        log.add_main(number, &mut session);
        if session.records.is_empty() {
            if !session.has_activity {
                report.scan.empty += 1;
            } else if copied > 0 {
                report.scan.copied += 1;
            } else {
                report.scan.outside_window += 1;
            }
            return;
        }
        d.parent_sessions += usize::from(session.parent);
        let alias = format!("S{number}");
        let events = session.records.into_iter().map(|r| (r.line, r.event));
        analyze::analyze(events, &alias, &mut missing, &mut report);
        analyze::analyze_scripts(&session.actions, &alias, &mut missing, &mut report);
    });
    missing.report(&mut report);
    // Read after every selected session, so history a subagent copied stays with
    // the original and the main numbers never depend on subagents.
    if let Some(mut scan) = subagents.scan() {
        let mut requests = Vec::new();
        let read_agent =
            |file: &Transcript| adapter.read_session(&file.path, range.as_ref(), models, true);
        parallel::in_order(&subagents.files, read_agent, |agent, result| {
            let mut read = match result {
                Ok(Some(read)) => read,
                Ok(None) => {
                    scan.rejected_files += 1;
                    return;
                }
                Err(_) => {
                    scan.unreadable_files += 1;
                    return;
                }
            };
            let Transcript { top, purpose, .. } = subagents.files[agent];
            scan.copied_entries_skipped += read.merge(&mut seen, &mut families[top]);
            scan.malformed += read.malformed;
            scan.oversized += read.oversized;
            scan.missing_timestamp += read.undated;
            let session = top + 1;
            log.starts.extend(read.start.take().map(|s| (session, s)));
            let mut active = false;
            for record in read.records {
                let Some(mut request) = record.request else {
                    continue;
                };
                active = true;
                if purpose.is_some() {
                    if let Event::Assistant { usage, .. } = record.event {
                        report.summary.auxiliary_calls += 1;
                        report.usage.record(usage);
                    }
                    request.purpose = purpose;
                    log.requests.push((session, record.time, request));
                } else {
                    requests.push(SubagentRequest {
                        session,
                        agent,
                        time: record.time,
                        request,
                    });
                }
            }
            if let Some(sources) = &mut report.sources
                && active
            {
                sources
                    .entry(format!("S{session}"))
                    .or_insert_with(|| found.files[top].relative.clone());
            }
        });
        log.subagents = Some(requests);
        report.subagent_scan = Some(scan);
    }
    log.settle_costs(range.as_ref());
    if let Some(sources) = &mut report.sources {
        for (session, _) in &log.costs {
            sources
                .entry(format!("S{session}"))
                .or_insert_with(|| found.files[session - 1].relative.clone());
        }
    }
    report.requests = log.summarize(options.context_threshold);
    let split = options.split_at_ms;
    if !by.is_empty() || split.is_some() {
        report.groups = Some(log.group(by, split, options.context_threshold, since, end)?);
    }
    for f in &report.findings {
        report.suggestions.insert(f.kind(), f.suggestion());
    }
    Ok(report)
}

/// Replay each selected OMP journal and estimate exposure. Reads local files only.
pub fn exposure(options: &ExposureOptions) -> Result<ExposureReport, InputError> {
    let selection = Selection::new(options.last.as_deref(), options.now_ms)?;
    let adapter = omp::Omp;
    let found = adapter.discover(options.sessions.as_deref(), &options.exclude)?;
    let mut scan = ExposureScan {
        files: found.files.len(),
        excluded: found.excluded,
        unreadable_directories: found.unreadable_directories,
        ..Default::default()
    };
    let mut diagnostics = ExposureDiagnostics::default();
    let mut sources = options.show_sources.then(IndexMap::new);
    let mut collector = Collector::default();
    let read = |file: &adapter::Source| adapter.read_history(&file.path);
    parallel::in_order(&found.files, read, |index, result| {
        let history = match result {
            Ok(Some(history)) => history,
            Ok(None) => {
                scan.rejected_files += 1;
                return;
            }
            Err(_) => {
                scan.unreadable_files += 1;
                return;
            }
        };
        diagnostics.malformed += history.malformed;
        diagnostics.oversized += history.oversized;
        let alias = format!("S{}", index + 1);
        if collector.replay(&history, &alias, selection.range.as_ref()) {
            // Other files do not affect the result, so their gaps are not reported.
            diagnostics.broken_parents += history.broken_parents;
            diagnostics.unsupported_edits += history.unsupported_edits;
            scan.sessions += 1;
            if let Some(sources) = &mut sources {
                sources.insert(alias, found.files[index].relative.clone());
            }
        }
    });
    Ok(collector.report(selection.window, scan, diagnostics, sources))
}
