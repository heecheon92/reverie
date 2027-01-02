//! Byte-for-byte reference outputs captured with the TypeScript CLI at 111c227,
//! then edited by hand where repeated reads gained a content comparison and
//! where the model request section and the harness name were added.
//! No JavaScript runtime is used to run these checks.
use std::process::Command;

fn compare(file: &str, options: &[&str], text: &str, json: &str) {
    for (flag, reference) in [(None, text), (Some("--json"), json)] {
        let output = Command::new(env!("CARGO_BIN_EXE_reverie"))
            .args(["reflect", "--sessions", file])
            .args(options)
            .args(flag)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        assert_eq!(String::from_utf8(output.stdout).unwrap(), reference);
    }
}

#[test]
fn demo() {
    compare(
        "tests/fixtures/demo.jsonl",
        &["--large-output-bytes", "100"],
        include_str!("baseline/demo.txt"),
        include_str!("baseline/demo.json"),
    );
}

#[test]
fn partial_history_with_sources() {
    compare(
        "tests/fixtures/edge.jsonl",
        &["--large-output-bytes", "7", "--show-sources"],
        include_str!("baseline/edge.txt"),
        include_str!("baseline/edge.json"),
    );
}

#[test]
fn fixed_time_window_preserves_source_positions_and_coverage() {
    let report = reverie::reflect(&reverie::ReflectOptions {
        sessions: Some("tests/fixtures".into()),
        last: Some("1h".into()),
        now_ms: Some(1_767_326_645_000),
        show_sources: true,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(
        serde_json::to_string_pretty(&report).unwrap() + "\n",
        include_str!("baseline/window.json")
    );
}
