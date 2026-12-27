//! Context exposure against invented journals with expected values worked out by hand,
//! and against a slow reference that rebuilds the context of every request.
use reverie::{ExposureOptions, ExposureReport, exposure, format_exposure};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs};

const TIME: &str = "2026-01-02T00:00:00Z";
const NOW_MS: i64 = 1_767_398_400_000; // 2026-01-03T00:00:00Z

fn run_with(files: &[Vec<Value>], options: ExposureOptions) -> ExposureReport {
    let root = tempfile::tempdir().unwrap();
    for (index, records) in files.iter().enumerate() {
        let mut lines = Vec::new();
        if records.first().is_none_or(|r| r["type"] != "session") {
            lines.push(json!({"type":"session", "id":"private-id", "version":3}).to_string());
        }
        lines.extend(records.iter().map(Value::to_string));
        fs::write(
            root.path().join(format!("private-{index}.jsonl")),
            lines.join("\n"),
        )
        .unwrap();
    }
    exposure(&ExposureOptions {
        sessions: Some(root.path().into()),
        now_ms: Some(NOW_MS),
        ..options
    })
    .unwrap()
}

fn run(records: Vec<Value>) -> ExposureReport {
    run_with(&[records], ExposureOptions::default())
}

fn entry(id: &str, parent: Option<&str>, kind: &str, fields: Value) -> Value {
    let mut entry = json!({"type":kind, "id":id, "parentId":parent, "timestamp":TIME});
    entry
        .as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    entry
}

fn user(id: &str, parent: Option<&str>, text: &str) -> Value {
    entry(
        id,
        parent,
        "message",
        json!({"message":{"role":"user", "content":text}}),
    )
}

/// A confirmed request that answers with `content`.
fn answer(id: &str, parent: &str, content: Value) -> Value {
    entry(
        id,
        Some(parent),
        "message",
        json!({"message":{"role":"assistant", "stopReason":"stop", "provider":"example",
            "model":"large", "content":content,
            "usage":{"input":9, "output":1, "cacheRead":0, "cacheWrite":0}}}),
    )
}

fn request(id: &str, parent: &str) -> Value {
    answer(id, parent, json!([]))
}

fn result(id: &str, parent: &str, call: &str, tool: &str, text: &str) -> Value {
    entry(
        id,
        Some(parent),
        "message",
        json!({"message":{"role":"toolResult", "toolCallId":call, "toolName":tool,
            "isError":false, "content":[{"type":"text", "text":text}]}}),
    )
}

/// Join entries into one chain, in order.
fn chain(mut records: Vec<Value>) -> Vec<Value> {
    for i in 1..records.len() {
        records[i]["parentId"] = records[i - 1]["id"].clone();
    }
    records
}

/// Line to (initial bytes, appearances, byte requests). The header is line 1.
fn by_line(report: &ExposureReport) -> BTreeMap<usize, (Option<u64>, u64, Option<u128>)> {
    report
        .elements
        .iter()
        .map(|e| (e.line, (e.initial_bytes, e.appearances, e.byte_requests)))
        .collect()
}

#[test]
fn compaction_replaces_old_context_and_keeps_the_recent_tail() {
    let report = run(chain(vec![
        user("a", None, "AAAAAAAAAA"),
        request("r1", "a"),
        user("b", None, "BB"),
        request("r2", "b"),
        user("c", None, "CC"),
        request("r3", "c"),
        user("d", None, "DDD"),
        request("r4", "d"),
        entry(
            "s",
            None,
            "compaction",
            json!({"summary":"SUM", "firstKeptEntryId":"d"}),
        ),
        user("e", None, "E"),
        request("r5", "e"),
        user("f", None, "F"),
        request("r6", "f"),
    ]));
    assert_eq!(report.requests.counted, 6);
    let expected = [
        (2, (Some(10), 4, Some(40))), // A
        (4, (Some(2), 3, Some(6))),   // B
        (6, (Some(2), 2, Some(4))),   // C
        (8, (Some(3), 3, Some(9))),   // D is kept past the compaction
        (10, (Some(3), 2, Some(6))),  // The summary is its own element
        (11, (Some(1), 2, Some(2))),  // E
        (13, (Some(1), 1, Some(1))),  // F
    ];
    assert_eq!(by_line(&report), expected.into());
    assert_eq!(report.total_byte_requests, 68);
}

#[test]
fn later_boundaries_win_and_an_old_summary_never_returns() {
    let report = run(chain(vec![
        user("a", None, "a"),
        user("b", None, "b"),
        entry(
            "s1",
            None,
            "compaction",
            json!({"summary":"first", "firstKeptEntryId":"b"}),
        ),
        request("r1", "s1"),
        // Reaches back past the first compaction, so A returns and its summary does not.
        entry(
            "s2",
            None,
            "compaction",
            json!({"summary":"second", "firstKeptEntryId":"a"}),
        ),
        request("r2", "s2"),
        entry("clear", None, "reset_boundary", json!({})),
        user("c", None, "c"),
        request("r3", "c"),
    ]));
    let seen: BTreeMap<_, _> = by_line(&report)
        .into_iter()
        .map(|(line, (_, appearances, _))| (line, appearances))
        .collect();
    assert_eq!(seen, [(2, 1), (3, 2), (4, 1), (6, 1), (9, 1)].into());
}

#[test]
fn an_answer_starts_counting_with_the_next_request() {
    let call = json!([
        {"type":"text", "text":"確認します"},
        {"type":"toolCall", "id":"t1", "name":"read", "arguments":{"path":"x"}},
        {"type":"toolCall", "id":"t2", "name":"private_tool", "arguments":{}}
    ]);
    let report = run(chain(vec![
        user("u", None, "안녕"),
        answer("r1", "u", call),
        result("x1", "r1", "t1", "read", "same"),
        result("x2", "x1", "t2", "private_tool", "same"),
        request("r2", "x2"),
        // Side requests are not main requests.
        entry(
            "m",
            None,
            "model_usage",
            json!({"purpose":"recap", "usage":{"input":9, "cacheRead":0, "cacheWrite":0}}),
        ),
    ]));
    let rows: Vec<_> = report
        .elements
        .iter()
        .map(|e| {
            let source = e.source.tool.unwrap_or(e.source.category);
            (e.line, source, e.initial_bytes, e.appearances)
        })
        .collect();
    let mut rows = rows;
    rows.sort_unstable();
    assert_eq!(
        rows,
        [
            (2, "user", Some(6), 2),
            (3, "assistant", Some(15), 1),
            // "read" + {"path":"x"} and "private_tool" + {}
            (3, "toolCalls", Some(4 + 12 + 12 + 2), 1),
            // Equal content in two results stays two elements.
            (4, "read", Some(4), 1),
            (5, "other", Some(4), 1),
        ]
    );
    assert_eq!(report.requests.counted, 2);
}

#[test]
fn branches_share_a_past_but_not_each_other() {
    let report = run(vec![
        user("root", None, "root"),
        user("left", Some("root"), "left"),
        request("l1", "left"),
        // Neither the compaction nor the edit may leak into the other branch.
        entry(
            "s",
            Some("l1"),
            "compaction",
            json!({"summary":"s", "firstKeptEntryId":"left"}),
        ),
        entry(
            "edit",
            Some("s"),
            "custom",
            json!({"customType":"shake-delta-v1", "data":{"ops":[
                {"kind":"suppressNote", "entryId":"left"}]}}),
        ),
        request("l2", "edit"),
        user("right", Some("root"), "right"),
        request("r1", "right"),
        request("r2", "r1"),
        // A second answer to the same prompt.
        request("l3", "left"),
    ]);
    let seen: BTreeMap<_, _> = by_line(&report)
        .into_iter()
        .map(|(line, (_, appearances, _))| (line, appearances))
        .collect();
    // suppressNote cannot remove a user message.
    assert_eq!(seen, [(2, 4), (3, 3), (5, 1), (8, 2)].into());
    assert_eq!(report.diagnostics.unsupported_edits, 1);
    assert_eq!(report.requests.counted, 5);
}

#[test]
fn forks_add_new_requests_to_inherited_context() {
    let shared = chain(vec![user("a", None, "aaaa"), request("r1", "a")]);
    let mut fork = shared.clone();
    fork.push(request("r2", "r1"));
    fork.push(request("r3", "r2"));
    let report = run_with(&[shared.clone(), fork.clone()], ExposureOptions::default());
    assert_eq!(report.requests.counted, 3);
    assert_eq!(report.elements.len(), 1);
    let element = &report.elements[0];
    assert_eq!((element.session.as_str(), element.line), ("S1", 2));
    assert_eq!((element.appearances, element.byte_requests), (3, Some(12)));

    // A declared fork leaves the parent's requests out even without the parent.
    let mut declared = vec![
        json!({"type":"session", "id":"private-id", "version":3, "inheritedThroughEntryId":"r1"}),
    ];
    declared.extend(fork);
    let first = run_with(&[declared.clone(), shared], ExposureOptions::default());
    assert_eq!((first.requests.counted, first.total_byte_requests), (3, 12));
    let report = run(declared);
    assert_eq!(report.requests.counted, 2);
    assert_eq!(report.elements[0].appearances, 2);
}

#[test]
fn only_earlier_files_own_copies() {
    let rows = vec![
        user("u", None, "a"),
        request("r", "u"),
        user("u", None, "bb"),
        request("r", "u"),
    ];
    let report = run_with(&[rows.clone(), rows], ExposureOptions::default());
    assert_eq!(report.requests.counted, 2);
    assert_eq!(
        by_line(&report),
        [(2, (Some(1), 1, Some(1))), (4, (Some(2), 1, Some(2)))].into()
    );
}

#[test]
fn a_window_counts_its_requests_with_all_context_still_in_use() {
    let mut records = chain(vec![
        user("a", None, "old"),
        request("r1", "a"),
        user("b", None, "dropped"),
        entry("clear", None, "reset_boundary", json!({})),
        user("c", None, "kept"),
        request("r2", "c"),
        request("r3", "r2"),
    ]);
    for record in &mut records[..5] {
        record["timestamp"] = json!("2025-06-01T00:00:00Z");
    }
    let report = run_with(
        &[records],
        ExposureOptions {
            last: Some("7d".into()),
            ..Default::default()
        },
    );
    assert_eq!(report.requests.counted, 2);
    assert_eq!(by_line(&report), [(6, (Some(4), 2, Some(8)))].into());
}

#[test]
fn recorded_edits_shrink_context_from_then_on() {
    let call = json!([{"type":"toolCall", "id":"t", "name":"bash", "arguments":{"command":"x"}},
        {"type":"thinking", "thinking":"private"}]);
    let edit = |ops: Value| json!({"customType":"shake-delta-v1", "data":{"ops":ops}});
    let mut result = result("x", "r1", "t", "bash", "a long result");
    result["message"]["content"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"image","data":"blob:private"}));
    let report = run(chain(vec![
        user("u", None, "0123456789"),
        answer("r1", "u", call),
        result,
        request("r2", "x"),
        entry(
            "e1",
            None,
            "custom",
            edit(json!([
                {"kind":"toolExchange", "entryId":"x", "assistantId":"r1", "toolCallId":"t",
                    "toolName":"bash", "level":"collapse", "replacement":"[shaken — recover: artifact://1 (region 2)]"},
                {"kind":"thinking", "entryId":"r1"},
                {"kind":"prose", "entryId":"u", "blockIndex":-1, "start":2, "end":8,
                    "replacement":"-"},
                {"kind":"future", "entryId":"u"}
            ])),
        ),
        request("r3", "e1"),
        request("r4", "r3"),
    ]));
    let find = |line, category| {
        let e = report
            .elements
            .iter()
            .find(|e| e.line == line && e.source.category == category)
            .unwrap();
        (e.initial_bytes, e.appearances, e.byte_requests)
    };
    assert_eq!(find(2, "user"), (Some(10), 4, Some(10 + 10 + 5 + 5)));
    // "bash" + {"command":"x"} becomes "bash" + {}.
    assert_eq!(find(3, "toolCalls"), (Some(19), 3, Some(19 + 6 + 6)));
    let notice = "[collapsed 1 tool call (bash) — recover: artifact://1]".len() as u128;
    assert_eq!(find(4, "toolResult"), (Some(13), 3, Some(13 + 2 * notice)));
    assert_eq!(find(4, "images"), (None, 1, None));
    assert_eq!(find(3, "reasoning"), (None, 1, None));
    assert_eq!(report.diagnostics.unsupported_edits, 1);
}

#[test]
fn rewind_skips_its_parent_summary_but_not_other_branches() {
    let report = run(vec![
        entry("s", None, "branch_summary", json!({"summary":"abc"})),
        entry(
            "n",
            Some("s"),
            "custom_message",
            json!({"customType":"rewind-report","content":"rewind"}),
        ),
        request("r", "n"),
        request("other", "s"),
    ]);
    assert_eq!(report.total_byte_requests, 9);
}

#[test]
fn clipped_missing_and_empty_text_are_distinct() {
    let clipped = "xyz\n\n[Session persistence truncated large content]";
    let report = run(chain(vec![
        user("u", None, "a"),
        answer("a", "u", json!([{"type":"text","text":clipped}])),
        answer("b", "a", json!([{"type":"text"}])),
        answer("c", "b", json!([{"type":"text","text":""}])),
        entry(
            "d",
            None,
            "message",
            json!({"message":{"role":"bashExecution","command":clipped,"output":"","images":[{}]}}),
        ),
        entry(
            "f",
            None,
            "message",
            json!({"message":{"role":"fileMention","files":[{"content":clipped,"image":{}}]}}),
        ),
        entry(
            "s",
            None,
            "compaction",
            json!({"firstKeptEntryId":"u","summary":clipped,
            "preserveData":{"openaiRemoteCompaction":{"provider":"","replacementHistory":[]}}}),
        ),
        request("q", "s"),
    ]));
    assert_eq!(report.diagnostics.partial_elements, 4);
    assert_eq!(
        report
            .elements
            .iter()
            .filter(|e| e.source.category == "images")
            .count(),
        2
    );
    assert_eq!(by_line(&report)[&4], (None, 2, None));
    assert_eq!(by_line(&report)[&5], (Some(0), 1, Some(0)));
}

#[test]
fn unknown_sizes_stay_unknown() {
    let blocks = |content: Value| json!({"message":{"role":"user", "content":content}});
    let clipped = "kept\n\n[Session persistence truncated large content]";
    let mut pruned = result("p", "x", "t", "bash", "notice");
    pruned["message"]["prunedAt"] = json!(1);
    let mut missing = result("n", "p", "t2", "grep", "");
    missing["message"]
        .as_object_mut()
        .unwrap()
        .remove("content");
    let report = run(chain(vec![
        entry(
            "i",
            None,
            "message",
            blocks(json!([{"type":"image", "data":"blob:sha256:private"}])),
        ),
        user("x", None, clipped),
        pruned,
        missing,
        request("r1", "n"),
    ]));
    let rows = by_line(&report);
    assert_eq!(rows[&2], (None, 1, None));
    assert_eq!(rows[&5], (None, 1, None));
    let partial: Vec<_> = report
        .elements
        .iter()
        .filter(|e| e.partial)
        .map(|e| e.line)
        .collect();
    assert_eq!(partial, [3, 4]);
    let grep = report
        .by_source
        .iter()
        .find(|row| row.source.tool == Some("grep"))
        .unwrap();
    assert_eq!((grep.unmeasured, grep.byte_requests), (1, None));
    let text = format_exposure(&report);
    assert!(text.contains("≥ 51 B"));
    assert!(text.contains("unknown"));
}

#[test]
fn unconfirmed_requests_and_failed_turns_are_left_out() {
    let mut failed = answer(
        "bad",
        "u",
        json!([{"type":"text", "text":"partial"},
            {"type":"toolCall", "id":"t", "name":"bash", "arguments":{}}]),
    );
    failed["message"]["stopReason"] = json!("error");
    failed["message"]["usage"] = json!({"input":0, "cacheRead":0, "cacheWrite":0});
    let mut aborted = answer("cut", "u", json!([{"type":"text", "text":"cut"}]));
    // Usage arrived, so the provider did receive this one.
    aborted["message"]["stopReason"] = json!("aborted");
    let mut silent = request("silent", "u");
    silent["message"].as_object_mut().unwrap().remove("usage");
    let report = run(chain(vec![
        user("u", None, "u"),
        failed,
        result("x", "bad", "t", "bash", "placeholder"),
        aborted,
        silent,
        request("ok", "silent"),
    ]));
    assert_eq!(report.requests.counted, 2);
    assert_eq!(report.requests.unconfirmed, 2);
    assert_eq!(by_line(&report), [(2, (Some(1), 2, Some(2)))].into());
}

#[test]
fn a_provider_bound_compaction_is_followed_only_by_its_provider() {
    let native = |id: &str, provider: &str, api: &str| {
        let mut record = request(id, "s");
        record["message"]["provider"] = json!(provider);
        record["message"]["api"] = json!(api);
        record
    };
    let report = run(chain(vec![
        user("a", None, "old"),
        user("b", None, "inside"),
        user("c", None, "after"),
        entry(
            "s",
            None,
            "compaction",
            json!({"summary":"placeholder", "firstKeptEntryId":"b",
                "providerReplayThroughEntryId":"b", "preserveData":{"openaiRemoteCompaction":{
                    "provider":"openai", "replacementHistory":[
                        {"role":"user", "content":[{"type":"input_text", "text":"kept"}]},
                        {"type":"compaction", "encrypted_content":"private"}]}}}),
        ),
        native("r1", "openai", "openai-responses"),
        native("r2", "openai", "openai-completions"),
        native("r3", "anthropic", "anthropic-messages"),
    ]));
    assert_eq!(report.requests.counted, 1);
    assert_eq!(report.requests.unreadable_compaction, 2);
    assert_eq!(
        by_line(&report),
        [(4, (Some(5), 1, Some(5))), (5, (Some(4), 1, Some(4)))].into()
    );
    assert!(report.elements.iter().any(|e| e.line == 5 && e.partial));
}

#[test]
fn agreement_reports_how_steadily_estimates_follow_reported_tokens() {
    let journal = |steady: usize| {
        let mut records = vec![user("u", None, &"x".repeat(400))];
        for n in 0..=steady {
            let mut record = request(&format!("r{n}"), "u");
            // The last request reports twice the tokens for the same content.
            let tokens = if n == steady { 200 } else { 100 };
            record["message"]["contextSnapshot"] =
                json!({"promptTokens":tokens + 50, "nonMessageTokens":50});
            records.push(record);
        }
        chain(records)
    };
    assert!(run(journal(18)).agreement.is_none());
    let report = run(journal(19));
    let check = report.agreement.as_ref().unwrap();
    assert_eq!((check.requests, check.within_tolerance), (20, 19));
    assert!(format_exposure(&report).contains("95.0% of 20 requests are within 20%"));

    let mut records = vec![user("zero", None, "")];
    for n in 0..20 {
        if n == 1 {
            records.push(user("u", None, "abcdefghijkl"));
        }
        let mut r = request(&format!("r{n}"), "zero");
        let tokens = match n {
            18 => 150,
            19 => 100,
            _ => 120,
        };
        r["message"]["contextSnapshot"] = json!({"promptTokens":tokens,"nonMessageTokens":0});
        records.push(r);
    }
    let report = run(chain(records));
    assert!(
        format_exposure(&report)
            .lines()
            .any(|s| s.contains("User messages") && s.contains("19.5"))
    );
    let check = report.agreement.unwrap();
    assert_eq!((check.requests, check.within_tolerance), (20, 19));
}

#[test]
fn early_journals_and_missing_parents() {
    // Without links the file is one chain.
    let plain = |role: &str, text: &str| {
        json!({"type":"message", "timestamp":TIME, "message":{"role":role, "content":
            [{"type":"text", "text":text}], "usage":{"input":9, "cacheRead":0, "cacheWrite":0}}})
    };
    let report = run(vec![
        plain("user", "one"),
        plain("assistant", "two"),
        plain("assistant", "three"),
    ]);
    assert_eq!(
        by_line(&report),
        [(2, (Some(3), 2, Some(6))), (3, (Some(3), 1, Some(3)))].into()
    );
    let report = run(vec![user("a", None, "a"), request("r", "lost")]);
    assert_eq!(report.diagnostics.broken_parents, 1);
    assert!(report.elements.is_empty());
}

#[test]
fn reports_stay_private_and_repeatable() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("private-name.jsonl");
    let call = json!([{"type":"text", "text":"private answer"}, {"type":"toolCall", "id":"private",
        "name":"private_tool", "arguments":{"path":"/private"}}]);
    let records = chain(vec![
        user("private-u", None, "private question"),
        answer("private-r", "u", call),
        result(
            "private-x",
            "r",
            "private",
            "private_tool",
            "private output",
        ),
        request("private-q", "x"),
    ]);
    let mut text = json!({"type":"session", "id":"private-id"}).to_string();
    for record in records {
        text += &format!("\n{record}");
    }
    fs::write(&path, &text).unwrap();
    let options = |show_sources| ExposureOptions {
        sessions: Some(path.clone()),
        show_sources,
        ..Default::default()
    };
    let report = exposure(&options(false)).unwrap();
    let outputs = [format_exposure(&report), json!(report).to_string()];
    assert!(outputs.iter().all(|output| !output.contains("private")));
    assert!(outputs[0].contains("Estimated from saved history"));
    assert_eq!(
        outputs[1],
        json!(exposure(&options(false)).unwrap()).to_string()
    );
    assert!(format_exposure(&exposure(&options(true)).unwrap()).contains("private-name.jsonl"));
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
}

/// Rebuild the context of every request from its ancestors, one at a time.
fn reference(records: &[Value]) -> BTreeMap<usize, (u64, u128)> {
    let find = |id: &Value| records.iter().position(|r| r["id"] == *id);
    let mut out: BTreeMap<usize, (u64, u128)> = BTreeMap::new();
    for record in records {
        if record["message"]["role"] != "assistant" {
            continue;
        }
        let mut path = Vec::new();
        let mut next = find(&record["parentId"]);
        while let Some(index) = next {
            path.insert(0, index);
            next = find(&records[index]["parentId"]);
        }
        let kind = |index: usize| records[index]["type"].as_str().unwrap();
        let boundary = path
            .iter()
            .rposition(|i| matches!(kind(*i), "compaction" | "reset_boundary"));
        let mut visible = match boundary {
            None => path.clone(),
            Some(at) => {
                let mut kept = Vec::new();
                if kind(path[at]) == "compaction" {
                    let first = find(&records[path[at]]["firstKeptEntryId"]);
                    if let Some(start) = path[..at].iter().position(|i| Some(*i) == first) {
                        kept.extend(&path[start..at]);
                        kept.retain(|i| kind(*i) != "compaction");
                    }
                    kept.push(path[at]);
                }
                kept.extend(&path[at + 1..]);
                kept
            }
        };
        visible.retain(|i| {
            matches!(
                records[*i]["message"]["role"].as_str(),
                Some("user" | "toolResult")
            ) || matches!(kind(*i), "compaction" | "custom_message")
        });
        for index in visible {
            let text = match kind(index) {
                "compaction" => &records[index]["summary"],
                "custom_message" => &records[index]["content"],
                _ if records[index]["message"]["role"] == "toolResult" => {
                    &records[index]["message"]["content"][0]["text"]
                }
                _ => &records[index]["message"]["content"],
            };
            let mut size = Some(text.as_str().unwrap().len() as u128);
            for edit in path.iter().filter(|i| kind(**i) == "custom") {
                let op = &records[*edit]["data"]["ops"][0];
                if op["entryId"] == records[index]["id"] {
                    size = match op["kind"].as_str().unwrap() {
                        "suppressNote" if kind(index) == "custom_message" => None,
                        "prune" if records[index]["message"]["role"] == "toolResult" => {
                            Some(op["notice"].as_str().unwrap().len() as u128)
                        }
                        _ => size,
                    };
                }
            }
            if let Some(size) = size {
                let row = out.entry(index + 2).or_default();
                *row = (row.0 + 1, row.1 + size);
            }
        }
    }
    out
}

#[test]
fn one_pass_replay_matches_the_reference_on_random_trees() {
    let mut state = 7_u64;
    let mut random = |limit: usize| {
        // A fixed linear congruential sequence keeps failures repeatable.
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (state >> 33) as usize % limit
    };
    for _ in 0..300 {
        let mut records = vec![user("n0", None, "root")];
        for n in 1..40 {
            // Mostly extend the newest entry, sometimes branch from an earlier one.
            let parent = if random(5) == 0 { random(n) } else { n - 1 };
            let (id, parent) = (format!("n{n}"), format!("n{parent}"));
            let target = format!("n{}", random(n));
            records.push(match random(12) {
                0..=3 => user(&id, Some(&parent), &"x".repeat(random(30))),
                9 => result(&id,&parent,"t","read","abc"),
                10 => entry(&id,Some(&parent),"custom_message",json!({"customType":"interrupted-thinking","content":"note"})),
                4..=6 => request(&id, &parent),
                7 => entry(
                    &id,
                    Some(&parent),
                    "compaction",
                    json!({"summary":"x".repeat(random(9)), "firstKeptEntryId":target}),
                ),
                8 => entry(&id, Some(&parent), "reset_boundary", json!({})),
                _ => {
                    let kind = ["prune", "suppressNote"][random(2)];
                    let op = json!({"kind":kind, "entryId":target, "toolCallId":"t", "notice":"x".repeat(random(9))});
                    let data = json!({"customType":"shake-delta-v1", "data":{"ops":[op]}});
                    entry(&id, Some(&parent), "custom", data)
                }
            });
        }
        let expected = reference(&records);
        let actual: BTreeMap<_, _> = by_line(&run(records.clone()))
            .into_iter()
            .map(|(line, (_, appearances, bytes))| (line, (appearances, bytes.unwrap())))
            .collect();
        assert_eq!(actual, expected, "{records:#?}");
    }
}
