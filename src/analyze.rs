use crate::{
    Finding, Pair, Report,
    session::{Call, Event, Key, Outcome, ToolKind},
};
use indexmap::IndexMap;
use std::collections::HashMap;

/// Group only within a single journal and selected event window.
pub(crate) fn analyze(
    events: impl Iterator<Item = (usize, Event)>,
    session: &str,
    report: &mut Report,
) {
    let s = &mut report.summary;
    let d = &mut report.diagnostics;
    let mut pending: HashMap<String, Option<(usize, Call)>> = HashMap::new();
    // Keep the latest content digest per group to compare with the next read.
    let mut reads: IndexMap<Key, (Vec<Pair>, Option<Key>)> = IndexMap::new();
    let mut errors: IndexMap<Key, Vec<Pair>> = IndexMap::new();
    s.sessions += 1;
    for (line, event) in events {
        match event {
            Event::Other => {}
            Event::Auxiliary(usage) => {
                s.auxiliary_calls += 1;
                report.usage.record(usage);
            }
            Event::Assistant { calls, usage } => {
                s.assistant_messages += 1;
                report.usage.record(usage);
                for call in calls {
                    s.tool_calls += 1;
                    d.unmatched_calls += 1;
                    // Multiple outstanding calls with the same ID make matching ambiguous.
                    pending
                        .entry(call.id.clone())
                        .and_modify(|slot| *slot = None)
                        .or_insert(Some((line, call)));
                }
            }
            Event::Result {
                id,
                name,
                tool,
                bytes,
                outcome,
                content,
            } => {
                s.tool_results += 1;
                d.unknown_outcomes += usize::from(outcome == Outcome::Unknown);
                if let Some(bytes) = bytes {
                    s.measured_outputs += 1;
                    if bytes >= report.large_output_bytes {
                        s.large_outputs += 1;
                        report.findings.push(Finding::LargeOutput {
                            session: session.into(),
                            result: line,
                            bytes,
                        });
                    }
                }
                let shell = tool == ToolKind::Shell;
                let read = tool == ToolKind::ReadFile && outcome == Outcome::Success;
                let error = shell && outcome == Outcome::Error;
                s.successful_reads += usize::from(read);
                s.bash_errors += usize::from(error);
                s.bash_timeouts += usize::from(shell && outcome == Outcome::Timeout);

                // Count the result even if the call fell outside the window.
                let Some((start, call)) = pending
                    .get(&id)
                    .and_then(Option::as_ref)
                    .filter(|(_, call)| call.name == name)
                else {
                    d.unmatched_results += 1;
                    continue;
                };
                let mut pair = Pair {
                    call: *start,
                    result: line,
                    same_content: None,
                };
                if let Some(key) = call.key {
                    if read {
                        let (evidence, previous) = reads.entry(key).or_default();
                        // The first read has no previous content, so it stays None.
                        pair.same_content = previous.zip(content).map(|(a, b)| a == b);
                        *previous = content;
                        s.repeated_reads_same_content +=
                            usize::from(pair.same_content == Some(true));
                        s.repeated_reads_changed += usize::from(pair.same_content == Some(false));
                        evidence.push(pair);
                    } else if error {
                        errors.entry(key).or_default().push(pair);
                    }
                }
                pending.remove(&id);
                d.unmatched_calls -= 1;
                s.matched += 1;
            }
        }
    }
    for evidence in reads.into_values().map(|(v, _)| v).filter(|v| v.len() >= 2) {
        s.repeated_reads += evidence.len() - 1;
        report.findings.push(Finding::RepeatedRead {
            session: session.into(),
            evidence,
        });
    }
    for evidence in errors.into_values().filter(|v| v.len() >= 2) {
        s.recurring_bash_groups += 1;
        report.findings.push(Finding::RecurringBashError {
            session: session.into(),
            evidence,
        });
    }
}
