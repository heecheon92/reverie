use reverie::{ReflectOptions, format_report, reflect};
use serde_json::{Value, json};
use std::{fs, io::Write};
use tempfile::TempDir;

fn history(files: &[&[Value]]) -> (TempDir, ReflectOptions) {
    let root = tempfile::tempdir().unwrap();
    for (index, records) in files.iter().enumerate() {
        let path = root.path().join(format!("private-{index}.jsonl"));
        let mut file = fs::File::create(path).unwrap();
        // CRLF, no final newline. Strings denote raw lines, including damaged records.
        for (i, record) in records.iter().enumerate() {
            if i > 0 {
                file.write_all(b"\r\n").unwrap();
            }
            if let Some(raw) = record.as_str() {
                file.write_all(raw.as_bytes()).unwrap();
            } else {
                write!(file, "{record}").unwrap();
            }
        }
    }
    let options = ReflectOptions {
        sessions: Some(root.path().into()),
        ..Default::default()
    };
    (root, options)
}

fn header() -> Value {
    json!({"type":"session", "id":"private-id", "cwd":"/private", "version":3})
}

fn message(body: Value) -> Value {
    json!({"type":"message", "timestamp":"2026-01-01T12:00:00Z", "message":body})
}

fn assistant(calls: &[Value]) -> Value {
    message(json!({"role":"assistant", "content":calls}))
}

fn read(id: &str, args: Value) -> Value {
    json!({"type":"toolCall", "id":id, "name":"read", "arguments":args})
}

fn bash(id: &str) -> Value {
    json!({"type":"toolCall", "id":id, "name":"bash", "arguments":{"command":"echo private"}})
}

fn result(id: &str, name: &str, error: bool) -> Value {
    message(
        json!({"role":"toolResult", "toolCallId":id, "toolName":name, "isError":error, "content":[]}),
    )
}

#[test]
fn usage_distinguishes_zero_partial_and_unavailable_counts() {
    let (_dir, opts) = history(&[&[
        json!({"type":"title","v":1,"title":"private"}),
        header(),
        "".into(),
        message(json!({"role":"assistant","content":[],
            "usage":{"input":0,"output":3,"cacheRead":-1,"cacheWrite":"99"}})),
        assistant(&[]),
        json!({"type":"model_usage","usage":{"input":4,"cacheRead":0}}),
    ]]);
    let r = reflect(&opts).unwrap();
    assert_eq!(r.summary.assistant_messages, 2);
    assert_eq!(r.summary.auxiliary_calls, 1);
    assert_eq!(
        json!(r.usage),
        json!({
            "input":{"sum":4,"reported":2}, "output":{"sum":3,"reported":1},
            "cacheRead":{"sum":0,"reported":1}, "cacheWrite":{"sum":null,"reported":0},
            "totalTokens":{"sum":null,"reported":0}
        })
    );
    assert!(format_report(&r).contains("unavailable"));
}

#[test]
fn window_includes_both_endpoints_and_filters_events_in_old_sessions() {
    let now = 1_767_355_200_000_i64; // 2026-01-02T12:00:00Z
    let at = |mut entry: Value, time: &str| {
        entry["timestamp"] = time.into();
        entry
    };
    let (_dir, mut opts) = history(&[
        &[
            at(header(), "2020-01-01T00:00:00Z"),
            at(
                assistant(&[read("old", json!({"path":"private"}))]),
                "2026-01-01T11:59:59Z",
            ),
            result("old", "read", false),
            json!({"type":"message","message":{"role":"assistant","content":[],"timestamp":now}}),
            at(assistant(&[]), "2026-01-02T12:00:00.001Z"),
            at(assistant(&[]), "invalid"),
        ],
        &[header(), at(assistant(&[]), "2025-12-25T00:00:00Z")],
    ]);
    opts.now_ms = Some(now);
    opts.last = Some("1d".into());
    let r = reflect(&opts).unwrap();
    assert_eq!(r.summary.sessions, 1);
    assert_eq!(r.summary.assistant_messages, 1);
    assert_eq!(r.diagnostics.unmatched_results, 1);
    assert_eq!(r.diagnostics.missing_timestamp, 1);
    assert_eq!(r.scan.outside_window, 1);
    opts.last = Some("24h".into());
    assert_eq!(json!(reflect(&opts).unwrap()), json!(r));
    opts.last = None;
    assert_eq!(reflect(&opts).unwrap().summary.assistant_messages, 5);
}

#[test]
fn repeated_reads_require_matching_successful_local_ranges_in_one_session() {
    let range = |id, offset| read(id, json!({"path":"private","limit":1,"offset":offset}));
    let url = |id| read(id, json!({"path":"https://example.org"}));
    let mut first = vec![
        header(),
        assistant(&[
            range("1", 2),
            range("2", 2),
            range("3", 3),
            range("4", 3),
            url("5"),
            url("6"),
        ]),
    ];
    first.extend(["2", "1", "3", "5", "6", "4"].map(|id| result(id, "read", id == "4")));
    let mut second = first.clone();
    second[0]["id"] = "other".into();
    let (_dir, opts) = history(&[&first, &second]);
    let r = reflect(&opts).unwrap();
    assert_eq!(r.summary.repeated_reads, 2);
    assert_eq!(r.summary.successful_reads, 10);
    let findings = json!(r.findings);
    assert_eq!(findings[0]["session"], "S1");
    assert_eq!(findings[1]["session"], "S2");
}

#[test]
fn repeated_reads_ignore_the_intent_label_but_not_the_range() {
    let labeled = |id, path, label| read(id, json!({"path":path,"i":label}));
    let mut records = vec![
        header(),
        assistant(&[
            labeled("1", "private:1-9", "Reading private"),
            labeled("2", "private:1-9", "Checking private"),
            labeled("3", "private:10-19", "Reading private"),
        ]),
    ];
    records.extend(["1", "2", "3"].map(|id| result(id, "read", false)));
    let (_dir, opts) = history(&[&records]);
    let r = reflect(&opts).unwrap();
    assert_eq!(r.summary.repeated_reads, 1);
    assert_eq!(
        json!(r.findings)[0]["evidence"],
        json!([{"call":2,"result":3},{"call":2,"result":4,"sameContent":true}])
    );
}

#[test]
fn repeated_reads_compare_content_with_the_previous_read() {
    let returned = |id: &str, content: Value| {
        let mut record = result(id, "read", false);
        record["message"]["content"] = content;
        record
    };
    let text = |s: &str| json!([{"type":"text","text":s}]);
    // Same caption, but the externalized image differs.
    let image = |hash: &str| {
        json!([{"type":"text","text":"private"},
            {"type":"image","mimeType":"image/png","data":format!("blob:sha256:{hash}")}])
    };
    let mut pruned = returned("a5", text("a"));
    pruned["message"]["prunedAt"] = 1.into();
    let reads = |path: &str, ids: &[&str]| {
        let calls: Vec<_> = ids
            .iter()
            .map(|id| read(id, json!({"path":path})))
            .collect();
        assistant(&calls)
    };
    let (_dir, opts) = history(&[&[
        header(),
        reads("private-a", &["a1", "a2", "a3", "a4", "a5", "a6"]),
        reads("private-b", &["b1", "b2", "b3"]),
        returned("a1", text("a")),
        returned("a2", text("b")),
        // Back to the first content: still a change since the previous read.
        returned("a3", text("a")),
        returned("a4", text("a")),
        pruned,
        returned("a6", text("a")),
        returned("b1", image("1")),
        returned("b2", image("2")),
        returned("b3", image("2")),
    ]]);
    let r = reflect(&opts).unwrap();
    assert_eq!(r.summary.repeated_reads, 7);
    assert_eq!(r.summary.repeated_reads_same_content, 2);
    assert_eq!(r.summary.repeated_reads_changed, 3);
    let same = |finding: usize| -> Vec<Value> {
        let findings = json!(r.findings);
        let evidence = findings[finding]["evidence"].as_array().unwrap();
        evidence.iter().map(|p| p["sameContent"].clone()).collect()
    };
    assert_eq!(
        json!(same(0)),
        json!([null, false, false, true, null, null])
    );
    assert_eq!(json!(same(1)), json!([null, false, true]));
    let report = format_report(&r);
    assert!(report.contains("Repeated reads 7 (2 same content, 3 changed, 2 not comparable)"));
    assert!(!report.contains("private") && !report.contains("blob"));
}

#[test]
fn repeated_reads_with_the_same_content_rank_first() {
    let mut records = vec![header()];
    for (path, contents) in [
        ("private-changed", vec!["1", "2", "3"]),
        ("private-same", vec!["1", "1"]),
    ] {
        for (index, content) in contents.into_iter().enumerate() {
            let id = format!("{path}-{index}");
            records.push(assistant(&[read(&id, json!({"path":path}))]));
            let mut output = result(&id, "read", false);
            output["message"]["content"] = json!([{"type":"text","text":content}]);
            records.push(output);
        }
    }
    let (_dir, opts) = history(&[&records]);
    let report = format_report(&reflect(&opts).unwrap());
    let same = report.find("2 occurrences in S1 (1 same content)").unwrap();
    let changed = report.find("3 occurrences in S1 (2 changed)").unwrap();
    assert!(same < changed);
}

#[test]
fn copied_entries_count_once_across_files() {
    let entry = |id: &str, mut record: Value| {
        record["id"] = id.into();
        record
    };
    let usage =
        json!({"type":"model_usage","timestamp":"2026-01-01T12:00:00Z","usage":{"input":5}});
    let shared = [
        entry("a", assistant(&[bash("1")])),
        entry("b", result("1", "bash", true)),
        entry("c", usage),
    ];
    let file = |extra: &[Value]| [&[header()][..], &shared[..], extra].concat();
    // Same short ID at another time, and another ID at the same time, are new work.
    let mut later = entry("a", assistant(&[]));
    later["timestamp"] = "2026-01-01T12:00:01Z".into();
    let (_dir, mut opts) = history(&[
        // A rejected file must not claim entries from the files after it.
        &file(&[header()]),
        &file(&[]),
        &file(&[later, entry("d", assistant(&[]))]),
        &file(&[]),
    ]);
    let r = reflect(&opts).unwrap();
    assert_eq!(r.diagnostics.rejected_files, 1);
    assert_eq!(r.diagnostics.copied_entries_skipped, 6);
    assert_eq!(r.scan.copied, 1);
    assert_eq!(r.scan.outside_window, 0);
    assert_eq!(r.summary.sessions, 2);
    assert_eq!(r.summary.assistant_messages, 3);
    assert_eq!(r.summary.auxiliary_calls, 1);
    assert_eq!(r.summary.bash_errors, 1);
    assert_eq!(r.usage.input.sum, Some(5));
    assert_eq!(r.diagnostics.unmatched_calls, 0);
    assert_eq!(r.diagnostics.unmatched_results, 0);
    let text = format_report(&r);
    assert!(text.contains("1 files with only copied activity"));
    assert!(text.contains("6 copied entries skipped"));

    // Copies outside the window are outside activity, not copied activity.
    opts.last = Some("1h".into());
    opts.now_ms = Some(1_800_000_000_000);
    let r = reflect(&opts).unwrap();
    assert_eq!(r.scan.outside_window, 3);
    assert_eq!(r.scan.copied, 0);
}

#[test]
fn numeric_entry_timestamps_identify_copies_but_missing_timestamps_do_not() {
    let records = [
        header(),
        json!({"type":"model_usage","id":"a","timestamp":0,"usage":{"input":10}}),
        json!({"type":"model_usage","id":"b","usage":{"input":1}}),
    ];
    let (_dir, opts) = history(&[&records, &records]);
    let r = reflect(&opts).unwrap();
    assert_eq!(r.diagnostics.copied_entries_skipped, 1);
    assert_eq!(r.requests.side.requests, 3);
    assert_eq!(r.usage.input.sum, Some(12));
}

#[test]
fn invalid_declared_boundaries_do_not_admit_inherited_usage() {
    // Null means that nothing was inherited.
    for (marker, accepted) in [(json!(42), 0), (json!(""), 0), (Value::Null, 1)] {
        let mut fork = header();
        fork["inheritedThroughEntryId"] = marker;
        let (_dir, opts) = history(&[&[fork, assistant(&[])]]);
        let r = reflect(&opts).unwrap();
        assert_eq!(r.diagnostics.rejected_files, 1 - accepted);
        assert_eq!(r.requests.main.requests, accepted);
    }
}

#[test]
fn copied_activity_does_not_repeat_diagnostics() {
    let mut malformed = assistant(&[json!({"type":"toolCall","name":"read"})]);
    malformed["id"] = "a".into();
    let mut undated = assistant(&[]);
    undated["id"] = "b".into();
    // An invalid date still supplies the timestamp string used for identity.
    undated["timestamp"] = "unknown".into();
    let records = [header(), malformed, undated];
    let (_dir, opts) = history(&[&records, &records]);
    let r = reflect(&opts).unwrap();
    assert_eq!(r.diagnostics.malformed, 1);
    assert_eq!(r.diagnostics.missing_timestamp, 1);
    assert_eq!(r.diagnostics.copied_entries_skipped, 2);
    assert_eq!(r.scan.copied, 1);
}

#[test]
fn bash_errors_count_orphans_but_group_only_matched_failures() {
    let mut exit = result("2", "bash", false);
    exit["message"]["details"] = json!({"exitCode":2});
    let mut timeout = result("3", "bash", true);
    timeout["message"]["details"] = json!({"timedOut":true});
    let (_dir, opts) = history(&[&[
        header(),
        assistant(&["1", "2", "3", "4", "5", "6"].map(bash)),
        exit,
        result("1", "bash", true),
        timeout,
        message(json!({"role":"toolResult","toolName":"bash","toolCallId":"4","content":[]})),
        result("5", "bash", false),
        result("6", "other", true),
        result("orphan", "bash", true),
        message(json!({"role":"bashExecution","exitCode":1,"command":"echo private"})),
    ]]);
    let r = reflect(&opts).unwrap();
    assert_eq!(r.summary.bash_errors, 3);
    assert_eq!(r.summary.bash_timeouts, 1);
    assert_eq!(r.diagnostics.unknown_outcomes, 1);
    assert_eq!(r.diagnostics.unmatched_calls, 1);
    assert_eq!(r.diagnostics.unmatched_results, 2);
    assert_eq!(
        json!(r.findings)[0]["evidence"],
        json!([{"call":2,"result":3},{"call":2,"result":4}])
    );
}

#[test]
fn inline_bytes_sum_utf8_text_only() {
    let mut output = result("a", "other", false);
    output["message"]["details"] = json!({"raw":"private"});
    output["message"]["content"] = json!([
        {"type":"text","text":"🌙"}, {"type":"text","text":"꿈"}, {"type":"image","data":"private"}
    ]);
    let (_dir, mut opts) = history(&[&[header(), output, result("b", "other", false)]]);
    opts.large_output_bytes = 7;
    let r = reflect(&opts).unwrap();
    assert_eq!(
        json!(r.findings),
        json!([{"kind":"largeOutput","bytes":7,"session":"S1","result":2}])
    );
    assert_eq!(r.summary.measured_outputs, 1);
    opts.large_output_bytes = 8;
    assert_eq!(reflect(&opts).unwrap().summary.large_outputs, 0);
}

#[test]
fn skips_inherited_prefix_and_rejects_ambiguous_or_unsupported_journals() {
    let mut fork = header();
    fork["parentSession"] = "parent".into();
    fork["inheritedThroughEntryId"] = "stop".into();
    let mut stop = result("1", "bash", true);
    stop["id"] = "stop".into();
    let (_dir, opts) = history(&[
        &[fork.clone(), assistant(&[bash("1")]), stop, assistant(&[])],
        &[fork, assistant(&[])],
        &[header(), header()],
        &[json!({"type":"session","id":"future","version":4})],
        &[assistant(&[])],
        &[],
        &[json!({"type":"session","id":"legacy"}), assistant(&[])],
    ]);
    let r = reflect(&opts).unwrap();
    assert_eq!(r.diagnostics.rejected_files, 5);
    assert_eq!(r.diagnostics.parent_sessions, 1);
    assert_eq!(r.diagnostics.inherited_entries_skipped, 2);
    assert_eq!(r.summary.sessions, 2);
    assert_eq!(r.summary.tool_calls, 0);
}

#[test]
fn recovers_after_oversized_and_damaged_lines_and_reports_torn_tail() {
    let mut output = result("1", "bash", true);
    output["message"]["content"] = json!([{"type":"text","text":"한글"}]);
    let (_dir, mut opts) = history(&[&[
        header(),
        "x".repeat(16 * 1024 * 1024 + 1).into(),
        Value::Null,
        "".into(),
        assistant(&[bash("1")]),
        output,
        r#"{"type":"#.into(),
    ]]);
    opts.large_output_bytes = 6;
    let r = reflect(&opts).unwrap();
    assert_eq!(r.diagnostics.malformed, 2);
    assert_eq!(r.diagnostics.oversized, 1);
    assert_eq!(json!(r.findings)[0]["result"], 6);
    assert_eq!(r.summary.bash_errors, 1);
}

#[test]
fn reports_keep_trace_content_private_and_leave_originals_intact() {
    let mut command = bash("private");
    command["arguments"]["command"] = "touch private".into();
    let mut output = result("private", "bash", true);
    output["message"]["content"] = json!([{"type":"text","text":"private"}]);
    let (dir, mut opts) = history(&[&[
        header(),
        message(json!({"role":"user","content":"private"})),
        assistant(&[command, read("private-read", json!({"path":"private"}))]),
        output,
        result("private-read", "read", false),
        result("unknown", "private-tool", true),
        "private".into(),
    ]]);
    let path = dir.path().join("private-0.jsonl");
    let original = fs::read(&path).unwrap();
    opts.large_output_bytes = 1;
    let r = reflect(&opts).unwrap();
    let report = format!("{}{}", json!(r), format_report(&r));
    assert!(!report.contains("private") && !report.contains("touch"));
    opts.show_sources = true;
    let visible = json!(reflect(&opts).unwrap());
    assert_eq!(visible["sources"], json!({"S1":"private-0.jsonl"}));
    for secret in ["private-id", "private-tool", "touch"] {
        assert!(!visible.to_string().contains(secret));
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn deeply_nested_arguments_and_duplicate_ids_preserve_other_observations() {
    // Build raw JSON to avoid recursing 12,000 levels in the test itself.
    let range = format!("{}0{}", "[".repeat(12_000), "]".repeat(12_000));
    let nested = assistant(&[read("deep", json!({"path":"private","range":0}))])
        .to_string()
        .replace("\"range\":0", &format!("\"range\":{range}"));
    let (_dir, opts) = history(&[&[
        header(),
        nested.into(),
        result("deep", "read", false),
        assistant(&[bash("dup"), bash("dup")]),
        result("dup", "bash", true),
        assistant(&[bash("ok")]),
        result("ok", "bash", true),
    ]]);
    let r = reflect(&opts).unwrap();
    assert_eq!(r.summary.successful_reads, 1);
    assert_eq!(r.summary.bash_errors, 2);
    assert_eq!(r.diagnostics.unmatched_results, 1);
    assert_eq!(r.diagnostics.unmatched_calls, 2);
    assert_eq!(r.summary.recurring_bash_groups, 0);
}

#[test]
fn iso_minute_precision_offsets_and_normalization_match_the_reference() {
    let mut records = vec![header()];
    for timestamp in [
        "2025-03-02T00:00Z",
        "2025-03-02T02:00+02:00",
        "2025-03-01T24:00:00Z",
        "2025-02-30T00:00:00Z",
        "2025-03-02T00:00:00z",
        "2025-03-01T23:59:60Z",
    ] {
        records.push(json!({"type":"model_usage", "timestamp":timestamp}));
    }
    let (_root, mut opts) = history(&[&records]);
    opts.last = Some("1h".into());
    opts.now_ms = Some(1_740_873_600_000); // 2025-03-02T00:00:00Z
    let report = reflect(&opts).unwrap();
    assert_eq!(report.summary.auxiliary_calls, 4);
    assert_eq!(report.diagnostics.missing_timestamp, 2);
}

#[test]
fn a_command_the_shell_cannot_find_counts_once_per_result_across_sessions() {
    let gone = json!({"type":"text", "text":"bash: line 1: private-tool: command not found"});
    let ran = |id: &str, tool: &str, error: bool| {
        message(
            json!({"role":"toolResult", "toolCallId":id, "toolName":tool, "isError":error,
            "content":[gone, gone]}),
        )
    };
    let (_dir, opts) = history(&[
        &[header(), ran("a", "bash", true), ran("b", "read", false)],
        &[header(), ran("c", "bash", false)],
    ]);
    let r = reflect(&opts).unwrap();
    assert_eq!(
        json!(r.findings),
        json!([{"kind":"missingCommand", "sessions":2, "succeeded":1, "evidence":[
            {"session":"S1", "result":2, "succeeded":false},
            {"session":"S2", "result":2, "succeeded":true}]}])
    );
    assert!(!format_report(&r).contains("private"));
}
