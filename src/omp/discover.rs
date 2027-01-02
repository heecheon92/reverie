use crate::{
    InputError,
    adapter::{Subagents, Transcript},
    discover::untouched_since,
};
use std::{
    env, fs,
    path::{Path, PathBuf, absolute},
};

pub(super) const INVALID_ROOT: InputError =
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
pub(super) fn default_root() -> Result<PathBuf, InputError> {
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

/// Look beside `session` by the rules of OMP's `listSubSessionFiles`. OMP appends
/// to a transcript, so one last modified before `since` holds nothing later.
pub(super) fn subagents(session: &Path, top: usize, since: Option<i64>, found: &mut Subagents) {
    let dir = session.with_extension("");
    // The leaf check keeps a symlinked directory from leading elsewhere.
    if !fs::symlink_metadata(&dir).is_ok_and(|info| info.is_dir()) {
        return;
    }
    let Ok(listing) = fs::read_dir(&dir) else {
        found.unreadable_directories += 1;
        return;
    };
    let mut names: Vec<String> = listing
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.contains(".bak"))
        .filter(|name| name.strip_suffix(".gz").unwrap_or(name) != "changes.jsonl")
        .collect();
    names.sort_unstable();
    for name in &names {
        let advisor = name.starts_with("__advisor.");
        if let Some(plain) = name.strip_suffix(".gz") {
            // During cleanup both can exist, and the plain file is the live one.
            if !plain.ends_with(".jsonl")
                || names
                    .binary_search_by(|other| other.as_str().cmp(plain))
                    .is_ok()
            {
                continue;
            }
            if advisor {
                found.advisors += 1;
            } else {
                found.compressed += 1;
                subagents(&dir.join(plain), top, since, found);
            }
        } else if name.ends_with(".jsonl") {
            if advisor {
                found.advisors += 1;
                continue;
            }
            let path = dir.join(name);
            if untouched_since(&path, since) {
                found.unmodified += 1;
            } else {
                found.files.push(Transcript {
                    path: path.clone(),
                    top,
                    purpose: None,
                });
            }
            // After its parent, which owns any history it copied.
            subagents(&path, top, since, found);
        }
    }
}
