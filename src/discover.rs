//! Find session files in a root and its project folders, for any harness that keeps
//! one JSONL journal per session.
use crate::{
    InputError,
    adapter::{Discovery, Source},
    jsonl::open_journal,
};
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf, absolute},
};

fn valid_exclusion(name: &str) -> bool {
    !matches!(name.as_bytes(), [b'A'..=b'Z' | b'a'..=b'z', b':', ..])
        && !name.contains(['\\', '*', '?', '\0'])
        && name.split('/').count() <= 2
        && name.split('/').all(|s| !matches!(s, "" | "." | ".."))
}

fn entries(dir: &Path) -> io::Result<(HashSet<String>, Vec<String>)> {
    let mut files = HashSet::new();
    let mut archived = HashSet::new();
    let mut folders = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| io::ErrorKind::InvalidData)?;
        if kind.is_dir() {
            folders.push(name);
        } else if kind.is_file() {
            if name.ends_with(".jsonl") {
                files.insert(name);
            } else if let Some(stem) = name.strip_suffix(".jsonl.gz") {
                archived.insert(stem.to_owned());
            }
        }
    }
    // OMP archives the parent but moves its child journals intact.
    folders.retain(|name| !archived.contains(name));
    Ok((files, folders))
}

fn scan_directory(
    root: &Path,
    ignored: &mut HashSet<&str>,
    result: &mut Discovery,
) -> io::Result<()> {
    let (files, folders) = entries(root)?;
    for name in folders {
        // A sibling foo.jsonl makes foo/ an artifact and child-session directory.
        if files.contains(&format!("{name}.jsonl")) || ignored.remove(name.as_str()) {
            continue;
        }
        let dir = root.join(&name);
        let Ok((children, _)) = entries(&dir) else {
            result.unreadable_directories += 1;
            continue;
        };
        for file in children {
            result.files.push(Source {
                path: dir.join(&file),
                relative: format!("{name}/{file}"),
            });
        }
    }
    for relative in files {
        result.files.push(Source {
            path: root.join(&relative),
            relative,
        });
    }
    Ok(())
}

/// Select one file, or every session in a directory and one level of folders.
/// `invalid` explains which kind of root the harness expects.
pub(crate) fn discover(
    root: PathBuf,
    exclude: &[String],
    invalid: InputError,
) -> Result<Discovery, InputError> {
    if !exclude.iter().all(|s| valid_exclusion(s)) {
        return Err(InputError(
            "Use an exact root-relative project or file name with --exclude.",
        ));
    }
    let mut ignored: HashSet<&str> = exclude.iter().map(String::as_str).collect();
    let mut result = Discovery {
        excluded: ignored.len(),
        ..Discovery::default()
    };
    // Remove a trailing slash so symlink_metadata checks the link itself.
    let root: PathBuf = absolute(root).map_err(|_| invalid)?.components().collect();
    let info = fs::symlink_metadata(&root).map_err(|_| invalid)?;
    if info.is_dir() {
        scan_directory(&root, &mut ignored, &mut result).map_err(|_| invalid)?;
    } else if info.is_file() {
        let name = root
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| s.ends_with(".jsonl"))
            .ok_or(invalid)?;
        result.files.push(Source {
            path: root.clone(),
            relative: name.into(),
        });
    } else {
        return Err(invalid);
    }

    result
        .files
        .retain(|file| !ignored.remove(file.relative.as_str()));
    if !ignored.is_empty() {
        return Err(InputError(
            "An --exclude name did not match. No session files read. Check spelling and case.",
        ));
    }
    if info.is_file() && !result.files.is_empty() {
        open_journal(&root).map_err(|_| invalid)?;
    }
    // Preserve schema 1 source aliases, including non-BMP names.
    result
        .files
        .sort_unstable_by(|a, b| a.relative.encode_utf16().cmp(b.relative.encode_utf16()));
    Ok(result)
}

/// Whether a file only ever appended to was last modified before `since`, so that it
/// holds nothing later.
pub(crate) fn untouched_since(path: &Path, since: Option<i64>) -> bool {
    // Allow for coarse file times and clock corrections.
    const MARGIN_MS: i64 = 86_400_000;
    let modified = fs::symlink_metadata(path)
        .and_then(|info| info.modified())
        .map(|time| chrono::DateTime::<chrono::Utc>::from(time).timestamp_millis());
    since
        .zip(modified.ok())
        .is_some_and(|(since, modified)| modified.saturating_add(MARGIN_MS) < since)
}
