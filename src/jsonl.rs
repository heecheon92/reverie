//! Bounded, line-at-a-time access to local JSONL journals.
use serde::Deserialize;
use serde_json::value::RawValue;
use std::{
    collections::HashMap,
    fs,
    io::{self, BufRead, BufReader, Read},
    path::Path,
};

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

// Borrow raw fields so large or deeply nested unrelated payloads need no value tree.
pub(crate) type Object<'a> = HashMap<String, &'a RawValue>;

pub(crate) fn get<'a, T: Deserialize<'a>>(obj: &Object<'a>, name: &str) -> Option<T> {
    serde_json::from_str(obj.get(name)?.get()).ok()
}

pub(crate) fn id(obj: &Object, name: &str) -> Option<String> {
    get::<String>(obj, name).filter(|s| !s.is_empty())
}

/// A whole, non-negative number that JSON consumers can represent exactly.
pub(crate) fn counter(obj: &Object, name: &str) -> Option<u64> {
    get::<f64>(obj, name)
        .filter(|n| n.fract() == 0.0 && (0.0..=crate::MAX_SAFE_INTEGER as f64).contains(n))
        .map(|n| n as u64)
}

// Limit the allocation even if a damaged journal has no line breaks.
const MAX_LINE: usize = 16 * 1024 * 1024;

pub(crate) enum Line<'a> {
    Blank,
    Oversized,
    Malformed,
    Object(Object<'a>),
}

pub(crate) struct Lines {
    reader: BufReader<Box<dyn Read>>,
    buf: Vec<u8>,
    /// The rest of an oversized line is still unread.
    partial: bool,
}

impl Lines {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = open_journal(path)?;
        // Codex compresses sessions it has not touched for a while.
        let reader: Box<dyn Read> = if path.extension().is_some_and(|ext| ext == "zst") {
            Box::new(zstd::stream::read::Decoder::new(file)?)
        } else {
            Box::new(file)
        };
        Ok(Self {
            reader: BufReader::new(reader),
            buf: Vec::new(),
            partial: false,
        })
    }

    pub fn next(&mut self) -> io::Result<Option<Line<'_>>> {
        // Skipped only now, so a caller that gives up never reads the rest of a huge line.
        if std::mem::take(&mut self.partial) {
            self.reader.skip_until(b'\n')?;
        }
        self.buf.clear();
        if self
            .reader
            .by_ref()
            .take(MAX_LINE as u64 + 1)
            .read_until(b'\n', &mut self.buf)?
            == 0
        {
            return Ok(None);
        }
        if self.buf.last() == Some(&b'\n') {
            self.buf.pop();
        }
        if self.buf.len() > MAX_LINE {
            self.partial = true;
            return Ok(Some(Line::Oversized));
        }
        let text = std::str::from_utf8(&self.buf)
            .ok()
            .map(|s| s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}'));
        Ok(Some(match text {
            Some("") => Line::Blank,
            Some(s) => serde_json::from_str(s).map_or(Line::Malformed, Line::Object),
            None => Line::Malformed,
        }))
    }
}
