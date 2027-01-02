//! The boundary between harness files and shared analysis.
use crate::{InputError, SubagentScan, history::History, session::Session};
use std::{
    io,
    ops::RangeInclusive,
    path::{Path, PathBuf},
};

pub(crate) struct Source {
    pub path: PathBuf,
    pub relative: String,
}

#[derive(Default)]
pub(crate) struct Discovery {
    pub files: Vec<Source>,
    /// Every file that can hold a subagent, if the harness keeps them among the sessions.
    pub candidates: Vec<PathBuf>,
    pub excluded: usize,
    pub unreadable_directories: usize,
}

/// A file that holds requests made on behalf of a selected session.
pub(crate) struct Transcript {
    pub path: PathBuf,
    /// The index of its top-level session in the selected sources.
    pub top: usize,
    /// None for a subagent. Otherwise a name from the adapter's fixed list for a side
    /// task of the session itself, whose requests are side requests.
    pub purpose: Option<&'static str>,
}

/// Transcripts of the subagents the selected sessions started, at any depth.
#[derive(Default)]
pub(crate) struct Subagents {
    pub files: Vec<Transcript>,
    /// Found but last modified before the time of interest, so not in `files`.
    pub unmodified: usize,
    pub advisors: usize,
    pub compressed: usize,
    /// Their session is gone or excluded, so there is nothing to count them under.
    pub unattached: usize,
    pub unreadable_directories: usize,
}

impl Subagents {
    pub fn scan(&self) -> Option<SubagentScan> {
        let files = self.files.len() + self.unmodified;
        let skipped = self.advisors + self.compressed + self.unattached;
        (files + skipped + self.unreadable_directories > 0).then_some(SubagentScan {
            files,
            unmodified: self.unmodified,
            advisor_files: self.advisors,
            compressed_files: self.compressed,
            unattached_files: self.unattached,
            unreadable_directories: self.unreadable_directories,
            ..Default::default()
        })
    }
}

/// List files in stable attribution order. Read each file independently, returning
/// `Ok(None)` for unsupported files and `Err` for I/O failures. Shared code removes
/// copies across files in discovery order, main sessions before subagents.
/// Several threads read files at the same time.
pub(crate) trait Adapter: Sync {
    fn discover(
        &self,
        sessions: Option<&Path>,
        exclude: &[String],
    ) -> Result<Discovery, InputError>;

    fn subagents(&self, selected: &Discovery, since: Option<i64>) -> Subagents;

    /// Return selected records in line order. Merge repeated lines for one request
    /// within a file, normalize its counters and context, and keep models only on request.
    /// `subagent` is true for files that came from `subagents`.
    fn read_session(
        &self,
        path: &Path,
        range: Option<&RangeInclusive<i64>>,
        models: bool,
        subagent: bool,
    ) -> io::Result<Option<Session>>;
}

/// An adapter for a harness whose files say enough to rebuild each request's context.
pub(crate) trait Replay: Adapter {
    /// Translate the entire file into context changes for replay.
    fn read_history(&self, path: &Path) -> io::Result<Option<History>>;
}
