use serde_json::Value;
use std::fs;
use std::process::Command;

const DEMO: &str = "tests/fixtures/demo.jsonl";

fn cli(args: &[&str], expected: i32) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_reverie"))
        .env("OMP_PROFILE", "invalid/no-personal-history")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(expected), "{args:?}");
    let stdout = String::from_utf8(result.stdout).unwrap();
    let stderr = String::from_utf8(result.stderr).unwrap();
    if expected == 2 {
        assert!(stdout.is_empty());
        assert!(stderr.starts_with("reverie: "));
        assert!(!stderr.contains("private"));
        assert_eq!(stderr.lines().count(), 1);
    } else {
        assert!(stderr.is_empty());
    }
    stdout
}

#[test]
fn help_and_reports_keep_source_names_opt_in() {
    let help = cli(&["--help"], 0);
    assert!(help.contains("reverie reflect"));
    assert_eq!(cli(&[], 0), help);
    assert_eq!(cli(&["reflect", "-h"], 0), help);
    let text = cli(&["reflect", "--sessions", DEMO], 0);
    assert!(text.contains("Recurring bash errors"));
    assert!(!text.contains("demo.jsonl"));
    let json = cli(
        &["reflect", "--sessions", DEMO, "--json", "--show-sources"],
        0,
    );
    let report: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(report["sources"]["S1"], "demo.jsonl");
    assert_eq!(report["summary"]["repeatedReads"], 1);
    for output in [text, json] {
        assert!(!output.contains("npm test"));
        assert!(!output.contains("package.json"));
    }
}

#[test]
fn empty_and_partial_selections_succeed_but_all_rejected_fails() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    assert!(cli(&["reflect", "--sessions", root], 0).contains("No matching"));
    fs::write(dir.path().join("private.jsonl"), "invalid").unwrap();
    let json = cli(&["reflect", "--sessions", root, "--json"], 1);
    assert!(!json.contains("private"));
    let report: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(report["diagnostics"]["rejectedFiles"], 1);

    fs::copy(DEMO, dir.path().join("demo.jsonl")).unwrap();
    let json = cli(
        &[
            "reflect",
            "--sessions",
            root,
            "--json",
            "--large-output-bytes=100",
        ],
        0,
    );
    let report: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(report["summary"]["largeOutputs"], 1);
    assert_eq!(report["diagnostics"]["rejectedFiles"], 1);
    let json = cli(
        &[
            "reflect",
            &format!("--sessions={root}"),
            "--exclude",
            "private.jsonl",
            "--exclude=demo.jsonl",
            "--json",
        ],
        0,
    );
    let report: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(report["scan"]["excluded"], 2);
    assert_eq!(report["scan"]["files"], 0);
}

#[test]
fn invalid_arguments_stay_private() {
    for args in [
        &["private"][..],
        &["reflect", "--sessions", "nonexistent-private.jsonl"],
        &["reflect", "--last", "0h", "--sessions", DEMO],
        &["reflect", "--last", "1w", "--sessions", DEMO],
        &["reflect", "--large-output-bytes", "-1"],
        &["reflect", "--large-output-bytes=private"],
        &["reflect", "--context-threshold", "0", "--sessions", DEMO],
        &["reflect", "--context-threshold=private"],
        &["reflect", "--group-by", "private", "--sessions", DEMO],
        &["reflect", "--group-by", "week,", "--sessions", DEMO],
        &["reflect", "--group-by", "week,week", "--sessions", DEMO],
        &["reflect", "--split-at", "2026-02-30", "--sessions", DEMO],
        &[
            "reflect",
            "--split-at=2026-03-02T09:00:00",
            "--sessions",
            DEMO,
        ],
        &["exposure", "--split-at", "2026-03-02", "--sessions", DEMO],
        &["exposure", "--group-by", "week", "--sessions", DEMO],
        &["exposure", "--large-output-bytes=1", "--sessions", DEMO],
        &["exposure", "--last", "1w", "--sessions", DEMO],
        &["exposure", "--sessions", "nonexistent-private.jsonl"],
        &["exposure", "--private"],
        &["reflect", "--private"],
        &["reflect", "--sessions", DEMO, "--sessions", "private"],
        &["reflect", "--json", "--json"],
        &["reflect", "--show-sources=private"],
        &["reflect", "--sessions", "--json"],
    ] {
        cli(args, 2);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn failed_output_is_reported_without_a_panic() {
    let sink = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_reverie"))
        .arg("--help")
        .stdout(sink)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(result.stderr, b"reverie: Could not write output.\n");
}

#[test]
fn accepts_equivalent_integral_thresholds() {
    for number in ["1e2", "100.0", "0x64", " 100"] {
        let text = cli(
            &[
                "reflect",
                "--sessions",
                DEMO,
                "--large-output-bytes",
                number,
            ],
            0,
        );
        assert_eq!(text, include_str!("baseline/demo.txt"));
    }
}

#[test]
fn exposure_reports_in_both_formats() {
    let args = ["exposure", "--sessions", DEMO];
    let text = cli(&args, 0);
    assert!(text.starts_with("Reverie · Context exposure estimate"));
    // One of the two demo requests reported its full context.
    assert!(text.contains("Main requests counted 1\n  Left out 1 without reported context"));
    let json = cli(&[&args[..], &["--json"]].concat(), 0);
    let report: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(report["method"], "sessionReplay");
    assert_eq!(report["estimatorVersion"], 2);
    assert_eq!(report["requests"]["counted"], 1);
    assert!(report.get("sources").is_none());
    for output in [text, json] {
        assert!(!output.contains("demo.jsonl"));
        assert!(!output.contains("npm test"));
    }
}

#[test]
fn both_commands_agree_on_the_main_requests_in_scope() {
    // The directory holds a complete journal and a declared fork.
    let report = |command| -> Value {
        let json = cli(&[command, "--sessions", "tests/fixtures", "--json"], 0);
        serde_json::from_str(&json).unwrap()
    };
    let requests = &report("exposure")["requests"];
    let split = ["counted", "unconfirmed", "unreadableCompaction"]
        .map(|field| requests[field].as_u64().unwrap());
    assert_eq!(split, [1, 3, 0]);
    assert_eq!(report("reflect")["requests"]["main"]["requests"], 4);
}

#[test]
fn request_options_reach_both_formats() {
    let args = [
        "reflect",
        "--sessions",
        DEMO,
        "--context-threshold",
        "1e2",
        "--group-by=session,model",
    ];
    let text = cli(&args, 0);
    assert!(text.contains("Above 100 tokens  1 (100.0%) of measured"));
    assert!(text.contains("S1 · unknown"));
    let json = cli(&[&args[..], &["--json"]].concat(), 0);
    let report: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(report["requests"]["contextThreshold"], 100);
    assert_eq!(report["groups"]["by"][1], "model");
    assert_eq!(
        report["groups"]["rows"][0]["main"]["context"]["overThreshold"],
        1
    );
}

#[test]
fn a_split_accepts_a_date_or_a_time_with_its_offset() {
    for (raw, at) in [
        ("2026-03-02", "2026-03-02T00:00:00.000Z"),
        ("2026-03-02T09:30:00+09:00", "2026-03-02T00:30:00.000Z"),
    ] {
        let args = ["reflect", "--json", "--sessions", DEMO, "--split-at", raw];
        let report: Value = serde_json::from_str(&cli(&args, 0)).unwrap();
        assert_eq!(report["groups"]["splitAt"], at);
        assert_eq!(report["groups"]["by"], serde_json::json!([]));
    }
}

#[cfg(unix)]
#[test]
fn opt_in_source_names_cannot_inject_terminal_controls() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("private\u{1b}[31m\u{202e}\n.jsonl");
    fs::copy(DEMO, &file).unwrap();
    let text = cli(
        &[
            "reflect",
            "--sessions",
            file.to_str().unwrap(),
            "--show-sources",
        ],
        0,
    );
    assert!(text.contains(r"private\u001b[31m\u202e\n.jsonl"));
    assert!(!text.contains(['\u{1b}', '\u{202e}']));
}
