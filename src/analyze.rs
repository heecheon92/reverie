use crate::{
    Finding, Pair, Place, Report,
    session::{Action, Call, Event, Key, Outcome, ToolKind},
};
use indexmap::IndexMap;
use std::collections::HashMap;

/// Results in which the shell could not find a command, by that command. Unlike other
/// findings this spans sessions, because a broken setup affects all of them.
#[derive(Default)]
pub(crate) struct Missing(IndexMap<Key, Vec<Place>>);

impl Missing {
    fn add(&mut self, commands: &[Key], session: &str, result: usize, outcome: &Outcome) {
        // One result can hold the same message in several blocks.
        for (i, command) in commands.iter().enumerate() {
            if !commands[..i].contains(command) {
                self.0.entry(*command).or_default().push(Place {
                    session: session.into(),
                    result,
                    succeeded: *outcome == Outcome::Success,
                });
            }
        }
    }

    /// One result is often a word that a script ran by accident.
    pub fn report(self, report: &mut Report) {
        for evidence in self.0.into_values().filter(|v| v.len() >= 2) {
            // Sessions come one after another.
            let sessions = evidence.chunk_by(|a, b| a.session == b.session).count();
            report.findings.push(Finding::MissingCommand {
                sessions,
                succeeded: evidence.iter().filter(|place| place.succeeded).count(),
                evidence,
            });
        }
    }
}

#[derive(Default)]
struct Attempts {
    /// The first failure in each script.
    evidence: Vec<Pair>,
    /// The script of the last evidence and the message it got.
    script: Option<usize>,
    message: Option<Key>,
    failures: usize,
    successes: usize,
}

/// Actions inside scripts never add to the summary, which covers what the model called
/// and saw. A script can retry in a loop without the model deciding anything in
/// between, so a failure recurs only if another script meets it again.
pub(crate) fn analyze_scripts(
    actions: &[Action],
    session: &str,
    missing: &mut Missing,
    report: &mut Report,
) {
    if actions.is_empty() {
        return;
    }
    let s = report.scripts.get_or_insert_default();
    let mut commands: IndexMap<Key, Attempts> = IndexMap::new();
    for action in actions {
        s.actions += 1;
        if action.tool != ToolKind::Shell {
            continue;
        }
        s.commands += 1;
        missing.add(&action.missing, session, action.result, &action.outcome);
        match action.outcome {
            Outcome::Success => {}
            Outcome::Error => s.errors += 1,
            Outcome::Timeout => s.timeouts += 1,
            Outcome::Unknown => s.unknown_outcomes += 1,
        }
        let Some(key) = action.command else {
            continue;
        };
        let attempts = commands.entry(key).or_default();
        match action.outcome {
            Outcome::Success => attempts.successes += 1,
            Outcome::Error => {
                attempts.failures += 1;
                if action.script.is_some() && attempts.script != action.script {
                    attempts.script = action.script;
                    let previous = std::mem::replace(&mut attempts.message, action.message);
                    attempts.evidence.push(Pair {
                        call: action.call,
                        result: action.result,
                        same_content: previous.zip(action.message).map(|(a, b)| a == b),
                    });
                }
            }
            _ => {}
        }
    }
    for attempts in commands.into_values().filter(|a| a.evidence.len() >= 2) {
        s.recurring_groups += 1;
        report.findings.push(Finding::RecurringScriptError {
            session: session.into(),
            failures: attempts.failures,
            successes: attempts.successes,
            evidence: attempts.evidence,
        });
    }
}

/// Group only within a single journal and selected event window.
pub(crate) fn analyze(
    events: impl Iterator<Item = (usize, Event)>,
    session: &str,
    missing: &mut Missing,
    report: &mut Report,
) {
    let s = &mut report.summary;
    let d = &mut report.diagnostics;
    let mut pending: HashMap<String, Option<Call>> = HashMap::new();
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
                        .or_insert(Some(call));
                }
            }
            Event::Result {
                id,
                name,
                tool,
                bytes,
                outcome,
                content,
                missing: commands,
            } => {
                missing.add(&commands, session, line, &outcome);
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
                let Some(call) = pending
                    .get(&id)
                    .and_then(Option::as_ref)
                    .filter(|call| call.name == name)
                else {
                    d.unmatched_results += 1;
                    continue;
                };
                let mut pair = Pair {
                    call: call.line,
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
