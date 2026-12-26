//! Read-only, local Oh My Pi retrospectives.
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
mod analyze;
mod exposure;
mod format;
mod history;
mod omp;
mod report;
mod requests;
mod session;

use chrono::{DateTime, SecondsFormat, Utc};
use exposure::Collector;
use indexmap::IndexMap;
use requests::SubagentRequest;
use std::{collections::HashSet, fmt, ops::RangeInclusive, path::PathBuf, time::SystemTime};

pub use exposure::*;
pub use format::{exposure::format_exposure, format_report};
pub use history::Source;
pub use report::*;

const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

#[derive(Debug)]
pub struct ReflectOptions {
    /// A local file or directory. None selects the active OMP data root.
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
    /// Opt in to private, relative source filenames.
    pub show_sources: bool,
}

impl Default for ReflectOptions {
    fn default() -> Self {
        Self {
            sessions: None,
            exclude: Vec::new(),
            last: None,
            now_ms: None,
            large_output_bytes: 16_384,
            context_threshold: None,
            group_by: Vec::new(),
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
    let found = omp::discover(options.sessions.as_deref(), &options.exclude)?;
    let mut report = Report {
        schema_version: 1,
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
    let models = by.contains(&GroupBy::Model);
    let since = range.as_ref().map(|r| *r.start());
    let mut subagents = omp::Subagents::default();
    let mut started_by = Vec::new();
    for (index, source) in found.files.into_iter().enumerate() {
        // A subagent can have activity in the window when its parent has none.
        omp::subagents(&source.path, since, &mut subagents);
        started_by.resize(subagents.files.len(), (index + 1, source.relative.clone()));
        let d = &mut report.diagnostics;
        let session = match omp::read_session(&source.path, range.as_ref(), models, &mut seen) {
            Ok(Some(s)) => s,
            Ok(None) => {
                d.rejected_files += 1;
                continue;
            }
            Err(_) => {
                d.unreadable_files += 1;
                continue;
            }
        };
        d.malformed += session.malformed;
        d.oversized += session.oversized;
        d.inherited_entries_skipped += session.inherited;
        d.copied_entries_skipped += session.copied;
        d.missing_timestamp += session.undated;
        if !session.has_activity {
            report.scan.empty += 1;
            continue;
        }
        if session.events.is_empty() {
            if session.copied > 0 {
                report.scan.copied += 1;
            } else {
                report.scan.outside_window += 1;
            }
            continue;
        }
        d.parent_sessions += usize::from(session.parent);
        let number = index + 1;
        log.requests
            .extend(session.requests.into_iter().map(|r| (number, r)));
        log.compactions
            .extend(session.compactions.into_iter().map(|t| (number, t)));
        let alias = format!("S{number}");
        if let Some(sources) = &mut report.sources {
            sources.insert(alias.clone(), source.relative);
        }
        analyze::analyze(session.events, &alias, &mut report);
    }
    // Read after every selected session, so history a subagent copied stays with
    // the original and the main numbers never depend on subagents.
    let mut scan = SubagentScan {
        files: subagents.files.len() + subagents.unmodified,
        unmodified: subagents.unmodified,
        advisor_files: subagents.advisors,
        compressed_files: subagents.compressed,
        unreadable_directories: subagents.unreadable_directories,
        ..Default::default()
    };
    if scan.files + scan.advisor_files + scan.compressed_files + scan.unreadable_directories > 0 {
        let mut requests = Vec::new();
        let files = subagents.files.iter().zip(started_by).enumerate();
        for (agent, (path, (session, relative))) in files {
            let read = match omp::read_session(path, range.as_ref(), models, &mut seen) {
                Ok(Some(read)) => read,
                Ok(None) => {
                    scan.rejected_files += 1;
                    continue;
                }
                Err(_) => {
                    scan.unreadable_files += 1;
                    continue;
                }
            };
            scan.malformed += read.malformed;
            scan.oversized += read.oversized;
            scan.missing_timestamp += read.undated;
            scan.copied_entries_skipped += read.copied;
            if let Some(sources) = &mut report.sources
                && !read.requests.is_empty()
            {
                sources.entry(format!("S{session}")).or_insert(relative);
            }
            requests.extend(read.requests.into_iter().map(|request| SubagentRequest {
                session,
                agent,
                request,
            }));
        }
        log.subagents = Some(requests);
        report.subagent_scan = Some(scan);
    }
    report.requests = log.summarize(options.context_threshold);
    if !by.is_empty() {
        report.groups = Some(log.group(by, options.context_threshold, since, end)?);
    }
    for f in &report.findings {
        report.suggestions.insert(f.kind(), f.suggestion());
    }
    Ok(report)
}

/// Replay each selected journal and estimate exposure. Reads local files only.
pub fn exposure(options: &ExposureOptions) -> Result<ExposureReport, InputError> {
    let selection = Selection::new(options.last.as_deref(), options.now_ms)?;
    let found = omp::discover(options.sessions.as_deref(), &options.exclude)?;
    let mut scan = ExposureScan {
        files: found.files.len(),
        excluded: found.excluded,
        unreadable_directories: found.unreadable_directories,
        ..Default::default()
    };
    let mut diagnostics = ExposureDiagnostics::default();
    let mut sources = options.show_sources.then(IndexMap::new);
    let mut collector = Collector::default();
    for (index, file) in found.files.into_iter().enumerate() {
        let history = match omp::read_history(&file.path) {
            Ok(Some(history)) => history,
            Ok(None) => {
                scan.rejected_files += 1;
                continue;
            }
            Err(_) => {
                scan.unreadable_files += 1;
                continue;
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
                sources.insert(alias, file.relative);
            }
        }
    }
    Ok(collector.report(selection.window, scan, diagnostics, sources))
}
