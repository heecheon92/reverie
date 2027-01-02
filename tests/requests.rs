//! Request statistics against invented records with expected values worked out by hand.
use reverie::{GroupBy, ReflectOptions, Report, format_report, reflect};
use serde_json::{Value, json};
use std::fs;

const NOW: &str = "2026-03-29T00:00:00Z";
const NOW_MS: i64 = 1_774_742_400_000;

fn run(files: &[&[Value]], options: ReflectOptions) -> Report {
    let root = tempfile::tempdir().unwrap();
    for (index, records) in files.iter().enumerate() {
        let mut lines = vec![json!({"type":"session", "id":"s", "version":3}).to_string()];
        lines.extend(records.iter().map(Value::to_string));
        fs::write(
            root.path().join(format!("{index}.jsonl")),
            lines.join("\n") + "\n",
        )
        .unwrap();
    }
    reflect(&ReflectOptions {
        sessions: Some(root.path().into()),
        now_ms: Some(NOW_MS),
        ..options
    })
    .unwrap()
}

fn usage(input: u64, read: u64, write: u64, cost: f64) -> Value {
    json!({"input":input, "output":7, "cacheRead":read, "cacheWrite":write, "cost":{"total":cost}})
}

fn main_request(time: &str, model: &str, usage: Value) -> Value {
    json!({"type":"message", "timestamp":time, "message":{
        "role":"assistant", "content":[], "provider":"example", "model":model, "usage":usage}})
}

fn side_request(purpose: &str, usage: Value) -> Value {
    json!({"type":"model_usage", "timestamp":NOW, "purpose":purpose,
        "provider":"example", "model":"small", "usage":usage})
}

#[test]
fn percentiles_use_measured_main_requests_only() {
    // Contexts 10, 20 .. 200 in reverse order, spread over the three counters.
    let mut records: Vec<_> = (1..=20)
        .rev()
        .map(|n| main_request(NOW, "large", usage(n, 6 * n, 3 * n, 0.5)))
        .collect();
    // A call that failed before usage arrived, and one missing a counter.
    records.push(main_request(NOW, "large", usage(0, 0, 0, 0.0)));
    records.push(main_request(
        NOW,
        "large",
        json!({"input":9999, "cacheRead":9999}),
    ));
    // Side requests must not move the main percentiles.
    records.push(side_request("compaction:remote", usage(5000, 0, 0, 2.0)));
    records.push(side_request("compaction:handoff", usage(7000, 0, 0, 1.0)));
    records.push(side_request("private-project", usage(0, 0, 0, 0.0)));
    // None of these is a model request.
    records.push(json!({"type":"compaction", "id":"c", "timestamp":NOW, "tokensBefore":9000}));
    records.push(json!({"type":"custom", "timestamp":NOW, "usage":usage(8000, 0, 0, 9.0)}));
    records.push(json!({"type":"message", "timestamp":NOW, "message":{
        "role":"bashExecution", "command":"private", "usage":usage(8000, 0, 0, 9.0)}}));

    let report = run(
        &[&records],
        ReflectOptions {
            context_threshold: Some(180),
            ..Default::default()
        },
    );
    let requests = json!(report.requests);
    assert_eq!(
        requests["main"],
        json!({"requests":22, "measured":20, "context":{
            "sum":2100, "p50":100, "p90":180, "p95":190, "max":200, "overThreshold":2},
            "recordedCost":{"sum":10.0, "reported":21}})
    );
    assert_eq!(requests["side"]["requests"], 3);
    assert_eq!(requests["side"]["measured"], 2);
    assert_eq!(requests["sideByPurpose"]["compaction"]["requests"], 2);
    assert_eq!(
        requests["sideByPurpose"]["compaction"]["context"]["p50"],
        5000
    );
    assert_eq!(requests["sideByPurpose"]["other"]["context"], Value::Null);
    assert_eq!(requests["compactions"], 1);

    let text = format_report(&report);
    assert!(text.contains("P50 100 · P90 180 · P95 190 · Max 200 (measured 20/22)"));
    assert!(text.contains("Above 180 tokens  2 (10.0%) of measured"));
    assert!(text.contains("Main cost     $10.00 (partial, 21/22)"));
    for output in [text, json!(report).to_string()] {
        assert!(!output.contains("private"));
        assert!(!output.contains("example/"));
    }
}

#[test]
fn threshold_share_is_absent_unless_requested() {
    let records = [main_request(NOW, "large", usage(1_000_000, 0, 0, 1.0))];
    let report = run(&[&records], ReflectOptions::default());
    let requests = json!(report.requests);
    assert!(requests.get("contextThreshold").is_none());
    assert!(requests["main"]["context"].get("overThreshold").is_none());
    assert!(!format_report(&report).contains("Above"));
}

#[test]
fn weeks_count_back_from_the_end_and_clip_to_the_window() {
    let records = [
        main_request(NOW, "large", usage(1, 0, 0, 1.0)),
        main_request("2026-03-22T00:00:00Z", "large", usage(2, 0, 0, 1.0)),
        main_request("2026-03-21T23:59:59.999Z", "large", usage(3, 0, 0, 1.0)),
        main_request("2026-03-19T00:00:00Z", "large", usage(4, 0, 0, 1.0)),
        json!({"type":"compaction", "id":"c", "timestamp":"2026-03-20T00:00:00Z"}),
    ];
    let options = || ReflectOptions {
        last: Some("10d".into()),
        group_by: vec![GroupBy::Week],
        ..Default::default()
    };
    let groups = json!(run(&[&records], options()).groups);
    assert_eq!(groups["ungrouped"], 0);
    let rows = groups["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0]["week"],
        json!({"from":"2026-03-19T00:00:00.000Z", "to":"2026-03-22T00:00:00.000Z"})
    );
    assert_eq!(rows[0]["main"]["context"]["sum"], 7);
    assert_eq!(rows[0]["compactions"], 1);
    assert_eq!(
        rows[1]["week"],
        json!({"from":"2026-03-22T00:00:00.000Z", "to":"2026-03-29T00:00:00.000Z"})
    );
    assert_eq!(rows[1]["main"]["context"]["sum"], 3);

    // The oldest instant of a seven-day window must not open a second week.
    let week = run(
        &[&records],
        ReflectOptions {
            last: Some("7d".into()),
            ..options()
        },
    );
    assert_eq!(week.groups.unwrap().rows.len(), 1);

    // Without a window, undated and future records stay in the totals only.
    let mut undated = main_request(NOW, "large", usage(5, 0, 0, 1.0));
    undated.as_object_mut().unwrap().remove("timestamp");
    let stray = [
        records[0].clone(),
        undated,
        main_request("2026-03-30T00:00:00Z", "large", usage(6, 0, 0, 1.0)),
    ];
    let report = run(
        &[&stray],
        ReflectOptions {
            last: None,
            ..options()
        },
    );
    assert_eq!(report.requests.main.requests, 3);
    let groups = report.groups.unwrap();
    assert_eq!((groups.rows.len(), groups.ungrouped), (1, 2));
}

#[test]
fn week_and_model_together_separate_a_change_in_model_mix() {
    // Each model costs the same in both weeks. Only the mix changes.
    let old = "2026-03-18T00:00:00Z";
    let records = [
        main_request(old, "large", usage(10, 0, 0, 4.0)),
        main_request(old, "large", usage(10, 0, 0, 4.0)),
        main_request(old, "small", usage(10, 0, 0, 1.0)),
        main_request(NOW, "large", usage(10, 0, 0, 4.0)),
        main_request(NOW, "small", usage(10, 0, 0, 1.0)),
        main_request(NOW, "small", usage(10, 0, 0, 1.0)),
        json!({"type":"compaction", "id":"c", "timestamp":NOW}),
    ];
    let costs = |group_by| {
        let report = run(
            &[&records],
            ReflectOptions {
                group_by,
                ..Default::default()
            },
        );
        let groups = report.groups.unwrap();
        groups
            .rows
            .into_iter()
            .map(|r| {
                let per_request = r.main.recorded_cost.sum.unwrap() / r.main.requests as f64;
                (r.model, per_request, r.compactions)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(costs(vec![GroupBy::Week]), [(None, 3.0, 0), (None, 2.0, 1)]);
    let large = || Some("example/large".to_owned());
    let small = || Some("example/small".to_owned());
    assert_eq!(
        costs(vec![GroupBy::Week, GroupBy::Model]),
        [
            (large(), 4.0, 0),
            (small(), 1.0, 0),
            (small(), 1.0, 1),
            (large(), 4.0, 0),
        ]
    );
}

#[test]
fn compactions_belong_to_the_model_whose_conversation_they_shortened() {
    let compaction = |id| json!({"type":"compaction", "id":id, "timestamp":NOW});
    let first = [
        compaction("before any request"),
        // Outside the window, but still the conversation the next one shortened.
        main_request("2026-02-01T00:00:00Z", "large", usage(900, 0, 0, 1.0)),
        // The model that wrote the summary and a failed call do not own it.
        side_request("compaction:remote", usage(900, 0, 0, 1.0)),
        main_request(NOW, "failed", usage(0, 0, 0, 0.0)),
        compaction("large"),
        main_request(NOW, "other", usage(10, 0, 0, 1.0)),
        compaction("other"),
    ];
    let report = run(
        &[&first],
        ReflectOptions {
            last: Some("7d".into()),
            group_by: vec![GroupBy::Model],
            ..Default::default()
        },
    );
    assert_eq!(report.requests.compactions, 3);
    let mut rows: Vec<_> = report
        .groups
        .unwrap()
        .rows
        .into_iter()
        .map(|row| (row.model.unwrap(), row.compactions))
        .collect();
    rows.sort();
    assert_eq!(
        rows,
        [
            ("example/failed".to_owned(), 0),
            ("example/large".to_owned(), 1),
            ("example/other".to_owned(), 1),
            ("example/small".to_owned(), 0),
            ("unknown".to_owned(), 1),
        ]
    );
}

#[test]
fn compactions_survive_without_message_activity_and_count_once_across_copies() {
    let event = json!({"type":"compaction", "id":"c", "timestamp":NOW});
    let earlier = [
        main_request("2026-02-01T00:00:00Z", "m", usage(1, 0, 0, 1.0)),
        event.clone(),
    ];
    let later = [event, side_request("title", usage(1, 0, 0, 1.0))];
    for exclude in [vec![], vec!["0.jsonl".into()], vec!["1.jsonl".into()]] {
        let r = run(
            &[&earlier, &later],
            ReflectOptions {
                exclude,
                last: Some("7d".into()),
                group_by: vec![GroupBy::Session],
                show_sources: true,
                ..Default::default()
            },
        );
        assert_eq!(r.requests.compactions, 1);
        assert!(format_report(&r).contains("Compactions 1"));
        let rows = r.groups.unwrap().rows;
        let row = rows.iter().find(|row| row.compactions == 1).unwrap();
        assert_eq!(row.session.as_deref(), Some("S1"));
        assert!(r.sources.unwrap().contains_key("S1"));
        assert_eq!(r.summary.sessions, r.requests.side.requests);
    }
}

#[test]
fn large_finite_costs_stay_usable_and_overflow_does_not_restart_the_sum() {
    let huge = side_request("title", usage(1, 0, 0, 1e308));
    let small = side_request("title", usage(1, 0, 0, 1.0));
    let single = run(&[std::slice::from_ref(&huge)], Default::default());
    assert_eq!(json!(single.requests.side.recorded_cost)["sum"], 1e308);
    assert!(format_report(&single).contains("Side cost     $"));
    let overflow = run(&[&[huge.clone(), huge, small]], Default::default());
    assert_eq!(overflow.requests.side.recorded_cost.sum, None);
    assert_eq!(overflow.requests.side.recorded_cost.reported, 3);
    assert!(format_report(&overflow).contains("Side cost     unavailable"));
}

#[test]
fn forked_history_and_session_rows_count_each_request_once() {
    let mut shared = main_request(NOW, "large", usage(10, 0, 0, 1.0));
    shared["id"] = json!("a");
    let compaction = json!({"type":"compaction", "id":"c", "timestamp":NOW});
    let report = run(
        &[
            &[shared.clone(), compaction.clone()],
            &[
                shared,
                compaction,
                main_request(NOW, "large", usage(30, 0, 0, 1.0)),
                main_request(NOW, "large", usage(40, 0, 0, 1.0)),
            ],
        ],
        ReflectOptions {
            group_by: vec![GroupBy::Session],
            ..Default::default()
        },
    );
    assert_eq!(report.requests.main.requests, 3);
    assert_eq!(report.requests.compactions, 1);
    let rows = json!(report.groups.unwrap().rows);
    assert_eq!(rows[0]["session"], "S2");
    assert_eq!(rows[0]["main"]["context"]["sum"], 70);
    assert_eq!(rows[0]["compactions"], 0);
    assert_eq!(rows[1]["session"], "S1");
    assert_eq!(rows[1]["compactions"], 1);
}

#[test]
fn recorded_model_names_cannot_inject_terminal_controls() {
    let mut unnamed = main_request(NOW, "x", usage(10, 0, 0, 1.0));
    unnamed["message"].as_object_mut().unwrap().remove("model");
    let records = [
        main_request(NOW, "odd\u{1b}[31m\u{202e}", usage(10, 0, 0, 1.0)),
        unnamed,
    ];
    let text = format_report(&run(
        &[&records],
        ReflectOptions {
            group_by: vec![GroupBy::Model],
            ..Default::default()
        },
    ));
    assert!(text.contains(r"example/odd\u001b[31m\u202e"));
    assert!(text.contains("  unknown"));
    assert!(!text.contains(['\u{1b}', '\u{202e}']));
}
