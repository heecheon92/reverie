//! Claude Code transcripts invented from the shapes in docs/claude-code.md, with
//! expected values worked out by hand.
use reverie::{GroupBy, Harness, ReflectOptions, Report, format_report, reflect};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};
use tempfile::TempDir;

const NOW_MS: i64 = 1_774_742_400_000; // 2026-03-29T00:00:00Z
const RECENT: &str = "2026-03-28T00:00:00.000Z";
const OLD: &str = "2026-02-01T00:00:00.000Z";

fn usage(input: u64, read: u64, write: u64, output: u64) -> Value {
    json!({"input_tokens":input, "cache_read_input_tokens":read,
        "cache_creation_input_tokens":write, "output_tokens":output})
}

/// One line of a response, holding one content block.
fn response(id: &str, block: Value, usage: Value) -> Value {
    json!({"type":"assistant", "uuid":format!("{id}-{block}"), "timestamp":RECENT,
        "sessionId":"s", "isSidechain":false, "cwd":"/private/project", "requestId":format!("req-{id}"),
        "message":{"id":id, "role":"assistant", "model":"large", "content":[block], "usage":usage}})
}

fn said() -> Value {
    json!({"type":"text", "text":"private words"})
}

fn call(id: &str, name: &str, input: Value) -> Value {
    json!({"type":"tool_use", "id":id, "name":name, "input":input})
}

fn result(id: &str, content: Value, error: bool) -> Value {
    json!({"type":"user", "uuid":format!("result-{id}"), "timestamp":RECENT, "sessionId":"s",
        "message":{"role":"user", "content":[
            {"type":"tool_result", "tool_use_id":id, "content":content, "is_error":error}]}})
}

fn said_by_user() -> Value {
    json!({"type":"user", "uuid":"said", "timestamp":RECENT, "sessionId":"s",
        "message":{"role":"user", "content":"private words"}})
}

fn compaction(id: &str) -> Value {
    json!({"type":"system", "subtype":"compact_boundary", "uuid":id, "timestamp":RECENT,
        "sessionId":"s", "compactMetadata":{"trigger":"auto", "preTokens":9}})
}

fn with(mut entry: Value, field: &str, value: Value) -> Value {
    entry[field] = value;
    entry
}

fn write(root: &Path, name: &str, records: &[Value]) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text: String = records.iter().map(|r| r.to_string() + "\n").collect();
    fs::write(path, text).unwrap();
}

fn project(files: &[(&str, &[Value])]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, records) in files {
        write(dir.path(), name, records);
    }
    dir
}

fn run(root: &TempDir, options: ReflectOptions) -> Report {
    reflect(&ReflectOptions {
        harness: Harness::ClaudeCode,
        sessions: Some(root.path().into()),
        now_ms: Some(NOW_MS),
        ..options
    })
    .unwrap()
}

#[test]
fn a_response_split_over_lines_counts_once_with_its_final_usage() {
    let records = [
        json!({"type":"file-history-snapshot", "messageId":"x", "snapshot":{}}),
        // The first line was written before the output count was final.
        response("m1", said(), usage(2, 100, 10, 1)),
        response(
            "m1",
            call("t1", "Read", json!({"file_path":"/private/a"})),
            usage(2, 100, 10, 50),
        ),
        result("t1", json!("same"), false),
        // Another call of the same response, written after the first result.
        response(
            "m1",
            call("t2", "Read", json!({"file_path":"/private/b"})),
            usage(2, 100, 10, 50),
        ),
        result(
            "t2",
            json!([{"type":"text", "text":"é"}, {"type":"image"}]),
            false,
        ),
        response("m2", said(), usage(1, 200, 0, 5)),
        // An API error that Claude Code wrote itself.
        json!({"type":"assistant", "uuid":"e", "timestamp":RECENT, "isApiErrorMessage":true,
            "message":{"id":"e", "model":"<synthetic>", "content":[said()], "usage":usage(0, 0, 0, 0)}}),
        // Compaction can repeat the last response with its counters cleared.
        response("m3", said(), usage(0, 0, 0, 0)),
    ];
    let report = run(&project(&[("p/a.jsonl", &records)]), Default::default());
    let data = json!(report);
    assert_eq!(data["harness"], "claude-code");
    let main = &data["requests"]["main"];
    assert_eq!(
        (&main["requests"], &main["measured"]),
        (&json!(2), &json!(2))
    );
    assert_eq!(main["context"]["p50"], 112);
    assert_eq!(main["context"]["max"], 201);
    assert_eq!(data["usage"]["output"], json!({"sum":55, "reported":2}));
    assert_eq!(data["usage"]["totalTokens"]["sum"], Value::Null);
    assert_eq!(main["recordedCost"], json!({"sum":null, "reported":0}));
    assert_eq!(data["summary"]["matched"], 2);
    assert_eq!(data["summary"]["measuredOutputs"], 2);
    // Evidence names the line of the call, not where its response starts.
    let reads = [
        response("m1", said(), usage(1, 1, 1, 1)),
        response(
            "m1",
            call("t1", "Read", json!({"file_path":"a"})),
            usage(1, 1, 1, 1),
        ),
        result("t1", json!("same"), false),
        response(
            "m1",
            call("t2", "Read", json!({"file_path":"a"})),
            usage(1, 1, 1, 1),
        ),
        result("t2", json!("same"), false),
    ];
    let findings = run(&project(&[("a.jsonl", &reads)]), Default::default()).findings;
    assert_eq!(
        json!(findings)[0]["evidence"],
        json!([{"call":2, "result":3}, {"call":4, "result":5, "sameContent":true}])
    );

    let text = format_report(&report);
    assert!(text.starts_with("Reverie · Claude Code retrospective"));
    assert!(text.contains("Main cost     unavailable"));
    assert!(text.contains("does not record most background requests"));
    for output in [text, data.to_string()] {
        assert!(!output.contains("private"));
    }
}

#[test]
fn tool_results_distinguish_failed_commands_from_refused_ones() {
    let bash = |id: &str, extra: Value| {
        let mut input = json!({"command":"private test", "description":id});
        input["timeout"] = extra;
        response(id, call(id, "Bash", input), usage(1, 1, 1, 1))
    };
    let read = |id: &str| {
        let input = json!({"file_path":"/private/a", "limit":5});
        response(id, call(id, "Read", input), usage(1, 1, 1, 1))
    };
    let records = [
        bash("b1", json!(1)),
        result("b1", json!("Exit code 1\nprivate"), true),
        bash("b2", json!(2)),
        result("b2", json!("Exit code 1\nprivate"), true),
        // The same command somewhere else is a different command.
        with(bash("b3", json!(2)), "cwd", json!("/elsewhere")),
        result("b3", json!("Exit code 1"), true),
        bash("b4", json!(2)),
        result(
            "b4",
            json!("Exit code 143\nCommand timed out after 2m 0s"),
            true,
        ),
        bash("b5", json!(2)),
        result("b5", json!("The user doesn't want to proceed"), true),
        bash("b6", json!(2)),
        // Output that only looks like a failure.
        result("b6", json!("Exit code 1"), false),
        read("r1"),
        result("r1", json!("one"), false),
        read("r2"),
        result("r2", json!("one"), false),
        read("r3"),
        result("r3", json!("two"), false),
        read("r4"),
        with(
            result("r4", json!("File unchanged since last read."), false),
            "toolUseResult",
            json!({"type":"file_unchanged"}),
        ),
        read("r5"),
        result("r5", json!("File does not exist."), true),
        read("r6"),
        result(
            "r6",
            json!("<identical to result [r1] from your Read call earlier>"),
            false,
        ),
    ];
    let report = run(&project(&[("a.jsonl", &records)]), Default::default());
    let s = &report.summary;
    assert_eq!((s.bash_errors, s.bash_timeouts), (3, 1));
    assert_eq!(report.diagnostics.unknown_outcomes, 1);
    let recurring = json!(report.findings)
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["kind"] == "recurringBashError")
        .unwrap()["evidence"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!((s.recurring_bash_groups, recurring), (1, 2));
    assert_eq!((s.successful_reads, s.repeated_reads), (5, 4));
    // A note about unchanged content cannot be compared with what came before.
    assert_eq!(
        (s.repeated_reads_same_content, s.repeated_reads_changed),
        (1, 1)
    );
}

#[test]
fn side_transcripts_and_branches_do_not_repeat_the_parents_requests() {
    let parent = response("m1", said(), usage(2, 100, 10, 50));
    let sidechain = |entry| with(entry, "isSidechain", json!(true));
    let replayed = sidechain(with(parent.clone(), "requestId", json!("another")));
    let worker = [sidechain(response("w1", said(), usage(0, 30, 0, 1)))];
    let question = [
        replayed,
        sidechain(response("q1", said(), usage(0, 120, 0, 1))),
    ];
    let branch = [
        with(
            with(parent.clone(), "sessionId", json!("branch")),
            "forkedFrom",
            json!({"sessionId":"s", "messageUuid":"m"}),
        ),
        with(
            response("m2", said(), usage(0, 300, 0, 1)),
            "sessionId",
            json!("branch"),
        ),
    ];
    let main = [
        parent,
        compaction("c"),
        // Older versions kept subagents in the session's own file.
        sidechain(response("old", said(), usage(0, 7, 0, 1))),
    ];
    let root = project(&[
        ("p/a.jsonl", &main),
        ("p/b.jsonl", &branch),
        ("p/a/subagents/agent-a1b2.jsonl", &worker),
        (
            "p/a/subagents/workflows/wf_1/agent-c3.jsonl",
            &[sidechain(response("w2", said(), usage(0, 40, 0, 1)))],
        ),
        ("p/a/subagents/agent-aside_question-9f.jsonl", &question),
        ("p/a/subagents/journal.jsonl", &worker),
        ("p/a/tool-results/stray.jsonl", &worker),
    ]);
    let report = run(&root, Default::default());
    let r = json!(report.requests);
    assert_eq!(report.scan.files, 2);
    assert_eq!(r["main"]["requests"], 2);
    assert_eq!(r["main"]["context"]["sum"], 112 + 300);
    assert_eq!(r["compactions"], 1);
    assert_eq!(r["sideByPurpose"]["sidechain"]["context"]["sum"], 7);
    assert_eq!(r["sideByPurpose"]["side-question"]["context"]["sum"], 120);
    assert_eq!(r["subagents"]["sessions"], 2);
    assert_eq!(r["subagents"]["conversation"]["context"]["sum"], 70);
    assert_eq!(report.diagnostics.parent_sessions, 1);
    assert_eq!(report.diagnostics.inherited_entries_skipped, 1);
    let scan = report.subagent_scan.as_ref().unwrap();
    assert_eq!((scan.files, scan.copied_entries_skipped), (3, 1));
    assert!(!format_report(&report).contains("question-9f"));
    // The session's own side tasks count toward its tokens, unlike its subagents.
    assert_eq!(report.summary.auxiliary_calls, 1);
    assert_eq!(report.usage.cache_read.sum, Some(100 + 300 + 7 + 120));
}

#[test]
fn a_side_question_shows_even_when_its_session_is_outside_the_window() {
    let old = with(
        response("m1", said(), usage(0, 9, 0, 1)),
        "timestamp",
        json!(OLD),
    );
    let question = with(
        response("q1", said(), usage(0, 20, 0, 1)),
        "isSidechain",
        json!(true),
    );
    let root = project(&[
        ("a.jsonl", &[old]),
        ("a/subagents/agent-aside_question-1.jsonl", &[question]),
    ]);
    let report = run(
        &root,
        ReflectOptions {
            last: Some("7d".into()),
            ..Default::default()
        },
    );
    let text = format_report(&report);
    assert!(text.contains("Model requests · Main 0 · Side 1"));
    assert!(!text.contains("No matching session activity"));
}

#[test]
fn a_gateway_that_reuses_message_ids_keeps_its_requests_apart() {
    let anonymous = |context| {
        let mut entry = response("same", said(), usage(context, 0, 0, 1));
        entry["requestId"] = json!(format!("r{context}"));
        entry
    };
    let root = project(&[
        ("a.jsonl", &[anonymous(1), anonymous(2)]),
        ("b.jsonl", &[anonymous(3)]),
    ]);
    let report = run(&root, Default::default());
    assert_eq!(report.requests.main.requests, 3);

    // Without request IDs, blocks of one response still belong together.
    let bare = |block, context| {
        let mut entry = response("same", block, usage(context, 0, 0, 1));
        entry.as_object_mut().unwrap().remove("requestId");
        entry
    };
    let input = json!({"file_path":"a"});
    let records = [
        bare(said(), 10),
        bare(call("t", "Read", input), 10),
        bare(said(), 20),
    ];
    let report = run(&project(&[("a.jsonl", &records)]), Default::default());
    assert_eq!(report.requests.main.requests, 2);
    assert_eq!(report.usage.input.sum, Some(30));
}

#[test]
fn calls_inside_a_script_are_not_output_the_model_saw() {
    let inner = |id: &str, content: &str, time: &str| {
        let call = with(
            json!({"type":"assistant", "uuid":format!("call-{id}"), "isVirtual":true,
                "message":{"id":format!("call-{id}"), "model":"<synthetic>",
                    "content":[call(id, "Read", json!({"file_path":"/private/a"}))],
                    "usage":usage(0, 0, 0, 0)}}),
            "timestamp",
            json!(time),
        );
        let result = with(result(id, json!(content), false), "isVirtual", json!(true));
        [call, with(result, "timestamp", json!(time))]
    };
    let large = "private ".repeat(4_000);
    let mut records = vec![response(
        "m1",
        call("t1", "REPL", json!({"code":"private"})),
        usage(1, 9, 0, 1),
    )];
    records.extend(inner("i1", &large, RECENT));
    records.extend(inner("i2", &large, RECENT));
    records.extend(inner("i3", &large, OLD));
    records.push(result("t1", json!("short"), false));
    let root = project(&[("a.jsonl", &records)]);
    let report = run(
        &root,
        ReflectOptions {
            last: Some("7d".into()),
            ..Default::default()
        },
    );
    let s = &report.summary;
    assert_eq!((s.tool_calls, s.tool_results, s.matched), (1, 1, 1));
    assert_eq!(report.requests.main.requests, 1);
    assert!(report.findings.is_empty());
    // Counted apart. The third is outside the window.
    let scripts = report.scripts.as_ref().unwrap();
    assert_eq!((scripts.actions, scripts.commands), (2, 0));
}

#[test]
fn a_command_that_fails_in_several_scripts_is_reported_apart_from_direct_calls() {
    let inside = |id: &str, command: &str, folder: &str, text: &str, error: bool| {
        let call = response(
            &format!("v-{id}"),
            call(id, "Bash", json!({"command":command})),
            usage(0, 0, 0, 0),
        );
        let call = with(call, "cwd", json!(folder));
        [call, result(id, json!(text), error)].map(|r| with(r, "isVirtual", json!(true)))
    };
    // Claude Code writes the actions of a script after the script's own result.
    let script = |id: &str| {
        [
            response(
                id,
                call(id, "REPL", json!({"code":"private"})),
                usage(1, 9, 0, 1),
            ),
            result(id, json!("done"), false),
        ]
    };
    let timeout = "Exit code 143\nCommand timed out after 2m 0s private";
    let mut records = Vec::new();
    records.extend(script("s1"));
    records.extend(inside(
        "a1",
        "private build",
        "/private/p",
        "Exit code 1",
        true,
    ));
    records.extend(inside(
        "a2",
        "private build",
        "/private/p",
        "Exit code 1",
        true,
    ));
    records.extend(inside("a3", "private build", "/private/p", "", false));
    // A loop that waits fails many times, but only inside one script.
    records.extend(inside(
        "a4",
        "private wait",
        "/private/p",
        "Exit code 1",
        true,
    ));
    records.extend(inside(
        "a5",
        "private wait",
        "/private/p",
        "Exit code 1",
        true,
    ));
    records.extend(inside("a6", "private slow", "/private/p", timeout, true));
    records.extend(inside("a7", "private rm", "/private/p", "Refused", true));
    records.extend(script("s2"));
    records.extend(inside(
        "b1",
        "private build",
        "/private/p",
        "Exit code 2",
        true,
    ));
    records.extend(inside("b2", "private slow", "/private/p", timeout, true));
    records.extend(inside("b3", "private rm", "/private/p", "Refused", true));
    // The same words in another directory are another command.
    records.extend(inside(
        "b4",
        "private wait",
        "/private/q",
        "Exit code 1",
        true,
    ));
    // The session ended before this one returned.
    records.extend(
        inside("b5", "private build", "/private/p", "", false)
            .into_iter()
            .take(1),
    );
    // The second file is a copy, which adds nothing.
    let root = project(&[("a.jsonl", &records), ("b.jsonl", &records)]);
    let report = run(&root, Default::default());
    let data = json!(report);
    assert_eq!(
        data["scripts"],
        json!({"actions":12, "commands":12, "errors":6, "timeouts":2, "unknownOutcomes":3,
            "recurringGroups":1})
    );
    assert_eq!(
        data["findings"],
        json!([{"kind":"recurringScriptError", "session":"S1", "failures":3, "successes":1,
            "evidence":[{"call":3, "result":4}, {"call":19, "result":20}]}])
    );
    let s = &report.summary;
    assert_eq!((s.tool_calls, s.bash_errors, s.bash_timeouts), (2, 0, 0));
    let text = format_report(&report);
    assert!(text.contains("Inside scripts · Actions 12 · Commands 12 · Errors 6"));
    assert!(text.contains(
        "Failed in 2 scripts in S1 (3 failed runs, 1 successful, same error again 0) · 3→4, 19→20"
    ));
    assert!(!(text + &data.to_string()).contains("private"));

    // A command that never succeeded comes first, and among those one that got the same
    // error again. An error that changed can be progress, and an exit code alone says
    // nothing about what went wrong.
    for (n, command, text) in [
        (1, "private build", "Exit code 1\nprivate error"),
        (2, "private build", "Exit code 1\nprivate error"),
        (3, "private edit", "Exit code 1\nprivate error 1"),
        (4, "private edit", "Exit code 1\nprivate error 2"),
        (5, "private edit", "Exit code 1\nprivate error 3"),
        (6, "private gone", "Exit code 1\nprivate error"),
        (7, "private gone", "Exit code 1\nprivate error"),
        (8, "private mute", "Exit code 1"),
        (9, "private mute", "Exit code 1\n"),
    ] {
        records.extend(script(&format!("t{n}")));
        records.extend(inside(&format!("c{n}"), command, "/private/p", text, true));
    }
    let report = run(&project(&[("a.jsonl", &records)]), Default::default());
    let text = format_report(&report);
    let shown: Vec<_> = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix("Failed in "))
        .map(|line| line.split(" · ").next().unwrap())
        .collect();
    assert_eq!(
        shown,
        [
            "2 scripts in S1 (2 failed runs, 0 successful, same error again 1)",
            "3 scripts in S1 (3 failed runs, 0 successful, same error again 0)",
            "2 scripts in S1 (2 failed runs, 0 successful, same error again 0)",
        ]
    );
    let same = |command: usize| -> Vec<_> {
        let finding = &json!(report.findings)[command];
        let evidence = finding["evidence"].as_array().unwrap();
        evidence
            .iter()
            .map(|p| p["sameContent"].as_bool())
            .collect()
    };
    assert_eq!(same(0), [None, None, None, Some(true)]);
    assert_eq!(same(1), [None, Some(false), Some(false)]);
    assert_eq!(same(2), [None, Some(true)]);
    assert_eq!(same(3), [None, None]);
}

#[test]
fn a_response_with_several_calls_has_the_context_of_its_largest_call() {
    let step = |kind: &str, read: u64| with(usage(1, read, 0, 5), "type", json!(kind));
    let advised = with(
        usage(2, 1_100, 0, 10),
        "iterations",
        json!([
            step("message", 500),
            // The advisor's own context belongs to another model.
            step("advisor_message", 9_000),
            step("message", 600)
        ]),
    );
    let records = [
        response("m1", said(), advised.clone()),
        response("m1", said(), advised),
        response(
            "m2",
            said(),
            with(usage(1, 300, 0, 1), "iterations", json!([])),
        ),
    ];
    let report = json!(run(&project(&[("a.jsonl", &records)]), Default::default()));
    let context = &report["requests"]["main"]["context"];
    assert_eq!(
        (&context["max"], &context["sum"]),
        (&json!(601), &json!(902))
    );
    // The tokens of every call still count.
    assert_eq!(report["usage"]["cacheRead"]["sum"], 1_400);
}

/// A running total saved by a process that started at `start`.
fn cost_state(start: u64, models: Value) -> Value {
    let total: f64 = models
        .as_object()
        .unwrap()
        .values()
        .map(|n| n.as_f64().unwrap())
        .sum();
    let usage: serde_json::Map<_, _> = models
        .as_object()
        .unwrap()
        .iter()
        .map(|(model, cost)| (model.clone(), json!({"costUSD":cost, "outputTokens":1})))
        .collect();
    json!({"type":"cost-state", "sessionId":"s", "startTime":start, "totalCostUSD":total,
        "modelUsage":usage, "hasUnknownModelCost":false})
}

#[test]
fn a_running_cost_counts_once_however_often_and_wherever_it_is_saved() {
    let old = |id| {
        with(
            response(id, said(), usage(0, 9, 0, 1)),
            "timestamp",
            json!(OLD),
        )
    };
    let original = [
        old("m1"),
        cost_state(1, json!({"large":2.0})),
        response("m2", said(), usage(0, 9, 0, 1)),
        // Saved again unchanged when the session was closed.
        cost_state(1, json!({"large":5.0, "helper":0.5})),
        cost_state(1, json!({"large":5.0, "helper":0.5})),
        // Another process started over at zero.
        cost_state(2, json!({"large":1.0})),
    ];
    // Sorts before the file whose total it continues.
    let fork = [
        response("m3", said(), usage(0, 9, 0, 1)),
        cost_state(1, json!({"large":5.0, "helper":0.5})),
        cost_state(1, json!({"large":9.0, "helper":0.5})),
    ];
    let silent = [response("m4", said(), usage(0, 9, 0, 1))];
    let root = project(&[
        ("a-fork.jsonl", &fork),
        ("b.jsonl", &original),
        ("c.jsonl", &silent),
    ]);
    let cost = |last: Option<&str>, group_by| {
        let report = run(
            &root,
            ReflectOptions {
                last: last.map(Into::into),
                group_by,
                ..Default::default()
            },
        );
        let all = report.requests.session_cost.unwrap();
        let rows: Vec<_> = report
            .groups
            .into_iter()
            .flat_map(|groups| groups.rows)
            .map(|row| {
                let cost = row.session_cost.map(|c| (c.sum.unwrap(), c.reported));
                (row.session.or(row.model).unwrap_or_default(), cost)
            })
            .collect();
        ((all.sum.unwrap(), all.reported), rows)
    };
    let named = |name: &str, cost| (name.to_owned(), cost);
    let (all, mut rows) = cost(None, vec![GroupBy::Session]);
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(all, (10.5, 2));
    assert_eq!(rows[0].1.unwrap().1, 1);
    let sums: Vec<_> = rows.iter().map(|row| row.1.map(|c| c.0)).collect();
    assert_eq!(sums.iter().flatten().sum::<f64>(), 10.5);
    assert_eq!(sums[2], None);
    let (all, mut rows) = cost(None, vec![GroupBy::Model]);
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(all, (10.5, 2));
    // A background model has a cost without any recorded request.
    assert_eq!(
        rows,
        [
            named("helper", Some((0.5, 1))),
            named("large", Some((10.0, 2)))
        ]
    );
    // The two dollars saved before the window are not part of it.
    assert_eq!(cost(Some("7d"), vec![]).0, (8.5, 2));
    let weeks = cost(None, vec![GroupBy::Week]).1;
    let weeks: Vec<_> = weeks.iter().map(|row| row.1.unwrap().0).collect();
    assert_eq!(weeks, [2.0, 8.5]);

    let text = format_report(&run(&root, Default::default()));
    assert!(text.contains("Session cost    $10.50 · running totals saved by 2 sessions"));
    assert!(text.contains("Main cost     unavailable"));
    // Nothing saved is not zero.
    let report = run(&project(&[("c.jsonl", &silent)]), Default::default());
    assert!(json!(report)["requests"].get("sessionCost").is_none());
    assert!(!format_report(&report).contains("Session cost"));
}

#[test]
fn damaged_or_unpriced_cost_totals_are_not_trusted() {
    let valid = cost_state(1, json!({"large":2.0}));
    let records = [
        response("m1", said(), usage(0, 9, 0, 1)),
        with(valid.clone(), "totalCostUSD", json!(-4)),
        with(valid.clone(), "totalCostUSD", json!("private")),
        with(valid.clone(), "startTime", Value::Null),
        with(valid, "hasUnknownModelCost", json!(true)),
    ];
    let report = run(&project(&[("a.jsonl", &records)]), Default::default());
    assert_eq!(
        report.requests.session_cost.as_ref().unwrap().sum,
        Some(2.0)
    );
    assert_eq!(report.diagnostics.unpriced_sessions, 1);
    assert!(format_report(&report).contains("because a model's price was unknown"));
}

#[test]
fn windows_and_models_cover_requests_and_compactions() {
    let model = |mut entry: Value, name: &str| {
        entry["message"]["model"] = json!(name);
        entry
    };
    let old = with(
        response("m0", said(), usage(0, 9, 0, 1)),
        "timestamp",
        json!(OLD),
    );
    let mut undated = response("m3", said(), usage(0, 9, 0, 1));
    undated.as_object_mut().unwrap().remove("timestamp");
    let records = [
        old,
        undated,
        compaction("c1"),
        model(response("m1", said(), usage(0, 10, 0, 1)), "small"),
        // Compaction can repeat the last response, which must not become a request.
        model(response("m1", said(), usage(0, 0, 0, 0)), "small"),
        compaction("c2"),
    ];
    let root = project(&[("a.jsonl", &records)]);
    let week = |group_by| ReflectOptions {
        last: Some("7d".into()),
        group_by,
        ..Default::default()
    };
    let report = run(&root, week(vec![GroupBy::Model]));
    assert_eq!(report.requests.main.requests, 1);
    assert_eq!(report.diagnostics.missing_timestamp, 1);
    let rows: Vec<_> = report
        .groups
        .unwrap()
        .rows
        .into_iter()
        .map(|row| (row.model.unwrap(), row.main.requests, row.compactions))
        .collect();
    assert_eq!(
        rows,
        [("small".to_owned(), 1, 1), ("large".to_owned(), 0, 1)]
    );
    // Model names stay out unless asked for.
    assert!(
        !json!(run(&root, week(vec![])))
            .to_string()
            .contains("small")
    );
}

#[test]
fn each_harness_rejects_the_others_files_and_damage_is_reported() {
    let claude = [response("m1", said(), usage(1, 1, 1, 1))];
    let root = project(&[("a.jsonl", &claude)]);
    let omp = ReflectOptions {
        sessions: Some(root.path().into()),
        ..Default::default()
    };
    assert_eq!(reflect(&omp).unwrap().diagnostics.rejected_files, 1);
    let demo = fs::read_to_string("tests/fixtures/demo.jsonl").unwrap();
    fs::write(root.path().join("omp.jsonl"), demo).unwrap();
    fs::write(root.path().join("text.jsonl"), "private").unwrap();
    let damaged = claude[0].to_string() + "\n{\"type\":\"assistant\",\n{\"type\":\"user\"}\n";
    fs::write(root.path().join("z.jsonl"), damaged).unwrap();
    let report = run(&root, Default::default());
    assert_eq!(report.diagnostics.rejected_files, 2);
    assert_eq!(report.diagnostics.malformed, 2);
    assert_eq!(report.requests.main.requests, 1);
}

fn cli(config: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_reverie"))
        .env("CLAUDE_CONFIG_DIR", config)
        .args(args)
        .output()
        .unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (out.status.code(), text(out.stdout), text(out.stderr))
}

#[test]
fn the_cli_finds_the_active_projects_and_explains_what_it_cannot_do() {
    let records = [response("m1", said(), usage(1, 1, 1, 1))];
    let root = project(&[("projects/p/a.jsonl", &records)]);
    let (status, text, _) = cli(root.path(), &["reflect", "--harness", "claude-code"]);
    assert_eq!(status, Some(0));
    assert!(text.contains("Model requests · Main 1"));
    for (args, message) in [
        (
            ["exposure", "--harness", "claude-code"],
            "exposure reads OMP sessions only.",
        ),
        (
            ["reflect", "--harness", "private"],
            "--harness accepts omp, claude-code or codex.",
        ),
    ] {
        let (status, text, error) = cli(root.path(), &args);
        assert_eq!((status, text.as_str()), (Some(2), ""));
        assert_eq!(error, format!("reverie: {message}\n"));
    }
    let missing = root.path().join("private");
    let (status, _, error) = cli(&missing, &["reflect", "--harness=claude-code"]);
    assert_eq!(status, Some(2));
    assert!(error.contains("Claude Code projects directory"));
    assert!(!error.contains("private"));
}

#[test]
fn a_command_the_shell_cannot_find_is_reported_even_after_a_success() {
    let run_bash = |id: &str, text: &str, error: bool| {
        [
            response(
                id,
                call(id, "Bash", json!({"command":format!("private {id}")})),
                usage(1, 9, 0, 1),
            ),
            result(id, json!(text), error),
        ]
    };
    let gone = "zsh:1: command not found: private-tool";
    let mut first = Vec::new();
    first.extend(run_bash("t1", &format!("Exit code 127\n{gone}"), true));
    // A pipe hides the failure. The same message twice is still one result.
    first.extend(run_bash("t2", &format!("{gone}\n{gone}\ndone"), false));
    // Text that quotes the message, and a command that is missing only once.
    first.extend(run_bash("t3", &format!("private.md:12:{gone}"), false));
    first.extend(run_bash(
        "t4",
        "bash: private-once: command not found",
        false,
    ));
    // Another tool can show the message in a file.
    first.push(response(
        "t5",
        call("t5", "Read", json!({"file_path":"/private/log"})),
        usage(1, 9, 0, 1),
    ));
    first.push(result("t5", json!(gone), false));
    // Inside a script the output of a success is only in the details.
    let inside = run_bash("v1", "", false).map(|r| with(r, "isVirtual", json!(true)));
    let [made, returned] = inside;
    let detail =
        json!({"stdout":"", "stderr":"/private/run.sh: line 3: private-tool: command not found\n"});
    let second = [
        made,
        with(returned, "toolUseResult", detail),
        said_by_user(),
    ];
    let report = run(
        &project(&[("a.jsonl", &first), ("b.jsonl", &second)]),
        Default::default(),
    );
    let data = json!(report);
    assert_eq!(
        data["findings"],
        json!([{"kind":"missingCommand", "sessions":2, "succeeded":2, "evidence":[
            {"session":"S1", "result":2, "succeeded":false},
            {"session":"S1", "result":4, "succeeded":true},
            {"session":"S2", "result":2, "succeeded":true}]}])
    );
    let text = format_report(&report);
    assert!(text.contains("3 results, 2 recorded as successful · Sessions 2 · S1:2, S1:4, S2:2"));
    assert!(!(text + &data.to_string()).contains("private"));
}
