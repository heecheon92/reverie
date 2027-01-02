//! Codex sessions invented from the shapes in docs/codex.md, with expected values
//! worked out by hand.
use reverie::{GroupBy, Harness, ReflectOptions, Report, format_report, reflect};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};
use tempfile::TempDir;

const NOW_MS: i64 = 1_774_742_400_000; // 2026-03-29T00:00:00Z
const RECENT: &str = "2026-03-28T00:00:00.000Z";
const OLD: &str = "2026-02-01T00:00:00.000Z";
const DAY: &str = "sessions/2026/03/28";

fn line(kind: &str, payload: Value) -> Value {
    json!({"timestamp":RECENT, "type":kind, "payload":payload})
}

fn header(id: &str, extra: Value) -> Value {
    let mut meta = json!({"id":id, "session_id":id, "cwd":"/private/project",
        "source":"cli", "model_provider":"openai", "cli_version":"0.180.0"});
    for (name, value) in extra.as_object().unwrap() {
        meta[name] = value.clone();
    }
    line("session_meta", meta)
}

fn spawned(id: &str, parent: &str, extra: Value) -> Value {
    let mut all = json!({"session_id":parent, "parent_thread_id":parent,
        "source":{"subagent":{"thread_spawn":{"parent_thread_id":parent, "depth":1}}}});
    for (name, value) in extra.as_object().unwrap() {
        all[name] = value.clone();
    }
    header(id, all)
}

fn model(name: &str) -> Value {
    line(
        "turn_context",
        json!({"model":name, "cwd":"/private/project"}),
    )
}

fn started(turn: &str) -> Value {
    line("event_msg", json!({"type":"task_started", "turn_id":turn}))
}

fn usage(input: u64, cached: u64, output: u64) -> Value {
    json!({"input_tokens":input, "cached_input_tokens":cached, "cache_write_input_tokens":0,
        "output_tokens":output, "reasoning_output_tokens":0, "total_tokens":input + output})
}

/// The usage of the last request and the sum of all so far.
fn count(last: Value, sum: Value) -> Value {
    line(
        "event_msg",
        json!({"type":"token_count", "info":{"last_token_usage":last, "total_token_usage":sum}}),
    )
}

fn record(response: &str, usage: Value) -> Value {
    line(
        "token_usage_record",
        json!({"response_id":response, "usage":usage}),
    )
}

fn call(id: &str, name: &str, arguments: Value) -> Value {
    line(
        "response_item",
        json!({"type":"function_call", "call_id":id, "name":name,
            "arguments":arguments.to_string()}),
    )
}

fn output(id: &str, text: &str) -> Value {
    line(
        "response_item",
        json!({"type":"function_call_output", "call_id":id, "output":text}),
    )
}

fn said() -> Value {
    line(
        "response_item",
        json!({"type":"message", "role":"user",
            "content":[{"type":"input_text", "text":"private words"}]}),
    )
}

fn dated(mut entry: Value, time: &str) -> Value {
    entry["timestamp"] = json!(time);
    entry
}

/// Number the lines as Codex does and write them, compressed if the name says so.
fn write(root: &Path, name: &str, records: &[Value]) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text: String = records
        .iter()
        .enumerate()
        .map(|(ordinal, record)| {
            let mut record = record.clone();
            record["ordinal"] = json!(ordinal);
            record.to_string() + "\n"
        })
        .collect();
    let bytes = if name.ends_with(".zst") {
        zstd::encode_all(text.as_bytes(), 3).unwrap()
    } else {
        text.into_bytes()
    };
    fs::write(path, bytes).unwrap();
}

fn home(files: &[(&str, &[Value])]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, records) in files {
        write(dir.path(), &format!("{DAY}/rollout-{name}.jsonl"), records);
    }
    dir
}

fn run(root: &Path, options: ReflectOptions) -> Report {
    reflect(&ReflectOptions {
        harness: Harness::Codex,
        sessions: Some(root.into()),
        now_ms: Some(NOW_MS),
        ..options
    })
    .unwrap()
}

fn week() -> ReflectOptions {
    ReflectOptions {
        last: Some("7d".into()),
        ..Default::default()
    }
}

#[test]
fn a_token_count_is_a_request_only_when_it_adds_usage() {
    let records = [
        header("a", json!({})),
        started("t1"),
        model("large"),
        said(),
        // Rate limits are reported without usage.
        line("event_msg", json!({"type":"token_count", "info":null})),
        count(usage(100, 40, 10), usage(100, 40, 10)),
        // Sent again when only the rate limits changed.
        count(usage(100, 40, 10), usage(100, 40, 10)),
        count(usage(300, 100, 20), usage(400, 140, 30)),
        line("compacted", json!({"window_id":"w1"})),
        // Codex's own estimate of the shortened context.
        count(
            json!({"input_tokens":0, "output_tokens":0, "total_tokens":50}),
            usage(400, 140, 30),
        ),
        model("small"),
        // Newer versions record every response, and repeat it as a count.
        record("r1", usage(60, 0, 5)),
        count(usage(60, 0, 5), usage(460, 140, 35)),
        // The request that wrote a summary has a record only.
        record("r2", usage(500, 400, 90)),
        line(
            "compacted",
            json!({"window_id":"w2", "compaction_response_id":"r2"}),
        ),
    ];
    let root = home(&[("a", &records)]);
    let report = run(
        root.path(),
        ReflectOptions {
            group_by: vec![GroupBy::Model],
            ..Default::default()
        },
    );
    let data = json!(report);
    let requests = &data["requests"];
    assert_eq!(data["harness"], "codex");
    assert_eq!(requests["main"]["requests"], 3);
    // Codex's input already includes the cached part.
    assert_eq!(requests["main"]["context"]["sum"], 100 + 300 + 60);
    assert_eq!(requests["sideByPurpose"]["compaction"]["requests"], 1);
    assert_eq!(
        requests["sideByPurpose"]["compaction"]["context"]["max"],
        500
    );
    assert_eq!(requests["compactions"], 2);
    assert_eq!(requests["main"]["recordedCost"]["reported"], 0);
    assert_eq!(
        data["usage"]["input"],
        json!({"sum":60 + 200 + 60 + 100, "reported":4})
    );
    assert_eq!(data["usage"]["cacheRead"]["sum"], 40 + 100 + 400);
    assert_eq!(data["usage"]["totalTokens"]["sum"], 110 + 320 + 65 + 590);
    let rows: Vec<_> = report
        .groups
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .map(|r| {
            (
                r.model.as_deref().unwrap(),
                r.main.requests,
                r.side.requests,
                r.compactions,
            )
        })
        .collect();
    assert_eq!(rows, [("openai/large", 2, 0, 1), ("openai/small", 1, 1, 1)]);
    let text = format_report(&report);
    assert!(text.starts_with("Reverie · Codex retrospective"));
    assert!(text.contains("repeated reads are not reported"));
    for output in [text, data.to_string()] {
        assert!(!output.contains("private"));
    }
}

#[test]
fn commands_report_their_exit_code_even_when_they_finish_later() {
    let exec = |id: &str, command: &str| {
        call(
            id,
            "exec_command",
            json!({"cmd":command, "workdir":"/private/project"}),
        )
    };
    let exited = |id: &str, code: i32| {
        output(
            id,
            &format!(
                "Chunk ID: 1\nWall time: 0.1 seconds\nProcess exited with code {code}\nOutput:\nprivate"
            ),
        )
    };
    let wait =
        |id: &str, process: u64| call(id, "write_stdin", json!({"session_id":process, "chars":""}));
    let running = |id: &str, process: u64| {
        output(
            id,
            &format!("Wall time: 9 seconds\nProcess running with session ID {process}\nOutput:\n"),
        )
    };
    let records = [
        header("a", json!({})),
        exec("c1", "private test"),
        exited("c1", 1),
        // The same command again, which fails after it moved to the background.
        exec("c2", "private test"),
        running("c2", 7),
        wait("c3", 7),
        running("c3", 7),
        wait("c4", 7),
        exited("c4", 1),
        // Output that only looks like a failure.
        exec("c5", "private log"),
        output(
            "c5",
            "Wall time: 0.1 seconds\nProcess exited with code 0\nOutput:\nProcess exited with code 1",
        ),
        // Blocked before it ran, which says nothing about the command.
        exec("c6", "private push"),
        output("c6", "Command blocked by PreToolUse hook: private"),
        // Older tools, without a folder of their own.
        call("c7", "shell_command", json!({"command":"private"})),
        output("c7", "Exit code: 2\nWall time: 1 seconds\nOutput:\nprivate"),
        call("c8", "shell", json!({"command":["private"]})),
        output(
            "c8",
            &json!({"output":"private", "metadata":{"exit_code":3, "duration_seconds":1.0}})
                .to_string(),
        ),
        call("c9", "shell_command", json!({"command":"private"})),
        output(
            "c9",
            "Exit code: 124\nWall time: 9 seconds\nOutput:\ncommand timed out after 9000 milliseconds\nprivate",
        ),
        count(usage(10, 0, 1), usage(10, 0, 1)),
    ];
    let root = home(&[("a", &records)]);
    let report = run(root.path(), Default::default());
    let s = &report.summary;
    assert_eq!((s.tool_calls, s.matched), (9, 9));
    assert_eq!((s.bash_errors, s.bash_timeouts), (4, 1));
    assert_eq!(report.diagnostics.unknown_outcomes, 1);
    assert_eq!(s.recurring_bash_groups, 1);
    let findings = json!(report.findings);
    // The second failure points to the call that reported it.
    assert_eq!(
        findings[0]["evidence"],
        json!([{"call":2, "result":3}, {"call":8, "result":9}])
    );
}

#[test]
fn actions_inside_a_script_are_counted_apart_from_direct_calls() {
    let action = |id: &str, kind: &str, source: &str| {
        line(
            "event_msg",
            json!({"type":"item_completed",
                "item":{"type":kind, "id":id, "source":source, "exit_code":1}}),
        )
    };
    let records = [
        header("a", json!({})),
        // Codex can list the action of an ordinary call before the call itself.
        action("c1", "FileChange", "agent"),
        line(
            "response_item",
            json!({"type":"custom_tool_call", "call_id":"c1", "name":"exec", "input":"private"}),
        ),
        action("n1", "CommandExecution", "agent"),
        action("n2", "McpToolCall", "agent"),
        action("n3", "CommandExecution", "user_shell"),
        action("n4", "Reasoning", "agent"),
        line(
            "response_item",
            json!({"type":"custom_tool_call_output", "call_id":"c1",
                "output":[{"type":"input_text", "text":"é"}, {"type":"input_image"},
                    {"type":"input_text", "text":"ok"}]}),
        ),
        count(usage(10, 0, 1), usage(10, 0, 1)),
    ];
    let root = home(&[("a", &records)]);
    let report = run(
        root.path(),
        ReflectOptions {
            large_output_bytes: 4,
            ..Default::default()
        },
    );
    let scripts = report.scripts.as_ref().unwrap();
    assert_eq!(
        (scripts.actions, scripts.commands, scripts.errors),
        (2, 1, 1)
    );
    assert_eq!((report.summary.matched, report.summary.bash_errors), (1, 0));
    assert_eq!(json!(report.findings)[0]["bytes"], 4);
}

#[test]
fn a_command_that_fails_in_several_scripts_recurs() {
    let inside = |id: &str, command: &str, folder: &str, status: &str, code: Option<i64>| {
        line(
            "event_msg",
            json!({"type":"item_completed", "item":{"type":"CommandExecution", "id":id,
                "command":["/bin/zsh", "-lc", command], "cwd":folder, "status":status,
                "exit_code":code, "source":"unified_exec_startup",
                "aggregated_output":"private error\n"}}),
        )
    };
    let script = |id: &str| {
        line(
            "response_item",
            json!({"type":"custom_tool_call", "call_id":id, "name":"exec", "input":"private"}),
        )
    };
    let old = [
        header("a", json!({})),
        // Without a script before it, this is not evidence of another one.
        inside("a0", "private wait", "/private/p", "failed", Some(1)),
        script("s1"),
        inside("a1", "private build", "/private/p", "failed", Some(1)),
        inside("a2", "private wait", "/private/p", "failed", Some(1)),
        // Waiting for the same script does not start another one.
        call("w1", "wait", json!({"cell_id":"1"})),
        inside("a3", "private wait", "/private/p", "failed", Some(1)),
        inside("a4", "private rm", "/private/p", "declined", Some(-1)),
        inside("a5", "private odd", "/private/p", "completed", None),
    ];
    let new = [
        script("s2"),
        inside("b1", "private build", "/private/p", "completed", Some(0)),
        inside("b2", "private build", "/private/p", "failed", Some(1)),
        inside("b3", "private wait", "/private/q", "failed", Some(1)),
        inside("b4", "private rm", "/private/p", "declined", Some(-1)),
    ];
    let records: Vec<_> = old.iter().chain(&new).cloned().collect();
    // A fork dates its copies anew. The original is outside the window of the last run.
    let mut fork = vec![header("b", json!({"forked_from_id":"a"}))];
    fork.extend(records[1..].iter().cloned());
    fork.push(said());
    let root = home(&[("a", &records), ("b", &fork)]);
    let report = run(root.path(), Default::default());
    let data = json!(report);
    assert_eq!(
        data["scripts"],
        json!({"actions":10, "commands":10, "errors":6, "timeouts":0, "unknownOutcomes":3,
            "recurringGroups":1})
    );
    assert_eq!(
        data["findings"],
        json!([{"kind":"recurringScriptError", "session":"S1", "failures":2, "successes":1,
            "evidence":[{"call":4, "result":4}, {"call":12, "result":12, "sameContent":true}]}])
    );
    let text = format_report(&report);
    assert!(text.contains(
        "Failed in 2 scripts in S1 (2 failed runs, 1 successful, same error again 1) · 4, 12"
    ));
    assert!(!(text + &data.to_string()).contains("private"));

    let records: Vec<_> = records.into_iter().map(|r| dated(r, OLD)).collect();
    let root = home(&[("a", &records), ("b", &fork)]);
    let report = run(
        root.path(),
        ReflectOptions {
            last: Some("7d".into()),
            ..Default::default()
        },
    );
    assert_eq!(report.summary.sessions, 1);
    assert!(report.scripts.is_none() && report.findings.is_empty());
}

#[test]
fn subagents_count_their_own_work_and_not_a_copy_of_their_parents() {
    let parent = [
        header("main", json!({})),
        started("t1"),
        model("large"),
        said(),
        count(usage(100, 0, 1), usage(100, 0, 1)),
        count(usage(200, 0, 1), usage(300, 0, 2)),
    ];
    // Newer versions copy the parent's header too, and mark where the copy ends.
    let marked = [
        spawned(
            "fork",
            "main",
            json!({"forked_from_id":"main", "subagent_history_start_ordinal":4}),
        ),
        header("main", json!({})),
        model("large"),
        count(usage(200, 0, 1), usage(300, 0, 2)),
        count(usage(210, 0, 1), usage(510, 0, 3)),
    ];
    // In an upgraded file the mark covers everything, its own requests included.
    let upgraded = [
        spawned(
            "old-fork",
            "main",
            json!({"forked_from_id":"main", "subagent_history_start_ordinal":6}),
        ),
        started("t1"),
        model("large"),
        count(usage(100, 0, 1), usage(100, 0, 1)),
        count(usage(200, 0, 1), usage(300, 0, 2)),
        count(usage(220, 0, 1), usage(520, 0, 3)),
    ];
    // Another session can begin with a request of the same size.
    let fresh = [
        spawned("fresh", "fork", json!({"subagent_history_start_ordinal":3})),
        started("t2"),
        count(usage(100, 0, 1), usage(100, 0, 1)),
    ];
    // Older versions named the parent only in the source.
    let mut unnamed = spawned("unnamed", "main", json!({"session_id":"unnamed"}));
    unnamed["payload"]
        .as_object_mut()
        .unwrap()
        .remove("parent_thread_id");
    let unnamed = [unnamed, count(usage(30, 0, 1), usage(30, 0, 1))];
    let guardian = [
        header(
            "guard",
            json!({"parent_thread_id":"main", "source":{"subagent":{"other":"guardian"}}}),
        ),
        count(usage(40, 0, 1), usage(40, 0, 1)),
    ];
    let lost = [
        spawned("lost", "deleted", json!({})),
        count(usage(50, 0, 1), usage(50, 0, 1)),
    ];
    let root = home(&[
        // Sorts after the subagents that copied it.
        ("z-main", &parent),
        ("a-fork", &marked),
        ("b-old-fork", &upgraded),
        ("c-fresh", &fresh),
        ("d-unnamed", &unnamed),
        ("e-guard", &guardian),
        ("f-lost", &lost),
    ]);
    let report = run(root.path(), Default::default());
    let r = json!(report.requests);
    assert_eq!(report.scan.files, 1);
    assert_eq!(r["main"]["context"]["sum"], 300);
    assert_eq!(r["subagents"]["sessions"], 4);
    assert_eq!(
        r["subagents"]["conversation"]["context"]["sum"],
        210 + 220 + 100 + 30
    );
    assert_eq!(r["sideByPurpose"]["guardian"]["context"]["sum"], 40);
    let scan = report.subagent_scan.as_ref().unwrap();
    assert_eq!((scan.files, scan.unattached_files), (5, 1));
    assert_eq!(scan.copied_entries_skipped, 2);
    assert!(format_report(&report).contains("because their session is gone"));

    // A subagent read on its own is a session, without its parent's part.
    let path = root.path().join(DAY).join("rollout-a-fork.jsonl");
    let report = run(&path, Default::default());
    assert_eq!(json!(report.requests)["main"]["context"]["sum"], 210);
    assert_eq!(report.diagnostics.inherited_entries_skipped, 3);
}

#[test]
fn only_a_fork_is_checked_for_copies() {
    let counts = [
        count(usage(100, 0, 1), usage(100, 0, 1)),
        count(usage(200, 0, 1), usage(300, 0, 2)),
    ];
    let session = |id: &str| [vec![header(id, json!({}))], counts.to_vec()].concat();
    // This session also has records of its responses, which a fork does not copy.
    let recorded = [
        header("recorded", json!({})),
        record("r1", usage(7, 0, 1)),
        count(usage(7, 0, 1), usage(7, 0, 1)),
        record("r2", usage(8, 0, 1)),
        count(usage(8, 0, 1), usage(15, 0, 2)),
    ];
    let fork = [
        spawned("fork", "recorded", json!({"forked_from_id":"recorded"})),
        count(usage(7, 0, 1), usage(7, 0, 1)),
        count(usage(8, 0, 1), usage(15, 0, 2)),
        count(usage(9, 0, 1), usage(24, 0, 3)),
    ];
    let root = home(&[
        ("a", &session("a")),
        ("b", &session("b")),
        ("c", &recorded),
        ("d", &fork),
    ]);
    let r = json!(run(root.path(), Default::default()).requests);
    assert_eq!(r["main"]["requests"], 6);
    assert_eq!(r["main"]["context"]["sum"], 300 + 300 + 15);
    assert_eq!(r["subagents"]["conversation"]["context"]["sum"], 9);
}

#[test]
fn a_copy_is_recognized_within_the_family_of_one_session() {
    // Codex dropped this from the original when it upgraded the file. Two forks kept it.
    let lost = count(usage(40, 0, 1), usage(940, 0, 9));
    let first = count(usage(100, 0, 1), usage(100, 0, 1));
    let second = count(usage(200, 0, 1), usage(300, 0, 2));
    let fork =
        |id: &str, from: &str| spawned(id, from, json!({"session_id":"b", "forked_from_id":from}));
    let root = home(&[
        (
            "1-a",
            &[header("a", json!({})), first.clone(), second.clone()],
        ),
        ("2-b", &[header("b", json!({})), first.clone()]),
        // Its own request equals one in an unrelated session.
        (
            "3",
            &[fork("c", "b"), first.clone(), second.clone(), lost.clone()],
        ),
        ("4", &[fork("d", "b"), first.clone(), lost]),
        // A fork of a fork copies what that one copied.
        (
            "5",
            &[
                fork("e", "c"),
                first,
                second,
                count(usage(250, 0, 1), usage(550, 0, 3)),
            ],
        ),
    ]);
    // An archived subagent is still compared after the one it was forked from.
    let archive = root.path().join("archived_sessions");
    fs::create_dir(&archive).unwrap();
    fs::rename(
        root.path().join(DAY).join("rollout-5.jsonl"),
        archive.join("rollout-5.jsonl"),
    )
    .unwrap();
    let r = json!(run(root.path(), Default::default()).requests);
    assert_eq!(r["main"]["context"]["sum"], 300 + 100);
    let agents = &r["subagents"];
    assert_eq!(agents["sessions"], 2);
    assert_eq!(agents["conversation"]["context"]["sum"], 200 + 40 + 250);
}

#[test]
fn a_response_cut_short_is_counted_once_with_its_own_usage() {
    let records = [
        header("a", json!({})),
        record("r1", usage(100, 0, 1)),
        count(usage(100, 0, 1), usage(100, 0, 1)),
        // The total grows by the new response, and the last usage stays as it was.
        record("r2", usage(20, 0, 2)),
        count(usage(100, 0, 1), usage(120, 0, 3)),
        // The same without a record of the response.
        count(usage(100, 0, 1), usage(150, 0, 7)),
        // An ordinary response of the same size as the last one.
        count(usage(100, 0, 1), usage(250, 0, 8)),
    ];
    let root = home(&[("a", &records)]);
    let report = run(root.path(), Default::default());
    assert_eq!(report.requests.main.requests, 4);
    assert_eq!(
        json!(report.requests)["main"]["context"]["sum"],
        100 + 20 + 30 + 100
    );
    assert_eq!(json!(report.usage)["output"]["sum"], 8);

    let estimate = json!({"input_tokens":0, "output_tokens":0, "total_tokens":50});
    let records = [
        header("a", json!({})),
        // The total does not change with an estimate, but the last usage does.
        count(usage(100, 0, 1), usage(100, 0, 1)),
        count(estimate.clone(), usage(100, 0, 1)),
        count(estimate, usage(120, 0, 2)),
        // A count that covers two responses, both recorded.
        record("r1", usage(70, 0, 1)),
        count(usage(70, 0, 1), usage(190, 0, 3)),
        record("r2", usage(5, 0, 1)),
        record("r3", usage(70, 0, 1)),
        count(usage(70, 0, 1), usage(265, 0, 5)),
        // No count repeats a summary, so the next equal one is a request.
        record("r4", usage(30, 0, 1)),
        line(
            "compacted",
            json!({"window_id":"w1", "compaction_response_id":"r4"}),
        ),
        count(usage(30, 0, 1), usage(295, 0, 6)),
    ];
    let root = home(&[("a", &records)]);
    let r = json!(run(root.path(), Default::default()).requests);
    assert_eq!(r["main"]["context"]["sum"], 100 + 20 + 70 + 5 + 70 + 30);
    assert_eq!(r["side"]["context"]["sum"], 30);
}

#[test]
fn a_safety_check_counts_once_whether_or_not_it_kept_a_file() {
    let check = |response: &str, usage| {
        line(
            "event_msg",
            json!({"type":"raw_response_completed", "response_id":response, "token_usage":usage,
                "guardian":{"parent_turn_id":"t1", "model":"guard"}}),
        )
    };
    let session = [
        header("main", json!({})),
        count(usage(10, 0, 1), usage(10, 0, 1)),
        check("g1", usage(40, 0, 1)),
        check("g2", usage(50, 0, 1)),
    ];
    let reviewer = [
        header(
            "guard",
            json!({"parent_thread_id":"main", "source":{"subagent":{"other":"guardian"}}}),
        ),
        record("g2", usage(50, 0, 1)),
        count(usage(50, 0, 1), usage(50, 0, 1)),
    ];
    let root = home(&[("a", &session), ("b", &reviewer)]);
    let r = json!(run(root.path(), Default::default()).requests);
    assert_eq!(r["main"]["requests"], 1);
    assert_eq!(r["sideByPurpose"]["guardian"]["requests"], 2);
    assert_eq!(r["sideByPurpose"]["guardian"]["context"]["sum"], 90);
}

#[test]
fn a_copy_with_a_new_date_does_not_enter_the_window() {
    let old = |entry| dated(entry, OLD);
    let parent = [
        old(header("main", json!({}))),
        old(started("t1")),
        old(count(usage(100, 0, 1), usage(100, 0, 1))),
        old(count(usage(200, 0, 1), usage(300, 0, 2))),
        said(),
        count(usage(250, 0, 1), usage(550, 0, 3)),
    ];
    let fork = [
        spawned("fork", "main", json!({"forked_from_id":"main"})),
        started("t1"),
        count(usage(100, 0, 1), usage(100, 0, 1)),
        count(usage(200, 0, 1), usage(300, 0, 2)),
        count(usage(7, 0, 1), usage(307, 0, 3)),
    ];
    let root = home(&[("a", &parent), ("b", &fork)]);
    let r = json!(run(root.path(), week()).requests);
    assert_eq!(r["main"]["context"]["sum"], 250);
    assert_eq!(r["subagents"]["conversation"]["context"]["sum"], 7);
}

#[test]
fn sessions_are_found_compressed_archived_and_on_other_days() {
    let session = |id: &str, size| {
        [
            header(id, json!({})),
            count(usage(size, 0, 1), usage(size, 0, 1)),
        ]
    };
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    write(
        root,
        "sessions/2026/03/01/rollout-a.jsonl.zst",
        &session("a", 1),
    );
    write(
        root,
        "archived_sessions/rollout-b.jsonl.zst",
        &session("b", 2),
    );
    // Codex is compressing this one, and the plain file is the live one.
    write(
        root,
        "sessions/2026/03/02/rollout-c.jsonl",
        &session("c", 4),
    );
    write(
        root,
        "sessions/2026/03/02/rollout-c.jsonl.zst",
        &session("c", 800),
    );
    write(
        root,
        "sessions/2026/03/03/rollout-d.jsonl.zst",
        &[
            spawned("d", "a", json!({})),
            count(usage(16, 0, 1), usage(16, 0, 1)),
        ],
    );
    // Codex keeps other JSONL files in its home.
    write(root, "sessions/index.jsonl", &session("x", 800));
    write(root, "history/rollout-y.jsonl", &session("y", 800));
    fs::write(
        root.join("sessions/2026/03/03/rollout-e.jsonl.zst"),
        "private",
    )
    .unwrap();
    let report = run(root, Default::default());
    let sum = |report: &Report| json!(report.requests)["main"]["context"]["sum"].clone();
    assert_eq!(sum(&report), 1 + 2 + 4);
    assert_eq!(
        (report.scan.files, report.diagnostics.unreadable_files),
        (4, 1)
    );
    let agents = |report: &Report| {
        json!(report.requests)["subagents"]["conversation"]["context"]["sum"].clone()
    };
    assert_eq!(agents(&report), 16);

    // One day or one file still finds subagents that started on another day.
    for path in [
        "sessions/2026/03/01",
        "sessions/2026/03/01/rollout-a.jsonl.zst",
    ] {
        let report = run(&root.join(path), Default::default());
        assert_eq!((sum(&report), agents(&report)), (json!(1), json!(16)));
    }
    let exclude = |names: &[&str]| ReflectOptions {
        exclude: names.iter().map(|name| (*name).into()).collect(),
        ..Default::default()
    };
    let report = run(
        root,
        exclude(&[
            "sessions/2026/03/01",
            "archived_sessions/rollout-b.jsonl.zst",
        ]),
    );
    assert_eq!((sum(&report), report.scan.excluded), (json!(4), 2));
    // The excluded session's subagent goes with it. Its session was not opened.
    assert_eq!(json!(report.requests)["subagents"]["sessions"], 0);
    assert_eq!(report.subagent_scan.unwrap().unattached_files, 1);
    // A subagent can be excluded on its own, or with the day it started on.
    for name in [
        "sessions/2026/03/03",
        "sessions/2026/03/03/rollout-d.jsonl.zst",
    ] {
        let report = run(root, exclude(&[name]));
        assert_eq!(sum(&report), 1 + 2 + 4);
        assert!(report.subagent_scan.is_none());
    }
    for name in ["private", ""] {
        let missing = ReflectOptions {
            harness: Harness::Codex,
            sessions: Some(root.into()),
            ..exclude(&[name])
        };
        let error = reflect(&missing).unwrap_err().to_string();
        assert!(error.contains("did not match") && !error.contains("private"));
    }

    let month = run(&root.join("sessions/2026/03/01/.."), exclude(&["02"]));
    assert_eq!((sum(&month), agents(&month)), (json!(1), json!(16)));

    // A home can have the name of one of its own folders.
    let named = root.join("more/sessions");
    write(
        &named,
        "sessions/2026/03/01/rollout-f.jsonl",
        &session("f", 32),
    );
    assert_eq!(sum(&run(&named, Default::default())), 32);
}

#[test]
fn outside_a_home_nothing_beyond_the_selection_is_read() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let one = count(usage(1, 0, 1), usage(1, 0, 1));
    let agent = |id: &str| [spawned(id, "a", json!({})), one.clone()];
    write(
        root,
        "cases/42/rollout-a.jsonl",
        &[header("a", json!({})), one.clone()],
    );
    write(root, "cases/42/rollout-b.jsonl", &agent("b"));
    write(root, "cases/43/rollout-c.jsonl", &agent("c"));
    write(root, "cases/more/rollout-d.jsonl", &agent("d"));
    let agents = |path: &str| {
        let report = run(&root.join(path), Default::default());
        json!(report.requests)["subagents"]["sessions"].clone()
    };
    assert_eq!(agents("cases/42/rollout-a.jsonl"), 1);
    assert_eq!(agents("cases/42"), 1);
    assert_eq!(agents("cases"), 3);
}

#[test]
fn a_response_cut_short_does_not_take_the_usage_of_the_next() {
    let records = [
        header("a", json!({})),
        started("t1"),
        call("c1", "exec_command", json!({"cmd":"private"})),
        line("event_msg", json!({"type":"turn_aborted"})),
        started("t2"),
        said(),
        // Its result can arrive before its usage.
        call("c2", "exec_command", json!({"cmd":"private"})),
        output("c2", "Process exited with code 0\nOutput:\n"),
        count(usage(10, 0, 1), usage(10, 0, 1)),
        line("private", json!(7)),
    ];
    let root = home(&[("a", &records)]);
    let report = run(root.path(), Default::default());
    let s = &report.summary;
    assert_eq!((s.assistant_messages, s.tool_calls, s.matched), (2, 2, 1));
    assert_eq!(report.requests.main.requests, 1);
    assert_eq!(report.usage.input.reported, 1);
    assert_eq!(report.diagnostics.malformed, 1);
}

#[test]
fn the_cli_finds_the_codex_home_and_rejects_what_it_cannot_do() {
    let records = [
        header("a", json!({})),
        count(usage(10, 0, 1), usage(10, 0, 1)),
    ];
    let root = home(&[("a", &records)]);
    let cli = |home: &Path, args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_reverie"))
            .env("CODEX_HOME", home)
            .args(args)
            .output()
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (out.status.code(), text(out.stdout), text(out.stderr))
    };
    let (status, text, _) = cli(root.path(), &["reflect", "--harness", "codex"]);
    assert_eq!(status, Some(0));
    assert!(text.contains("Model requests · Main 1"));
    let (status, _, error) = cli(root.path(), &["exposure", "--harness", "codex"]);
    assert_eq!(status, Some(2));
    assert!(error.contains("exposure reads OMP sessions only."));
    let (status, _, error) = cli(
        &root.path().join("private"),
        &["reflect", "--harness=codex"],
    );
    assert_eq!(status, Some(2));
    assert!(error.contains("Codex home") && !error.contains("private"));
    // The other readers do not mistake a Codex file for their own.
    for harness in [Harness::Omp, Harness::ClaudeCode] {
        let report = reflect(&ReflectOptions {
            harness,
            sessions: Some(root.path().join(DAY)),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(report.requests.main.requests, 0);
        assert_eq!(report.diagnostics.rejected_files, 1);
    }
}

#[test]
fn a_command_the_shell_cannot_find_is_read_from_every_kind_of_output() {
    let gone = "zsh:1: command not found: private-tool";
    let wrapper = json!({"output":format!("{gone}\ndone"), "metadata":{"exit_code":0}});
    let records = [
        header("a", json!({})),
        call("c1", "exec_command", json!({"cmd":"private 1"})),
        output(
            "c1",
            &format!("Process exited with code 127\nOutput:\n{gone}\n"),
        ),
        call("c2", "shell", json!({"command":["private 2"]})),
        output("c2", &wrapper.to_string()),
        line(
            "event_msg",
            json!({"type":"item_completed", "item":{"type":"CommandExecution", "id":"n1",
                "command":["private 3"], "cwd":"/private", "status":"completed", "exit_code":0,
                "aggregated_output":format!("{gone}\n")}}),
        ),
    ];
    let report = run(home(&[("a", &records)]).path(), Default::default());
    assert_eq!(
        json!(report.findings),
        json!([{"kind":"missingCommand", "sessions":1, "succeeded":2, "evidence":[
            {"session":"S1", "result":3, "succeeded":false},
            {"session":"S1", "result":5, "succeeded":true},
            {"session":"S1", "result":6, "succeeded":true}]}])
    );
}
