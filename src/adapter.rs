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
    pub excluded: usize,
    pub unreadable_directories: usize,
}

/// Transcripts of the subagents the selected sessions started, at any depth.
#[derive(Default)]
pub(crate) struct Subagents {
    /// Each path and the index of its top-level session in the selected sources.
    pub files: Vec<(PathBuf, usize)>,
    /// Found but last modified before the time of interest, so not in `files`.
    pub unmodified: usize,
    pub advisors: usize,
    pub compressed: usize,
    pub unreadable_directories: usize,
}

impl Subagents {
    pub fn scan(&self) -> Option<SubagentScan> {
        let files = self.files.len() + self.unmodified;
        (files + self.advisors + self.compressed + self.unreadable_directories > 0).then_some(
            SubagentScan {
                files,
                unmodified: self.unmodified,
                advisor_files: self.advisors,
                compressed_files: self.compressed,
                unreadable_directories: self.unreadable_directories,
                ..Default::default()
            },
        )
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

    fn subagents(&self, selected: &[Source], since: Option<i64>) -> Subagents;

    /// Return selected records in line order. Merge repeated lines for one request
    /// within a file, normalize its counters and context, and keep models only on request.
    fn read_session(
        &self,
        path: &Path,
        range: Option<&RangeInclusive<i64>>,
        models: bool,
    ) -> io::Result<Option<Session>>;

    /// Translate the entire file into context changes for replay.
    fn read_history(&self, path: &Path) -> io::Result<Option<History>>;
}
