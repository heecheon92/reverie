use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};
use tempfile::TempDir;

fn fixture(paths: &[&str]) -> TempDir {
    let root = tempfile::tempdir().unwrap();
    let demo = fs::read_to_string("tests/fixtures/demo.jsonl").unwrap();
    for (index, name) in paths.iter().enumerate() {
        let file = root.path().join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        // Distinct entry IDs, otherwise later files count as copies of the first.
        let entry = r#""type":"message","id":""#;
        fs::write(file, demo.replace(entry, &format!("{entry}{index}-"))).unwrap();
    }
    root
}

fn reflect() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_reverie"));
    cmd.args(["reflect", "--json", "--show-sources"]);
    cmd
}

fn sessions(path: &Path) -> Command {
    let mut cmd = reflect();
    cmd.arg("--sessions").arg(path);
    cmd
}

fn report(cmd: &mut Command) -> Value {
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

fn rejected(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let error = String::from_utf8(out.stderr).unwrap();
    assert!(!error.contains("private"));
    error
}

#[test]
fn scans_one_level_skipping_sidecars_and_matching_exact_exclusions() {
    let root = fixture(&[
        "z.jsonl",
        "a/2.jsonl",
        "a/1.jsonl",
        "a/deeper/log.jsonl",
        "a/notes.txt",
        "private/1.jsonl",
        "private/2.jsonl",
        "private-more/1.jsonl",
        "parent.jsonl",
        "parent/child.jsonl",
        "🌙.jsonl",
        "\u{e000}.jsonl",
    ]);
    let mut cmd = sessions(root.path());
    for name in ["private", "a/2.jsonl", "parent.jsonl", "private"] {
        cmd.arg("--exclude").arg(name);
    }
    let data = report(&mut cmd);
    assert_eq!(data["scan"]["excluded"], 3);
    assert_eq!(data["scan"]["unreadableDirectories"], 0);
    // UTF-16 code unit order matches schema 1, even across the BMP boundary.
    assert_eq!(
        data["sources"],
        json!({
            "S1": "a/1.jsonl", "S2": "private-more/1.jsonl", "S3": "z.jsonl",
            "S4": "🌙.jsonl", "S5": "\u{e000}.jsonl",
        })
    );
}

#[test]
fn single_files_use_basename_as_the_exclusion_key() {
    let root = fixture(&["one.jsonl", "two.jsonl"]);
    let mut cmd = sessions(&root.path().join("one.jsonl"));
    assert_eq!(report(&mut cmd)["sources"], json!({"S1": "one.jsonl"}));
    let data = report(cmd.args(["--exclude", "one.jsonl"]));
    assert_eq!(data["scan"]["files"], 0);
    assert_eq!(data["scan"]["excluded"], 1);
}

#[cfg(unix)]
#[test]
fn ignores_links_and_rejects_explicit_symlink_roots() {
    use std::os::unix::fs::symlink;
    let dir = fixture(&["real/session.jsonl"]);
    let root = dir.path();
    symlink(root.join("real/session.jsonl"), root.join("alias.jsonl")).unwrap();
    symlink(root.join("real"), root.join("project")).unwrap();
    assert_eq!(report(&mut sessions(root))["scan"]["files"], 1);
    for path in ["alias.jsonl", "project", "project/"] {
        rejected(&mut sessions(&root.join(path)));
    }
}

#[cfg(unix)]
#[test]
fn unreadable_buckets_are_counted_unless_excluded() {
    use std::os::unix::fs::PermissionsExt;
    let root = fixture(&["locked/one.jsonl", "two.jsonl"]);
    let locked = root.path().join("locked");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    // A privileged test runner can still read the directory.
    if fs::read_dir(&locked).is_err() {
        let mut cmd = sessions(root.path());
        let data = report(&mut cmd);
        assert_eq!(data["scan"]["files"], 1);
        assert_eq!(data["scan"]["unreadableDirectories"], 1);
        let data = report(cmd.args(["--exclude", "locked"]));
        assert_eq!(data["scan"]["unreadableDirectories"], 0);
        rejected(&mut sessions(&locked));
    }
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn invalid_paths_and_unmatched_exclusions_fail_before_analysis() {
    let root = fixture(&["private.txt", "project/a.jsonl"]);
    rejected(&mut sessions(Path::new("")));
    for name in ["private.txt", "private.jsonl"] {
        rejected(&mut sessions(&root.path().join(name)));
    }
    for name in [
        "",
        "../private",
        "private/..",
        "private\\a",
        "/private",
        "C:/private",
        "private*",
    ] {
        rejected(sessions(root.path()).args(["--exclude", name]));
    }
    for name in ["Project", "project/b.jsonl", "a.jsonl"] {
        assert!(
            rejected(sessions(root.path()).args(["--exclude", name])).contains("did not match")
        );
    }
    let path = root.path().join("project/a.jsonl");
    assert!(rejected(sessions(&path).args(["--exclude", "b.jsonl"])).contains("did not match"));
}

#[test]
fn selects_only_the_active_omp_store_with_overrides() {
    let dir = fixture(&[
        ".omp/agent/sessions/default.jsonl",
        "custom/agent/sessions/custom.jsonl",
        "custom/profiles/work/agent/sessions/work.jsonl",
        "other/sessions/other.jsonl",
        "data/omp/sessions/xdg.jsonl",
        "data/omp/profiles/migrated/sessions/migrated.jsonl",
    ]);
    let root = dir.path();
    let mut cmd = reflect();
    cmd.env("HOME", root).env("USERPROFILE", root);
    for key in [
        "PI_CONFIG_DIR",
        "PI_CODING_AGENT_DIR",
        "PI_PROFILE",
        "OMP_PROFILE",
        "XDG_DATA_HOME",
    ] {
        cmd.env_remove(key);
    }
    let expect = |cmd: &mut Command, name: &str| {
        assert_eq!(
            report(cmd)["sources"],
            json!({"S1": format!("{name}.jsonl")})
        );
    };
    expect(&mut cmd, "default");
    expect(cmd.env("PI_CONFIG_DIR", "custom"), "custom");
    let xdg = cfg!(any(target_os = "linux", target_os = "macos"));
    let base = if xdg { "xdg" } else { "custom" };
    expect(cmd.env("XDG_DATA_HOME", root.join("data")), base);
    expect(cmd.env("PI_CODING_AGENT_DIR", root.join("other")), "other");
    expect(cmd.env("PI_PROFILE", "work"), "work");
    expect(cmd.env("OMP_PROFILE", ""), "other");
    expect(
        cmd.env(
            "PI_CODING_AGENT_DIR",
            root.join("custom/profiles/work/agent"),
        ),
        base,
    );
    if xdg {
        expect(cmd.env("OMP_PROFILE", "migrated"), "migrated");
    }
    rejected(cmd.env("OMP_PROFILE", "../private"));
    expect(
        cmd.arg("--sessions").arg(root.join("other/sessions")),
        "other",
    );
}
