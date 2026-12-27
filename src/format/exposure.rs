use super::{aligned, number, quote_path};
use crate::{ExposureReport, Source};

fn size(bytes: u128) -> String {
    let mut value = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB"] {
        if value < 999.95 {
            break;
        }
        value /= 1000.0;
        unit = next;
    }
    if unit == "B" {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {unit}")
    }
}

fn known(bytes: Option<u128>) -> String {
    bytes.map_or("unknown".into(), size)
}

fn label(source: Source) -> String {
    match (source.category, source.tool) {
        ("user", _) => "User messages".into(),
        ("assistant", _) => "Assistant text".into(),
        ("toolCalls", _) => "Tool calls".into(),
        ("injected", _) => "Injected notes".into(),
        ("summary", _) => "Summaries".into(),
        ("reasoning", _) => "Reasoning".into(),
        ("images", _) => "Images".into(),
        (_, tool) => format!("{} results", tool.unwrap_or("other")),
    }
}

fn row(cells: [String; 6]) -> Vec<String> {
    cells.into()
}

/// Human-readable summary with the ten elements carried the most.
/// Serialize the report as JSON for every element.
pub fn format_exposure(report: &ExposureReport) -> String {
    const SHOWN: usize = 10;
    let scan = &report.scan;
    let requests = &report.requests;
    let mut lines = vec![
        "Reverie · Context exposure estimate".into(),
        match &report.window {
            Some(w) => format!("Requests from {} through {}", w.from, w.to),
            None => "All recorded dates".into(),
        },
        String::new(),
        format!(
            "Sessions with counted requests {} · Files scanned {} · Exclusions matched {}",
            scan.sessions, scan.files, scan.excluded
        ),
        format!(
            "Method Session replay, version {} · Unit UTF-8 bytes × requests",
            report.estimator_version
        ),
        format!("Main requests counted {}", number(requests.counted)),
    ];
    for (n, reason) in [
        (requests.unconfirmed, "without reported context"),
        (
            requests.unreadable_compaction,
            "after a compaction their model cannot read",
        ),
    ] {
        if n > 0 {
            lines.push(format!("  Left out {} {reason}", number(n)));
        }
    }
    if report.elements.is_empty() {
        lines.push("No exposure to report. Check the source and time window.".into());
    } else {
        let total = report.total_byte_requests;
        let head = [
            "Source",
            "Elements",
            "Initial size",
            "Avg requests",
            "Exposure",
            "Share",
        ];
        let mut table = vec![row(head.map(Into::into))];
        for source in &report.by_source {
            table.push(row([
                label(source.source),
                number(source.elements),
                known(source.initial_bytes),
                format!("{:.1}", source.appearances as f64 / source.elements as f64),
                known(source.byte_requests),
                source
                    .byte_requests
                    .filter(|_| total > 0)
                    .map_or("–".into(), |n| {
                        format!("{:.1}%", n as f64 * 100.0 / total as f64)
                    }),
            ]));
        }
        lines.extend([
            String::new(),
            "By source · share of measured exposure, not of all model input".into(),
        ]);
        lines.extend(aligned(&table));

        let head = ["Evidence", "Source", "Initial size", "Requests", "Exposure"];
        let mut table = vec![head.map(String::from).to_vec()];
        for element in report.elements.iter().take(SHOWN) {
            let mark = if element.partial { "≥ " } else { "" };
            table.push(vec![
                format!("{}:{}", element.session, element.line),
                label(element.source),
                format!("{mark}{}", known(element.initial_bytes.map(Into::into))),
                number(element.appearances),
                format!("{mark}{}", known(element.byte_requests)),
            ]);
        }
        lines.extend([
            String::new(),
            "Highest exposure · session:line · smaller after OMP trims an element".into(),
        ]);
        lines.extend(aligned(&table));
        if report.elements.len() > SHOWN {
            let more = report.elements.len() - SHOWN;
            lines.push(format!("  + {} more in --json", number(more)));
        }
    }
    if let Some(check) = &report.agreement {
        lines.extend([
            String::new(),
            "Check against reported tokens".into(),
            format!(
                "  {:.1}% of {} requests are within {}% of their model's usual bytes per token",
                check.within_tolerance as f64 * 100.0 / check.requests as f64,
                number(check.requests),
                check.tolerance_percent
            ),
            "  This tests request totals. It cannot confirm a single element.".into(),
        ]);
    }
    let d = &report.diagnostics;
    let notes = [
        (scan.unreadable_directories, "unreadable directories"),
        (scan.rejected_files, "invalid or unsupported files"),
        (scan.unreadable_files, "unreadable files"),
        (d.malformed, "malformed records"),
        (d.oversized, "lines over 16 MiB skipped"),
        (d.broken_parents, "entries with a missing parent"),
        (d.unsupported_edits, "context edits not understood"),
        (d.undated_requests, "undated requests"),
        (
            d.partial_elements,
            "elements stored incompletely, shown as a minimum",
        ),
    ];
    if notes.iter().any(|(n, _)| *n > 0) {
        lines.extend([String::new(), "Coverage".into()]);
        for (n, text) in notes.into_iter().filter(|(n, _)| *n > 0) {
            lines.push(format!("  {} {text}", number(n)));
        }
    }
    lines.extend([
        String::new(),
        "Estimated from saved history. System instructions, tool definitions and changes OMP"
            .into(),
        "or the provider made without a record are not included.".into(),
        "High exposure means content stayed in context. It does not mean the content was wasted."
            .into(),
    ]);
    if let Some(sources) = &report.sources {
        lines.extend([String::new(), "Private source mapping".into()]);
        for (alias, path) in sources {
            lines.push(format!("  {alias} = {}", quote_path(path)));
        }
    } else if !report.elements.is_empty() {
        lines.push("Use --show-sources locally to map S numbers to filenames.".into());
    }
    lines.join("\n")
}
