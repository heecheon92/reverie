use reverie::{GroupBy, ReflectOptions, format_report, reflect};
use std::collections::HashSet;
use std::io::{self, Write};
use std::process::ExitCode;

const HELP: &str = "Reverie · Observe Oh My Pi sessions locally

Usage: reverie reflect [options]

  --sessions PATH         OMP directory or one .jsonl file (default: active OMP data root)
  --exclude NAME          Skip a relative file or project directory, repeatable
  --last 7d               Rolling event window in days or hours (default: all dates)
  --large-output-bytes N  Minimum inline text size in bytes (default: 16384)
  --context-threshold N   Also count requests above N context tokens
  --group-by LIST         Request statistics by week, session, model or a
                          combination such as week,model. Shows model names
  --json                  Print complete structured evidence
  --show-sources          Include private source filenames
  -h, --help              Show this help

Reads local files only. No model calls, telemetry or configuration changes.";

const INVALID: &str = "Invalid options. See reverie reflect --help.";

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

fn parse(args: &[String]) -> Result<Option<(ReflectOptions, bool)>, &'static str> {
    let mut args = args.iter().map(String::as_str);
    match args.next() {
        None | Some("--help" | "-h") => return Ok(None),
        Some("reflect") => {}
        _ => return Err("Expected 'reflect'. See reverie --help."),
    }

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
            "--large-output-bytes" => raw_threshold = Some(value()?),
            "--context-threshold" => raw_context = Some(value()?),
            "--group-by" => {
                options.group_by = dimensions(value()?)
                    .ok_or("--group-by accepts week, session and model, separated by commas.")?;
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
    Ok(Some((options, seen.contains("--json"))))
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
    let Some((options, json)) = parse(&args)? else {
        return Ok(emit(HELP, ExitCode::SUCCESS));
    };
    let report = reflect(&options).map_err(|e| e.to_string())?;
    let scan = &report.scan;
    let d = &report.diagnostics;
    let failed = (scan.files > 0 || scan.unreadable_directories > 0)
        && d.rejected_files + d.unreadable_files == scan.files;
    let text = if json {
        let Ok(text) = serde_json::to_string_pretty(&report) else {
            let _ = writeln!(io::stderr(), "reverie: Could not serialize report.");
            return Ok(ExitCode::FAILURE);
        };
        text
    } else {
        format_report(&report)
    };
    Ok(emit(&text, ExitCode::from(u8::from(failed))))
}

fn main() -> ExitCode {
    run().unwrap_or_else(|message| {
        let _ = writeln!(io::stderr(), "reverie: {message}");
        ExitCode::from(2)
    })
}
