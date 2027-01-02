pub(crate) mod exposure;

use crate::{
    CostMeasure, Finding, FirstEdit, Group, Groups, Harness, Pair, Period, Report, RequestStats,
    Requests, SubagentScan, Typical,
};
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

// Rank repeats that returned the same content above longer groups that changed. Inside
// scripts, a command that also succeeded can have waited for something, so those come
// last even if the error stayed the same.
fn score(f: &Finding) -> (u64, usize, usize) {
    match f {
        Finding::MissingCommand { evidence, .. } => (0, 0, evidence.len()),
        Finding::LargeOutput { bytes, .. } => (*bytes, 0, 0),
        Finding::RecurringBashError { evidence, .. } => (0, 0, evidence.len()),
        Finding::RecurringScriptError {
            successes,
            evidence,
            ..
        } => (
            u64::from(*successes == 0),
            count(evidence, true),
            evidence.len(),
        ),
        Finding::RepeatedRead { evidence, .. } => (0, count(evidence, true), evidence.len()),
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

fn pairs(evidence: &[Pair]) -> String {
    let shown: Vec<_> = evidence
        .iter()
        .take(4)
        .map(|p| {
            if p.call == p.result {
                p.call.to_string()
            } else {
                format!("{}→{}", p.call, p.result)
            }
        })
        .collect();
    let more = if evidence.len() > 4 { ", …" } else { "" };
    shown.join(", ") + more
}

fn evidence(f: &Finding) -> String {
    match f {
        Finding::MissingCommand {
            sessions,
            succeeded,
            evidence,
        } => {
            let shown: Vec<_> = evidence
                .iter()
                .take(4)
                .map(|place| format!("{}:{}", place.session, place.result))
                .collect();
            let more = if evidence.len() > 4 { ", …" } else { "" };
            format!(
                "{} results, {} recorded as successful · Sessions {} · {}{more}",
                number(evidence.len()),
                number(succeeded),
                number(sessions),
                shown.join(", ")
            )
        }
        Finding::RecurringScriptError {
            session,
            failures,
            successes,
            evidence,
        } => format!(
            "Failed in {} scripts in {session} ({} failed runs, {} successful, same error again {}) · {}",
            number(evidence.len()),
            number(failures),
            number(successes),
            number(count(evidence, true)),
            pairs(evidence)
        ),
        Finding::LargeOutput {
            session,
            result,
            bytes,
        } => format!("{} bytes at {session}:{result}", number(bytes)),
        Finding::RecurringBashError { session, evidence }
        | Finding::RepeatedRead { session, evidence } => {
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
                "{} occurrences in {session}{split} · {}",
                number(evidence.len()),
                pairs(evidence)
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

fn dollars(amount: f64, decimals: usize) -> String {
    let text = format!("{amount:.decimals$}");
    let (whole, fraction) = text.split_once('.').expect("decimals");
    format!("${}.{fraction}", number(whole))
}

fn cost(measure: &CostMeasure, requests: usize) -> String {
    match measure.rounded_sum() {
        None => "unavailable".into(),
        Some(sum) if measure.reported == requests => dollars(sum, 2),
        Some(sum) => format!(
            "{} (partial, {}/{requests})",
            dollars(sum, 2),
            measure.reported
        ),
    }
}

fn over(stats: &RequestStats) -> Option<String> {
    let n = stats.context.as_ref()?.over_threshold?;
    Some(format!(
        "{} ({:.1}%)",
        number(n),
        n as f64 * 100.0 / stats.measured as f64
    ))
}

fn context_line(stats: &RequestStats) -> String {
    let Some(c) = &stats.context else {
        return "unavailable".into();
    };
    let mut line = format!(
        "P50 {} · P90 {} · P95 {} · Max {}",
        number(c.p50),
        number(c.p90),
        number(c.p95),
        number(c.max)
    );
    if stats.measured < stats.requests {
        write!(line, " (measured {}/{})", stats.measured, stats.requests).unwrap();
    }
    line
}

fn first_edit_lines(edit: &FirstEdit) -> Vec<String> {
    let mut lines = vec![format!(
        "  First edit    Made by {} of {} that began here",
        number(edit.edited),
        number(edit.started)
    )];
    for (label, typical) in [
        ("Calls before it", &edit.calls),
        ("Reads and searches", &edit.lookups),
        ("Context at it", &edit.context),
    ] {
        if let Some(t) = typical {
            lines.push(format!(
                "    {label:<18}  P50 {} · P90 {}",
                number(t.p50),
                number(t.p90)
            ));
        }
    }
    lines
}

fn request_lines(r: &Requests) -> Vec<String> {
    let mut lines = vec![
        String::new(),
        format!(
            "Model requests · Main {} · Side {} · Compactions {}",
            number(r.main.requests),
            number(r.side.requests),
            number(r.compactions)
        ),
    ];
    for (label, stats) in [("Main", &r.main), ("Side", &r.side)] {
        if stats.requests == 0 {
            continue;
        }
        lines.push(format!("  {label} context  {}", context_line(stats)));
        if let (Some(over), Some(threshold)) = (over(stats), r.context_threshold) {
            lines.push(format!(
                "    Above {} tokens  {over} of measured",
                number(threshold)
            ));
        }
        lines.push(format!(
            "  {label} cost     {}",
            cost(&stats.recorded_cost, stats.requests)
        ));
    }
    if !r.side_by_purpose.is_empty() {
        lines.push("  Side requests by purpose".into());
        for (purpose, stats) in r.side_by_purpose.iter().take(8) {
            let median = stats
                .context
                .as_ref()
                .map_or("unavailable".into(), |c| number(c.p50));
            lines.push(format!(
                "    {purpose} {} · P50 context {median} · Cost {}",
                number(stats.requests),
                cost(&stats.recorded_cost, stats.requests)
            ));
        }
        if r.side_by_purpose.len() > 8 {
            lines.push(format!(
                "    + {} more in --json",
                r.side_by_purpose.len() - 8
            ));
        }
    }
    if let (Some(subagents), Some(total)) = (&r.subagents, &r.total_cost) {
        let (own, side) = (&subagents.conversation, &subagents.side);
        lines.extend([
            String::new(),
            format!(
                "Subagents {} · Requests {} · Side {}",
                number(subagents.sessions),
                number(own.requests),
                number(side.requests)
            ),
        ]);
        if own.requests > 0 {
            lines.push(format!("  Context       {}", context_line(own)));
            if let (Some(over), Some(threshold)) = (over(own), r.context_threshold) {
                lines.push(format!(
                    "    Above {} tokens  {over} of measured",
                    number(threshold)
                ));
            }
            let spent = cost(&own.recorded_cost, own.requests);
            lines.push(format!("  Cost          {spent}"));
        }
        if side.requests > 0 {
            let spent = cost(&side.recorded_cost, side.requests);
            lines.push(format!("  Side cost     {spent}"));
        }
        if let Some(edit) = &subagents.first_edit {
            lines.extend(first_edit_lines(edit));
        }
        let all = r.main.requests + r.side.requests + own.requests + side.requests;
        lines.push(format!(
            "Total cost      {} · main, side and subagents",
            cost(total, all)
        ));
    }
    if let Some(saved) = &r.session_cost {
        let sum = saved.rounded_sum();
        lines.push(format!(
            "Session cost    {} · running totals saved by {} sessions, all requests included",
            sum.map_or_else(|| "unavailable".into(), |sum| dollars(sum, 2)),
            number(saved.reported)
        ));
    }
    lines
}

fn group_label(row: &Group) -> String {
    let mut parts = Vec::new();
    parts.extend(row.period.map(|period| match period {
        Period::Before => "Before".into(),
        Period::After => "After".into(),
    }));
    if let Some(week) = &row.week {
        parts.push(format!("{} to {}", &week.from[..10], &week.to[..10]));
    }
    parts.extend(row.session.clone());
    if let Some(model) = &row.model {
        // Model names are untrusted text. Escape them and drop the added quotes.
        let quoted = quote_path(model);
        parts.push(quoted[1..quoted.len() - 1].into());
    }
    parts.join(" · ")
}

fn group_lines(groups: &Groups, threshold: Option<u64>) -> Vec<String> {
    const SHOWN: usize = 20;
    let dash = || String::from("–");
    let mut table = vec![vec![
        "Group".into(),
        "Main".into(),
        "P50".into(),
        "P90".into(),
        "P95".into(),
        "Max".into(),
    ]];
    table[0].extend(threshold.map(|n| format!("Above {}", number(n))));
    table[0].extend(["Compactions", "Main cost", "Per main", "Side", "Side cost"].map(Into::into));
    if groups.rows.iter().any(|row| row.subagents.is_some()) {
        table[0].extend(["Subagent requests", "Subagent cost", "Total cost"].map(Into::into));
    }
    let saved = groups.rows.iter().any(|row| row.session_cost.is_some());
    table[0].extend(saved.then(|| "Session cost".into()));
    for row in groups.rows.iter().take(SHOWN) {
        let mut cells = vec![group_label(row), number(row.main.requests)];
        match &row.main.context {
            Some(c) => cells.extend([c.p50, c.p90, c.p95, c.max].map(number)),
            None => cells.extend([dash(), dash(), dash(), dash()]),
        }
        if threshold.is_some() {
            cells.push(over(&row.main).unwrap_or_else(dash));
        }
        cells.push(number(row.compactions));
        let main = &row.main.recorded_cost;
        let amount = main.rounded_sum();
        cells.push(amount.map_or_else(dash, |sum| dollars(sum, 2)));
        cells.push(amount.map_or_else(dash, |sum| dollars(sum / main.reported as f64, 3)));
        cells.push(number(row.side.requests));
        cells.push(
            row.side
                .recorded_cost
                .rounded_sum()
                .map_or_else(dash, |sum| dollars(sum, 2)),
        );
        if let (Some(subagents), Some(total)) = (&row.subagents, &row.total_cost) {
            let (own, side) = (&subagents.conversation, &subagents.side);
            let spent = CostMeasure::default()
                .merge(&own.recorded_cost)
                .merge(&side.recorded_cost);
            cells.push(number(own.requests + side.requests));
            cells.extend(
                [&spent, total].map(|c| c.rounded_sum().map_or_else(dash, |sum| dollars(sum, 2))),
            );
        }
        if saved {
            let sum = row.session_cost.as_ref().and_then(CostMeasure::rounded_sum);
            cells.push(sum.map_or_else(dash, |sum| dollars(sum, 2)));
        }
        table.push(cells);
    }
    let mut lines = vec![String::new()];
    lines.extend(groups.split_at.iter().map(|at| format!("Split at {at}")));
    lines.push("Request groups · percentiles use measured main requests".into());
    lines.extend(aligned(&table));
    if groups.rows.len() > SHOWN {
        lines.push(format!("  + {} more in --json", groups.rows.len() - SHOWN));
    }
    if groups.ungrouped > 0 {
        lines.push(format!(
            "  {} records without a usable date left out",
            number(groups.ungrouped)
        ));
    }
    lines.extend(first_edit_groups(groups, SHOWN));
    lines
}

fn first_edit_groups(groups: &Groups, shown: usize) -> Vec<String> {
    let rows: Vec<_> = groups
        .rows
        .iter()
        .filter_map(|row| Some((row, row.subagents.as_ref()?.first_edit.as_ref()?)))
        .collect();
    if rows.is_empty() {
        return Vec::new();
    }
    let mut table = vec![
        [
            "Group",
            "Began",
            "Edited",
            "Calls P50",
            "P90",
            "Lookups P50",
            "P90",
            "Context P50",
            "P90",
        ]
        .map(Into::into)
        .to_vec(),
    ];
    for (row, edit) in rows.iter().take(shown) {
        let mut cells = vec![group_label(row), number(edit.started), number(edit.edited)];
        for typical in [&edit.calls, &edit.lookups, &edit.context] {
            let show = |value: fn(&Typical) -> u64| {
                typical
                    .as_ref()
                    .map_or_else(|| "–".into(), |t| number(value(t)))
            };
            cells.extend([show(|t| t.p50), show(|t| t.p90)]);
        }
        table.push(cells);
    }
    let mut lines = vec![
        String::new(),
        "Before the first edit · subagents, by when they began".into(),
    ];
    lines.extend(aligned(&table));
    if rows.len() > shown {
        lines.push(format!("  + {} more in --json", rows.len() - shown));
    }
    lines
}

/// Indent rows and align every column after the first to the right.
fn aligned(table: &[Vec<String>]) -> Vec<String> {
    let widths: Vec<_> = (0..table[0].len())
        .map(|i| {
            table
                .iter()
                .map(|r| r[i].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    table
        .iter()
        .map(|cells| {
            let mut line = format!("  {:<w$}", cells[0], w = widths[0]);
            for (cell, w) in cells.iter().zip(&widths).skip(1) {
                write!(line, "  {cell:>w$}").unwrap();
            }
            line
        })
        .collect()
}

/// Human-readable summary with up to three examples of each pattern.
/// Serialize the report as JSON for complete evidence.
pub fn format_report(report: &Report) -> String {
    let s = &report.summary;
    let d = &report.diagnostics;
    let scan = &report.scan;
    let u = &report.usage;
    let mut lines = vec![
        match report.harness {
            Harness::Omp => "Reverie · OMP retrospective".into(),
            Harness::ClaudeCode => "Reverie · Claude Code retrospective".into(),
            Harness::Codex => "Reverie · Codex retrospective".into(),
        },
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
    let has_records = s.sessions > 0
        || report.requests.compactions > 0
        || report.requests.side.requests > 0
        || report
            .requests
            .subagents
            .as_ref()
            .is_some_and(|a| a.sessions > 0);
    if !has_records {
        lines.push("No matching session activity. Check the source and time window.".into());
    } else if s.sessions > 0 {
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
        ]);
        if let Some(scripts) = &report.scripts {
            lines.push(format!(
                "Inside scripts · Actions {} · Commands {} · Errors {} · Recurring commands {} · Timeouts {} · Unknown {}",
                number(scripts.actions),
                number(scripts.commands),
                number(scripts.errors),
                number(scripts.recurring_groups),
                number(scripts.timeouts),
                number(scripts.unknown_outcomes)
            ));
        }
        lines.extend([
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
    if has_records {
        lines.extend(request_lines(&report.requests));
        let gaps = match report.harness {
            Harness::Omp => None,
            Harness::ClaudeCode => Some(
                "Claude Code does not record most background requests, such as compaction and titles, and usually no cost per request.",
            ),
            Harness::Codex => Some(
                "Codex records no cost, and older versions no compaction requests or actions inside scripts. It reads files with shell commands, so repeated reads are not reported.",
            ),
        };
        lines.extend(gaps.map(Into::into));
        if let Some(groups) = &report.groups {
            lines.extend(group_lines(groups, report.requests.context_threshold));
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
        (
            d.unpriced_sessions,
            "sessions whose saved cost can be wrong, because a model's price was unknown",
        ),
        (d.unmatched_calls, "unmatched calls"),
        (d.unmatched_results, "unmatched results"),
        (d.unknown_outcomes, "unknown result outcomes"),
    ];
    let none = SubagentScan::default();
    let a = report.subagent_scan.as_ref().unwrap_or(&none);
    let notes = notes.into_iter().chain([
        (a.advisor_files, "advisor transcripts not counted"),
        (
            a.compressed_files,
            "compressed subagent files not read, so totals are too low",
        ),
        (
            a.unattached_files,
            "subagent files not counted, because their session is gone or excluded",
        ),
        (a.rejected_files, "invalid or unsupported subagent files"),
        (a.unreadable_files, "unreadable subagent files"),
        (a.unreadable_directories, "unreadable subagent directories"),
        (a.malformed, "malformed records or blocks in subagent files"),
        (a.oversized, "subagent lines over 16 MiB skipped"),
        (a.missing_timestamp, "undated subagent events"),
        (a.copied_entries_skipped, "copied subagent entries skipped"),
    ]);
    let notes: Vec<_> = notes.collect();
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
            ("missingCommand", "Commands the shell could not find"),
            ("repeatedRead", "Repeated reads"),
            ("recurringBashError", "Recurring bash errors"),
            ("recurringScriptError", "Recurring errors inside scripts"),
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
        && !sources.is_empty()
    {
        lines.extend([String::new(), "Source files (private)".into()]);
        for (alias, path) in sources {
            lines.push(format!("  {alias} {}", quote_path(path)));
        }
    }
    lines.join("\n")
}
