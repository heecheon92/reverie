use crate::{Finding, Pair, Report};
use std::cmp::Reverse;
use std::fmt::{Display, Write};

fn number(n: impl Display) -> String {
    let mut text = n.to_string();
    // Insert from the right so each remaining byte index stays valid.
    for i in (1..text.len()).rev().skip(2).step_by(3) {
        text.insert(i, ',');
    }
    text
}

fn count(evidence: &[Pair], same: bool) -> usize {
    evidence
        .iter()
        .filter(|p| p.same_content == Some(same))
        .count()
}

// Rank repeats that returned the same content above longer groups that changed.
fn score(f: &Finding) -> (u64, usize) {
    match f {
        Finding::LargeOutput { bytes, .. } => (*bytes, 0),
        Finding::RecurringBashError { evidence, .. } => (0, evidence.len()),
        Finding::RepeatedRead { evidence, .. } => (count(evidence, true) as u64, evidence.len()),
    }
}

fn content_split(repeats: usize, same: usize, changed: usize) -> String {
    let parts: Vec<_> = [
        (same, "same content"),
        (changed, "changed"),
        (repeats - same - changed, "not comparable"),
    ]
    .iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, label)| format!("{} {label}", number(n)))
    .collect();
    if parts.is_empty() {
        String::new()
    } else {
        format!(" ({})", parts.join(", "))
    }
}

fn evidence(f: &Finding) -> String {
    match f {
        Finding::LargeOutput {
            session,
            result,
            bytes,
        } => format!("{} bytes at {session}:{result}", number(bytes)),
        Finding::RecurringBashError { session, evidence }
        | Finding::RepeatedRead { session, evidence } => {
            let pairs = evidence
                .iter()
                .take(4)
                .map(|p| format!("{}→{}", p.call, p.result))
                .collect::<Vec<_>>();
            let more = if evidence.len() > 4 { ", …" } else { "" };
            let split = if matches!(f, Finding::RepeatedRead { .. }) {
                content_split(
                    evidence.len() - 1,
                    count(evidence, true),
                    count(evidence, false),
                )
            } else {
                String::new()
            };
            format!(
                "{} occurrences in {session}{split} · {}{more}",
                number(evidence.len()),
                pairs.join(", ")
            )
        }
    }
}

fn quote_path(path: &str) -> String {
    let mut result = String::new();
    // Also escape C1 control characters, line breaks and bidirectional overrides.
    for c in serde_json::to_string(path)
        .expect("string serialization")
        .chars()
    {
        if matches!(c, '\u{7f}'..='\u{9f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
            write!(result, "\\u{:04x}", c as u32).unwrap();
        } else {
            result.push(c);
        }
    }
    result
}

/// Human-readable summary with up to three examples of each pattern.
/// Serialize the report as JSON for complete evidence.
pub fn format_report(report: &Report) -> String {
    let s = &report.summary;
    let d = &report.diagnostics;
    let scan = &report.scan;
    let u = &report.usage;
    let mut lines = vec![
        "Reverie · OMP retrospective".into(),
        match &report.window {
            Some(w) => format!("{} through {}", w.from, w.to),
            None => "All recorded dates".into(),
        },
        String::new(),
        format!(
            "Sessions analyzed {} · Files scanned {} · Exclusions matched {}",
            s.sessions, scan.files, scan.excluded
        ),
    ];
    if s.sessions == 0 {
        lines.push("No matching session activity. Check the source and time window.".into());
    } else {
        lines.extend([
            format!(
                "Tool calls {} · Results {} · Matched pairs {}",
                number(s.tool_calls),
                number(s.tool_results),
                number(s.matched)
            ),
            format!(
                "Repeated reads {}{} · Successful read results {}",
                s.repeated_reads,
                content_split(
                    s.repeated_reads,
                    s.repeated_reads_same_content,
                    s.repeated_reads_changed
                ),
                s.successful_reads
            ),
            format!(
                "Recorded bash errors {} · Recurring commands {} · Timeouts {}",
                s.bash_errors, s.recurring_bash_groups, s.bash_timeouts
            ),
            format!(
                "Large outputs {} (≥ {} bytes) · Results with text {}",
                s.large_outputs,
                number(report.large_output_bytes),
                s.measured_outputs
            ),
            String::new(),
            format!(
                "Reported tokens · Assistant messages {} · Auxiliary calls {}",
                s.assistant_messages, s.auxiliary_calls
            ),
        ]);
        let count = s.assistant_messages + s.auxiliary_calls;
        for (label, measure) in [
            ("Input", &u.input),
            ("Output", &u.output),
            ("Cache read", &u.cache_read),
            ("Cache write", &u.cache_write),
            ("Total", &u.total_tokens),
        ] {
            let value = match measure.sum {
                None => "unavailable".into(),
                Some(n) if measure.reported == count => number(n),
                Some(n) => format!("{} (partial, {}/{count})", number(n), measure.reported),
            };
            lines.push(format!("  {label:<12} {value}"));
        }
    }
    let notes = [
        (scan.outside_window, "files without activity in window"),
        (scan.empty, "files without activity"),
        (scan.copied, "files with only copied activity"),
        (scan.unreadable_directories, "unreadable directories"),
        (d.rejected_files, "invalid or unsupported files"),
        (d.unreadable_files, "unreadable files"),
        (d.malformed, "malformed records or blocks"),
        (d.oversized, "lines over 16 MiB skipped"),
        (
            d.missing_timestamp,
            if report.window.is_some() {
                "undated events excluded"
            } else {
                "undated events included"
            },
        ),
        (
            d.parent_sessions,
            "sessions with a parent (possible overlap)",
        ),
        (d.inherited_entries_skipped, "inherited entries skipped"),
        (d.copied_entries_skipped, "copied entries skipped"),
        (d.unmatched_calls, "unmatched calls"),
        (d.unmatched_results, "unmatched results"),
        (d.unknown_outcomes, "unknown result outcomes"),
    ];
    if notes.iter().any(|(n, _)| *n > 0) {
        lines.extend([String::new(), "Coverage".into()]);
        for (n, label) in notes {
            if n > 0 {
                lines.push(format!("  {n} {label}"));
            }
        }
    }
    if !report.findings.is_empty() {
        lines.extend([
            String::new(),
            "Worth checking · evidence uses call→result or result line numbers".into(),
        ]);
        for (kind, label) in [
            ("repeatedRead", "Repeated reads"),
            ("recurringBashError", "Recurring bash errors"),
            ("largeOutput", "Large outputs"),
        ] {
            let mut items: Vec<_> = report
                .findings
                .iter()
                .filter(|f| f.kind() == kind)
                .collect();
            if items.is_empty() {
                continue;
            }
            items.sort_by_key(|f| Reverse(score(f)));
            lines.extend([String::new(), label.into()]);
            for item in items.iter().take(3) {
                lines.push(format!("  {}", evidence(item)));
            }
            if items.len() > 3 {
                lines.push(format!("  + {} more in --json", items.len() - 3));
            }
            lines.push(format!("  {}", items[0].suggestion()));
        }
        if report.sources.is_none() {
            lines.extend([
                String::new(),
                "Use --show-sources locally to map S numbers to filenames.".into(),
            ]);
        }
    } else if s.sessions > 0 {
        lines.extend([
            String::new(),
            "No patterns met the reporting criteria.".into(),
        ]);
    }
    if let Some(sources) = &report.sources
        && s.sessions > 0
    {
        lines.extend([String::new(), "Source files (private)".into()]);
        for (alias, path) in sources {
            lines.push(format!("  {alias} {}", quote_path(path)));
        }
    }
    lines.join("\n")
}
