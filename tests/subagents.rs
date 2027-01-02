//! Subagent totals against invented session trees with expected values worked out by hand.
use reverie::{CostMeasure, GroupBy, ReflectOptions, Report, format_report, reflect};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    time::{Duration, UNIX_EPOCH},
};

const NOW_MS: i64 = 1_774_742_400_000; // 2026-03-29T00:00:00Z
const RECENT: &str = "2026-03-28T00:00:00Z";
const OLD: &str = "2026-02-01T00:00:00Z";

fn request(id: &str, time: &str, model: &str, context: u64, cost: f64) -> Value {
    json!({"type":"message", "id":id, "timestamp":time, "message":{
        "role":"assistant", "content":[], "provider":"example", "model":model,
        "usage":{"input":context, "output":1, "cacheRead":0, "cacheWrite":0,
            "cost":{"total":cost}}}})
}

fn side(id: &str, cost: f64) -> Value {
    json!({"type":"model_usage", "id":id, "timestamp":RECENT, "purpose":"title",
        "usage":{"input":5, "output":1, "cacheRead":0, "cacheWrite":0, "cost":{"total":cost}}})
}

fn write(root: &Path, name: &str, records: &[Value]) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut text = json!({"type":"session", "id":"s", "version":3}).to_string() + "\n";
    for record in records {
        text += &(record.to_string() + "\n");
    }
    fs::write(path, text).unwrap();
}

/// S1 has two nested subagents. S2 is outside a recent window but its subagent is not.
fn tree() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let shared = request("m1", RECENT, "big", 100, 1.0);
    write(root, "a.jsonl", &[shared.clone(), side("m2", 0.25)]);
    // This one starts with a copy of its parent's history.
    let own = request("c1", RECENT, "small", 10, 2.0);
    write(
        root,
        "a/Scout.jsonl",
        &[shared, own.clone(), side("c2", 0.5)],
    );
    write(
        root,
        "a/Scout/Helper.jsonl",
        &[own, request("n1", RECENT, "big", 30, 4.0)],
    );
    write(root, "b.jsonl", &[request("m3", OLD, "big", 100, 8.0)]);
    write(
        root,
        "b/Late.jsonl",
        &[request("l1", RECENT, "small", 20, 16.0)],
    );
    // None of these are subagent transcripts that can be counted.
    let stray = [request("x1", RECENT, "big", 999, 999.0)];
    write(root, "a/changes.jsonl", &stray);
    write(root, "a/__advisor.jsonl", &stray);
    write(root, "a/Scout.jsonl.bak.jsonl", &stray);
    write(root, "a/artifacts/Stray.jsonl", &stray);
    fs::write(root.join("a/Packed.jsonl.gz"), "not read").unwrap();
    // The plain file is the live copy of this one.
    fs::write(root.join("a/Scout.jsonl.gz"), "not read").unwrap();
    dir
}

fn run(root: &Path, options: ReflectOptions) -> Report {
    reflect(&ReflectOptions {
        sessions: Some(root.into()),
        now_ms: Some(NOW_MS),
        ..options
    })
    .unwrap()
}

fn dollars(cost: &CostMeasure) -> (f64, usize) {
    (cost.sum.unwrap_or(0.0), cost.reported)
}

#[test]
fn archived_parents_and_change_journals_do_not_promote_their_children() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "live.jsonl", &[side("live", 1.0)]);
    write(root, "archived/Worker.jsonl", &[side("child", 2.0)]);
    write(root, "live/changes/Stray.jsonl", &[side("stray", 4.0)]);
    fs::write(root.join("archived.jsonl.gz"), "not read").unwrap();
    fs::write(root.join("live/changes.jsonl.gz"), "not read").unwrap();
    let r = run(root, Default::default());
    assert_eq!(r.scan.files, 1);
    assert_eq!(dollars(&r.requests.side.recorded_cost), (1.0, 1));
    assert!(r.subagent_scan.is_none());
}

#[test]
fn totals_round_after_combining_main_and_subagent_costs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "a.jsonl", &[side("m", 0.0024996)]);
    write(root, "a/Helper.jsonl", &[side("c", 0.0024996)]);
    let r = run(
        root,
        ReflectOptions {
            group_by: vec![GroupBy::Session],
            ..Default::default()
        },
    );
    let data = json!(r);
    assert_eq!(data["requests"]["totalCost"]["sum"], 0.004999);
    assert_eq!(data["groups"]["rows"][0]["totalCost"]["sum"], 0.004999);
    assert!(format_report(&r).contains("Total cost      $0.00"));
}

#[test]
fn nested_subagents_count_once_and_leave_main_numbers_alone() {
    let tree = tree();
    let week = || ReflectOptions {
        last: Some("7d".into()),
        ..Default::default()
    };
    let report = run(tree.path(), week());
    let r = &report.requests;
    assert_eq!((r.main.requests, r.side.requests), (1, 1));
    assert_eq!(report.summary.assistant_messages, 1);

    let agents = r.subagents.as_ref().unwrap();
    assert_eq!(agents.sessions, 3);
    assert_eq!(agents.conversation.requests, 3);
    let context = agents.conversation.context.as_ref().unwrap();
    assert_eq!((context.p50, context.max, context.sum), (20, 30, 60));
    assert_eq!(dollars(&agents.conversation.recorded_cost), (22.0, 3));
    assert_eq!(dollars(&agents.side.recorded_cost), (0.5, 1));
    assert_eq!(dollars(r.total_cost.as_ref().unwrap()), (23.75, 6));

    let scan = report.subagent_scan.as_ref().unwrap();
    assert_eq!((scan.files, scan.copied_entries_skipped), (3, 2));
    assert_eq!((scan.advisor_files, scan.compressed_files), (1, 1));

    let text = format_report(&report);
    assert!(text.contains("Subagents 3 · Requests 3 · Side 1"));
    assert!(text.contains("Total cost      $23.75 · main, side and subagents"));
    assert!(text.contains("1 compressed subagent files not read"));
    for output in [text, serde_json::to_string(&report).unwrap()] {
        for private in ["Scout", "Helper", "Late", "example"] {
            assert!(!output.contains(private), "{private}");
        }
    }

    // Subagents follow their session out of the selection.
    let kept = run(
        tree.path(),
        ReflectOptions {
            exclude: vec!["a.jsonl".into()],
            ..week()
        },
    );
    assert_eq!(kept.requests.subagents.unwrap().sessions, 1);
    assert_eq!(dollars(&kept.requests.total_cost.unwrap()), (16.0, 1));
}

#[test]
fn groups_place_subagents_by_top_session_and_own_model() {
    let tree = tree();
    let rows = |by| {
        let options = ReflectOptions {
            last: Some("7d".into()),
            group_by: vec![by],
            show_sources: true,
            ..Default::default()
        };
        let report = run(tree.path(), options);
        // A session with nothing but subagent activity can still be looked up.
        assert_eq!(report.sources.as_ref().unwrap()["S2"], "b.jsonl");
        format_report(&report);
        let groups = report.groups.unwrap().rows.into_iter();
        groups
            .map(|row| {
                let agents = row.subagents.unwrap();
                (
                    row.session.or(row.model).unwrap(),
                    row.main.requests,
                    agents.sessions,
                    agents.conversation.requests,
                    row.total_cost.unwrap().sum.unwrap(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        rows(GroupBy::Session),
        [
            ("S1".to_string(), 1, 2, 2, 7.75),
            ("S2".to_string(), 0, 1, 1, 16.0)
        ]
    );
    assert_eq!(
        rows(GroupBy::Model),
        [
            ("example/big".to_string(), 1, 1, 1, 5.0),
            // Side requests in the tree name no model.
            ("unknown".to_string(), 0, 1, 0, 0.75),
            ("example/small".to_string(), 0, 2, 2, 18.0),
        ]
    );
}

#[test]
fn files_untouched_since_before_the_window_are_not_opened() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "a.jsonl",
        &[request("m1", RECENT, "big", 100, 1.0)],
    );
    // Its parent file is older still, and must not hide a newer nested one.
    write(
        dir.path(),
        "a/Old.jsonl",
        &[request("c1", OLD, "big", 10, 2.0)],
    );
    write(
        dir.path(),
        "a/Old/New.jsonl",
        &[request("n1", RECENT, "big", 10, 4.0)],
    );
    let before = UNIX_EPOCH + Duration::from_millis(NOW_MS as u64 - 30 * 86_400_000);
    fs::File::options()
        .write(true)
        .open(dir.path().join("a/Old.jsonl"))
        .unwrap()
        .set_modified(before)
        .unwrap();

    let total = |last: Option<&str>| {
        let report = run(
            dir.path(),
            ReflectOptions {
                last: last.map(Into::into),
                ..Default::default()
            },
        );
        let scan = report.subagent_scan.unwrap();
        let cost = report.requests.total_cost.unwrap().sum.unwrap();
        (scan.files, scan.unmodified, cost)
    };
    assert_eq!(total(Some("7d")), (2, 1, 5.0));
    assert_eq!(total(None), (2, 0, 7.0));
}

/// A request that calls tools in order, each with its arguments.
fn calling(id: &str, time: &str, context: u64, calls: &[(&str, Value)]) -> Value {
    let mut record = request(id, time, "big", context, 1.0);
    record["message"]["content"] = calls
        .iter()
        .enumerate()
        .map(|(i, (name, arguments))| {
            json!({"type":"toolCall", "id":format!("{id}-{i}"), "name":name,
                "arguments":arguments})
        })
        .collect();
    record
}

fn read() -> (&'static str, Value) {
    ("read", json!({"path":"private/plan.md"}))
}

fn first_edit(report: &Report) -> Value {
    json!(report)["requests"]["subagents"]["firstEdit"].clone()
}

#[test]
fn work_before_the_first_edit_skips_messages_notes_and_scratch_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "a.jsonl", &[request("m", RECENT, "big", 100, 1.0)]);
    let patch = |path: &str| json!({"input":format!("@@:open {path}\n@@:find\n[x]")});
    write(
        root,
        "a/One.jsonl",
        &[
            calling(
                "a1",
                RECENT,
                10,
                &[
                    read(),
                    ("bash", json!({"command":"private"})),
                    ("write", json!({"path":"agent://private", "content":"hi"})),
                    ("write", json!({"path":"/tmp/private.py", "content":"x"})),
                    ("edit", patch("local://private.md")),
                    ("edit", json!({"input":"[/tmp/private.py#A1]\n[src/a.rs]"})),
                ],
            ),
            // The call before the edit counts, the one after it does not.
            calling(
                "a2",
                RECENT,
                700,
                &[
                    ("grep", json!({"pattern":"x"})),
                    ("edit", patch("src/private.rs")),
                    read(),
                ],
            ),
            calling("a3", RECENT, 900, &[read(), ("write", json!({"path":"b"}))]),
        ],
    );
    write(
        root,
        "a/Two.jsonl",
        &[calling(
            "b1",
            RECENT,
            50,
            // One of its files is scratch, the other is not.
            &[(
                "edit",
                json!({"input":"*** Update File: /tmp/private\n*** Update File: src/b.rs"}),
            )],
        )],
    );
    write(
        root,
        "a/Reader.jsonl",
        &[calling("c1", RECENT, 5, &[read()])],
    );
    let report = run(root, Default::default());
    assert_eq!(
        first_edit(&report),
        json!({"started":3, "edited":2,
            "calls":{"measured":2, "p50":0, "p90":7},
            "lookups":{"measured":2, "p50":0, "p90":2},
            "context":{"measured":2, "p50":50, "p90":700}})
    );
    let text = format_report(&report);
    assert!(text.contains("First edit    Made by 2 of 3 that began here"));
    assert!(text.contains("Calls before it     P50 0 · P90 7"));
    assert!(!(text + &json!(report).to_string()).contains("private"));
}

#[test]
fn a_subagent_with_a_head_start_has_no_first_edit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let edit = || ("write", json!({"path":"c"}));
    let mut asked = request("u", RECENT, "big", 0, 0.0);
    asked["message"] = json!({"role":"user", "content":"private"});
    let main = calling("m", RECENT, 100, &[read()]);
    write(root, "a.jsonl", &[asked.clone(), main.clone()]);
    // Two copied the main conversation, one of them before it was answered. The other
    // began before the window.
    write(
        root,
        "a/Asked.jsonl",
        &[asked, calling("s1", RECENT, 10, &[edit()])],
    );
    write(
        root,
        "a/Copy.jsonl",
        &[main, calling("c1", RECENT, 10, &[edit()])],
    );
    write(
        root,
        "a/Early.jsonl",
        &[
            calling("e1", OLD, 10, &[read(), read()]),
            calling("e2", RECENT, 20, &[edit()]),
        ],
    );
    let week = run(
        root,
        ReflectOptions {
            last: Some("7d".into()),
            ..Default::default()
        },
    );
    assert_eq!(week.requests.subagents.as_ref().unwrap().sessions, 3);
    assert_eq!(first_edit(&week), Value::Null);
    let all = first_edit(&run(root, Default::default()));
    assert_eq!(
        (&all["started"], &all["calls"]["p50"]),
        (&json!(1), &json!(2))
    );
}

#[test]
fn a_split_separates_what_began_before_it_from_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let edit = || ("write", json!({"path":"c"}));
    write(root, "a.jsonl", &[request("m", OLD, "big", 100, 1.0)]);
    // It edits after the split and with another model, but worked with the old setup
    // from the start.
    let mut later = calling("o2", RECENT, 20, &[edit()]);
    later["message"]["model"] = json!("small");
    write(
        root,
        "a/Old.jsonl",
        &[calling("o1", OLD, 10, &[read(), read()]), later],
    );
    write(
        root,
        "a/New.jsonl",
        &[calling("n1", RECENT, 30, &[read(), edit()])],
    );
    let report = run(
        root,
        ReflectOptions {
            split_at_ms: Some(NOW_MS - 86_400_000), // RECENT itself
            ..Default::default()
        },
    );
    let groups = json!(report.groups);
    assert_eq!(groups["splitAt"], "2026-03-28T00:00:00.000Z");
    let rows: Vec<_> = groups["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            let agents = &row["subagents"];
            let calls = &agents["firstEdit"]["calls"]["p50"];
            json!([
                row["period"],
                row["main"]["requests"],
                agents["conversation"]["requests"],
                calls
            ])
        })
        .collect();
    assert_eq!(
        rows,
        [json!(["before", 1, 1, 2]), json!(["after", 0, 2, 1])]
    );
    let by_model = run(
        root,
        ReflectOptions {
            group_by: vec![GroupBy::Model],
            ..Default::default()
        },
    );
    let edited = |row: &reverie::Group| {
        let edit = row.subagents.as_ref().unwrap().first_edit.as_ref();
        (row.model.clone().unwrap(), edit.map(|e| e.edited))
    };
    assert_eq!(
        by_model
            .groups
            .unwrap()
            .rows
            .iter()
            .map(edited)
            .collect::<Vec<_>>(),
        [
            ("example/big".into(), Some(2)),
            ("example/small".into(), None)
        ]
    );
    let text = format_report(&report);
    assert!(text.contains("Split at 2026-03-28T00:00:00.000Z"));
    assert!(text.contains("Before the first edit · subagents, by when they began"));
}
