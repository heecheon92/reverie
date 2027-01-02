use chrono::{DateTime, NaiveDate, NaiveTime};
use reverie::{
    ExposureOptions, GroupBy, Harness, ReflectOptions, exposure, format_exposure, format_report,
    reflect,
};
use std::collections::HashSet;
use std::io::{self, Write};
use std::process::ExitCode;

const HELP: &str = "Reverie · Observe coding agent sessions locally

Usage: reverie reflect [options]    Patterns, tokens and context per request
       reverie exposure [options]   Estimate which content later requests carried

  --sessions PATH         Session directory or one session file (default: the harness's
                          active data root)
  --exclude NAME          Skip a relative file or directory, repeatable
  --last 7d               Rolling event window in days or hours (default: all dates)
  --json                  Print complete structured evidence
  --show-sources          Include private source filenames
  -h, --help              Show this help

For reflect only
  --harness NAME          Whose sessions to read, omp, claude-code or codex
                          (default: omp). exposure reads OMP sessions only
  --large-output-bytes N  Minimum inline text size in bytes (default: 16384)
  --context-threshold N   Also count requests above N context tokens
  --group-by LIST         Request statistics by week, session, model or a
                          combination such as week,model. Shows model names
  --split-at WHEN         Also split request statistics into before and after a date
                          (from 00:00 UTC) or a time such as 2026-03-02T09:00:00+09:00

Reads local files only. No model calls, telemetry or configuration changes.";

const INVALID: &str = "Invalid options. See reverie --help.";

enum Command {
    Reflect(ReflectOptions),
    Exposure(ExposureOptions),
}

// The original CLI accepted any Number spelling that yielded a positive safe integer.
fn threshold(raw: &str) -> Option<u64> {
    let raw = raw.trim();
    for (prefix, radix) in [("0x", 16), ("0b", 2), ("0o", 8)] {
        if raw.get(..2).is_some_and(|s| s.eq_ignore_ascii_case(prefix)) {
            return u64::from_str_radix(&raw[2..], radix).ok();
        }
    }
    let numeric: f64 = raw.parse().ok()?;
    (numeric.fract() == 0.0 && numeric > 0.0).then_some(numeric as u64)
}

fn dimensions(raw: &str) -> Option<Vec<GroupBy>> {
    raw.split(',')
        .map(|name| match name {
            "week" => Some(GroupBy::Week),
            "session" => Some(GroupBy::Session),
            "model" => Some(GroupBy::Model),
            _ => None,
        })
        .collect()
}

fn instant(raw: &str) -> Option<i64> {
    if let Ok(date) = raw.parse::<NaiveDate>() {
        return Some(date.and_time(NaiveTime::MIN).and_utc().timestamp_millis());
    }
    Some(DateTime::parse_from_rfc3339(raw).ok()?.timestamp_millis())
}

fn parse(args: &[String]) -> Result<Option<(Command, bool)>, &'static str> {
    let mut args = args.iter().map(String::as_str);
    let reflect = match args.next() {
        None | Some("--help" | "-h") => return Ok(None),
        Some("reflect") => true,
        Some("exposure") => false,
        _ => return Err("Expected 'reflect' or 'exposure'. See reverie --help."),
    };

    let mut options = ReflectOptions::default();
    let mut seen = HashSet::new();
    let mut raw_threshold = None;
    let mut raw_context = None;
    while let Some(arg) = args.next() {
        if arg == "--" && args.len() == 0 {
            break;
        }
        let arg = if arg == "-h" { "--help" } else { arg };
        let (name, inline) = arg
            .split_once('=')
            .map_or((arg, None), |(k, v)| (k, Some(v)));
        if name != "--exclude" && !seen.insert(name) {
            return Err(INVALID);
        }
        let mut value = || {
            inline
                .or_else(|| args.next().filter(|s| *s == "-" || !s.starts_with('-')))
                .ok_or(INVALID)
        };
        match name {
            "--sessions" => options.sessions = Some(value()?.into()),
            "--exclude" => options.exclude.push(value()?.to_owned()),
            "--last" => options.last = Some(value()?.to_owned()),
            "--harness" => {
                options.harness = match value()? {
                    "omp" => Harness::Omp,
                    "claude-code" | "codex" if !reflect => {
                        return Err("exposure reads OMP sessions only.");
                    }
                    "claude-code" => Harness::ClaudeCode,
                    "codex" => Harness::Codex,
                    _ => return Err("--harness accepts omp, claude-code or codex."),
                };
            }
            "--large-output-bytes" if reflect => raw_threshold = Some(value()?),
            "--context-threshold" if reflect => raw_context = Some(value()?),
            "--group-by" if reflect => {
                options.group_by = dimensions(value()?)
                    .ok_or("--group-by accepts week, session and model, separated by commas.")?;
            }
            "--split-at" if reflect => {
                options.split_at_ms = Some(instant(value()?).ok_or(
                    "--split-at requires a date such as 2026-03-02 or a time with its offset.",
                )?);
            }
            "--json" | "--help" | "--show-sources" if inline.is_none() => {}
            _ => return Err(INVALID),
        }
    }
    if seen.contains("--help") {
        return Ok(None);
    }
    if let Some(raw) = raw_threshold {
        options.large_output_bytes =
            threshold(raw).ok_or("--large-output-bytes requires a positive integer.")?;
    }
    if let Some(raw) = raw_context {
        options.context_threshold =
            Some(threshold(raw).ok_or("--context-threshold requires a positive integer.")?);
    }
    options.show_sources = seen.contains("--show-sources");
    let command = if reflect {
        Command::Reflect(options)
    } else {
        Command::Exposure(ExposureOptions {
            sessions: options.sessions,
            exclude: options.exclude,
            last: options.last,
            now_ms: options.now_ms,
            show_sources: options.show_sources,
        })
    };
    Ok(Some((command, seen.contains("--json"))))
}

/// Print a report. An analysis in which every input failed is an error.
fn finish<T: serde::Serialize>(
    report: &T,
    json: bool,
    format: fn(&T) -> String,
    failed: bool,
) -> ExitCode {
    let text = if json {
        let Ok(text) = serde_json::to_string_pretty(report) else {
            let _ = writeln!(io::stderr(), "reverie: Could not serialize report.");
            return ExitCode::FAILURE;
        };
        text
    } else {
        format(report)
    };
    emit(&text, ExitCode::from(u8::from(failed)))
}

fn emit(text: &str, status: ExitCode) -> ExitCode {
    if writeln!(io::stdout().lock(), "{text}").is_err() {
        let _ = writeln!(io::stderr(), "reverie: Could not write output.");
        return ExitCode::FAILURE;
    }
    status
}

fn run() -> Result<ExitCode, String> {
    // Reject undecodable arguments without printing potentially private paths.
    let args = std::env::args_os()
        .skip(1)
        .map(|s| s.into_string().map_err(|_| INVALID))
        .collect::<Result<Vec<_>, _>>()?;
    let Some((command, json)) = parse(&args)? else {
        return Ok(emit(HELP, ExitCode::SUCCESS));
    };
    let failed = |files, directories, bad| (files > 0 || directories > 0) && bad == files;
    Ok(match command {
        Command::Reflect(options) => {
            let report = reflect(&options).map_err(|e| e.to_string())?;
            let (scan, d) = (&report.scan, &report.diagnostics);
            let bad = d.rejected_files + d.unreadable_files;
            let failed = failed(scan.files, scan.unreadable_directories, bad);
            finish(&report, json, format_report, failed)
        }
        Command::Exposure(options) => {
            let report = exposure(&options).map_err(|e| e.to_string())?;
            let scan = &report.scan;
            let bad = scan.rejected_files + scan.unreadable_files;
            let failed = failed(scan.files, scan.unreadable_directories, bad);
            finish(&report, json, format_exposure, failed)
        }
    })
}

fn main() -> ExitCode {
    run().unwrap_or_else(|message| {
        let _ = writeln!(io::stderr(), "reverie: {message}");
        ExitCode::from(2)
    })
}
