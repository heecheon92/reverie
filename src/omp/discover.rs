use crate::InputError;
use std::{
    collections::HashSet,
    env, fs, io,
    path::{Path, PathBuf, absolute},
};

pub(crate) struct Source {
    pub path: PathBuf,
    pub relative: String,
}

#[derive(Default)]
pub(crate) struct Discovery {
    pub files: Vec<Source>,
    pub excluded: usize,
    pub unreadable_directories: usize,
}

const INVALID_ROOT: InputError =
    InputError("Specify a readable OMP session directory or .jsonl file with --sessions.");

fn valid_profile(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    (1..=64).contains(&name.len())
        && !name.starts_with(['-', '_', '.'])
        && !name.ends_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
        && !matches!(stem, "con" | "prn" | "aux" | "nul")
        && !(stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.as_bytes()[3].is_ascii_digit())
}

// OMP 19.8.14 resolves a single active profile. Never merge histories.
fn default_root() -> Result<PathBuf, InputError> {
    let legacy = env::var_os("PI_PROFILE").unwrap_or_default();
    let active = env::var_os("OMP_PROFILE").unwrap_or_else(|| legacy.clone());
    let profile = active.to_string_lossy();
    let profile = profile.trim();
    let named = !matches!(profile, "" | "default");
    if named && !valid_profile(profile) {
        return Err(InputError(
            "Invalid OMP profile. Specify a session path with --sessions.",
        ));
    }

    let home = env::home_dir().ok_or(INVALID_ROOT)?;
    let config_name = env::var_os("PI_CONFIG_DIR")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| ".omp".into());
    // PI_CONFIG_DIR is relative to home even with a leading slash in OMP.
    let config_name = config_name.to_str().ok_or(INVALID_ROOT)?;
    let config = home.join(config_name.trim_start_matches(std::path::is_separator));
    let suffix = if named {
        Path::new("profiles").join(profile)
    } else {
        PathBuf::new()
    };
    let agent = config.join(&suffix).join("agent");
    if !named && let Some(dir) = env::var_os("PI_CODING_AGENT_DIR").filter(|s| !s.is_empty()) {
        // Explicitly selecting default can leave the old profile's agent dir in the environment.
        let legacy = legacy.to_string_lossy();
        let legacy = legacy.trim();
        let inherited = legacy != "default"
            && valid_profile(legacy)
            && Path::new(&dir) == config.join("profiles").join(legacy).join("agent");
        let dir = absolute(dir).map_err(|_| INVALID_ROOT)?;
        if !inherited && dir != agent {
            return Ok(dir.join("sessions"));
        }
    }
    if cfg!(any(target_os = "linux", target_os = "macos"))
        && let Some(data) = env::var_os("XDG_DATA_HOME").filter(|s| !s.is_empty())
    {
        let migrated = Path::new(&data).join("omp").join(suffix);
        if migrated.exists() {
            return Ok(migrated.join("sessions"));
        }
    }
    Ok(agent.join("sessions"))
}

fn valid_exclusion(name: &str) -> bool {
    !matches!(name.as_bytes(), [b'A'..=b'Z' | b'a'..=b'z', b':', ..])
        && !name.contains(['\\', '*', '?', '\0'])
        && name.split('/').count() <= 2
        && name.split('/').all(|s| !matches!(s, "" | "." | ".."))
}

fn entries(dir: &Path) -> io::Result<(HashSet<String>, Vec<String>)> {
    let mut files = HashSet::new();
    let mut folders = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| io::ErrorKind::InvalidData)?;
        if kind.is_file() && name.ends_with(".jsonl") {
            files.insert(name);
        } else if kind.is_dir() {
            folders.push(name);
        }
    }
    Ok((files, folders))
}

fn scan_directory(
    root: &Path,
    ignored: &mut HashSet<&str>,
    result: &mut Discovery,
) -> Result<(), InputError> {
    let (files, folders) = entries(root).map_err(|_| INVALID_ROOT)?;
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

pub(crate) fn discover(
    sessions: Option<&Path>,
    exclude: &[String],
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
    let root = match sessions {
        Some(path) => path.to_owned(),
        None => default_root()?,
    };
    // Remove a trailing slash so symlink_metadata checks the link itself.
    let root: PathBuf = absolute(root)
        .map_err(|_| INVALID_ROOT)?
        .components()
        .collect();
    let info = fs::symlink_metadata(&root).map_err(|_| INVALID_ROOT)?;
    if info.is_dir() {
        scan_directory(&root, &mut ignored, &mut result)?;
    } else if info.is_file() {
        let name = root
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| s.ends_with(".jsonl"))
            .ok_or(INVALID_ROOT)?;
        result.files.push(Source {
            path: root.clone(),
            relative: name.into(),
        });
    } else {
        return Err(INVALID_ROOT);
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
        open_journal(&root).map_err(|_| INVALID_ROOT)?;
    }
    // Preserve schema 1 source aliases, including non-BMP names.
    result
        .files
        .sort_unstable_by(|a, b| a.relative.encode_utf16().cmp(b.relative.encode_utf16()));
    Ok(result)
}

// Check the leaf again at open time. Avoid hanging on a file replaced by a FIFO.
pub(crate) fn open_journal(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.read(true).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(file)
}
