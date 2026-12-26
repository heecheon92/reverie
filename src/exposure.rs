//! Estimate how much each piece of context was carried by later requests.
//! docs/exposure.md defines the terms and lists the known errors.
use crate::{
    InputError, Selection, Window, discover,
    omp::{
        Key,
        history::{self, Action, Change, History, Keep, Request, Source},
    },
};
use indexmap::IndexMap;
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    ops::RangeInclusive,
    path::PathBuf,
};

/// Change this when the same journal could give different numbers.
const ESTIMATOR_VERSION: u8 = 1;

#[derive(Debug, Default)]
pub struct ExposureOptions {
    /// A local file or directory. None selects the active OMP data root.
    pub sessions: Option<PathBuf>,
    pub exclude: Vec<String>,
    /// Count requests in a rolling window. Earlier context still in use is included.
    pub last: Option<String>,
    /// Fixed end of the window in epoch milliseconds for reproducible reports.
    pub now_ms: Option<i64>,
    /// Opt in to private, relative source filenames.
    pub show_sources: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExposureReport {
    pub schema_version: u8,
    pub window: Option<Window>,
    /// How sizes and appearances were obtained. Always `sessionReplay` for now.
    pub method: &'static str,
    pub estimator_version: u8,
    pub unit: &'static str,
    pub scan: ExposureScan,
    pub requests: ExposureRequests,
    /// Sum over all measured elements, the denominator for shares.
    pub total_byte_requests: u128,
    pub by_source: Vec<SourceExposure>,
    /// Every element at least one counted request carried, highest exposure first.
    pub elements: Vec<ElementExposure>,
    pub agreement: Option<Agreement>,
    pub diagnostics: ExposureDiagnostics,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sources: Option<IndexMap<String, String>>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExposureScan {
    pub files: usize,
    pub excluded: usize,
    pub unreadable_directories: usize,
    pub rejected_files: usize,
    pub unreadable_files: usize,
    /// Files with at least one counted request.
    pub sessions: usize,
}

/// Main requests in scope. Copies of an already seen request are not in scope.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExposureRequests {
    pub counted: u64,
    /// The provider reported no context, so submission is not established.
    pub unconfirmed: usize,
    /// The model cannot read the latest compaction. OMP then falls back to
    /// older history, which replay does not follow.
    pub unreadable_compaction: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceExposure {
    #[serde(flatten)]
    pub source: Source,
    pub elements: usize,
    /// Elements without a usable size. Their exposure is unknown, not zero.
    pub unmeasured: usize,
    pub initial_bytes: Option<u128>,
    pub appearances: u128,
    pub byte_requests: Option<u128>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementExposure {
    pub session: String,
    /// Physical one-based line in the first scanned file that exposed it.
    pub line: usize,
    #[serde(flatten)]
    pub source: Source,
    pub initial_bytes: Option<u64>,
    /// Counted requests estimated to have carried it, across forks.
    pub appearances: u64,
    /// Size at each appearance, summed. Later trimming is included.
    pub byte_requests: Option<u128>,
    /// The journal is known to hold less than the model received.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
}

/// How steadily estimated bytes follow the conversation tokens providers reported.
/// It checks totals per request, not single elements or a constant bias.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Agreement {
    /// Counted requests with reported tokens, from models with enough of them.
    pub requests: usize,
    /// Requests whose bytes per token are within the tolerance of their model's median.
    pub within_tolerance: usize,
    pub tolerance_percent: u8,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExposureDiagnostics {
    pub malformed: usize,
    pub oversized: usize,
    pub broken_parents: usize,
    pub unsupported_edits: usize,
    pub undated_requests: usize,
    pub partial_elements: usize,
}

#[derive(Clone)]
struct Cell {
    bytes: Option<u64>,
    present: bool,
    /// Request count when it last became active or changed. None while inactive.
    since: Option<u64>,
    appearances: u64,
    byte_requests: Option<u128>,
}

/// The part of the current path that a request would carry.
#[derive(Clone, Copy, Default)]
struct View {
    start: usize,
    /// The compaction whose summary opens the context.
    summary: Option<usize>,
}

enum Undo {
    Nothing,
    View(View),
    /// Part, previous size, and whether it was present and active.
    Edits(Vec<(usize, Option<u64>, bool, bool)>),
}

enum Visit {
    Enter(usize),
    Leave(Undo),
}

/// Walk the entry tree once. A part pays only when it enters, leaves or changes,
/// so unchanged context costs nothing per request.
struct Replay<'a> {
    history: &'a History,
    cells: Vec<Cell>,
    path: Vec<usize>,
    depth: Vec<usize>,
    view: View,
    requests: u64,
    active_bytes: u64,
}

impl Replay<'_> {
    fn settle(&mut self, part: usize) {
        let cell = &mut self.cells[part];
        if let Some(since) = cell.since {
            let count = self.requests - since;
            cell.appearances += count;
            if let Some(bytes) = cell.bytes.filter(|_| count > 0) {
                *cell.byte_requests.get_or_insert(0) += u128::from(bytes) * u128::from(count);
            }
            cell.since = Some(self.requests);
        }
    }

    fn switch(&mut self, part: usize, on: bool) {
        let cell = &self.cells[part];
        if on == cell.since.is_some() || (on && !cell.present) {
            return;
        }
        let bytes = cell.bytes.unwrap_or(0);
        if on {
            self.cells[part].since = Some(self.requests);
            self.active_bytes += bytes;
        } else {
            self.settle(part);
            self.cells[part].since = None;
            self.active_bytes -= bytes;
        }
    }

    fn switch_node(&mut self, node: usize, on: bool) {
        for part in self.history.nodes[node].parts.clone() {
            self.switch(part, on);
        }
    }

    fn resize(&mut self, part: usize, bytes: Option<u64>) {
        self.settle(part);
        let cell = &mut self.cells[part];
        if cell.since.is_some() {
            self.active_bytes -= cell.bytes.unwrap_or(0);
            self.active_bytes += bytes.unwrap_or(0);
        }
        cell.bytes = bytes;
    }

    fn visible(&self, view: View, depth: usize) -> bool {
        let node = self.path[depth];
        match self.history.nodes[node].action {
            Action::Compact { .. } => view.summary == Some(node),
            _ => depth >= view.start,
        }
    }

    /// Change what is visible among the entries already on the path.
    fn look(&mut self, view: View) {
        let from = self.view.start.min(view.start);
        for depth in from..self.path.len() {
            let on = self.visible(view, depth);
            if on != self.visible(self.view, depth) {
                self.switch_node(self.path[depth], on);
            }
        }
        self.view = view;
    }

    fn ancestor(&self, node: usize) -> Option<usize> {
        let depth = self.depth[node];
        (self.path.get(depth) == Some(&node)).then_some(depth)
    }

    fn enter(&mut self, node: usize) -> Undo {
        let history = self.history;
        self.depth[node] = self.path.len();
        let undo = match &history.nodes[node].action {
            Action::None | Action::Request(_) => Undo::Nothing,
            Action::Compact { keep, .. } => {
                let end = self.path.len();
                let start = match keep {
                    Keep::Nothing => None,
                    Keep::From(kept) => self.ancestor(*kept),
                    Keep::After(last) => self.ancestor(*last).map(|depth| depth + 1),
                };
                let before = self.view;
                self.look(View {
                    start: start.unwrap_or(end),
                    summary: Some(node),
                });
                Undo::View(before)
            }
            Action::Clear => {
                let before = self.view;
                self.look(View {
                    start: self.path.len(),
                    summary: None,
                });
                Undo::View(before)
            }
            Action::Edit(edits) => Undo::Edits(
                edits
                    .iter()
                    .map(|&(part, change)| {
                        let cell = &self.cells[part];
                        let before = (part, cell.bytes, cell.present, cell.since.is_some());
                        match change {
                            Change::Remove => {
                                self.switch(part, false);
                                self.cells[part].present = false;
                            }
                            Change::Set(bytes) => self.resize(part, Some(bytes)),
                            Change::Splice { removed, added } => {
                                let bytes = cell.bytes.map(|n| n.saturating_sub(removed) + added);
                                self.resize(part, bytes);
                            }
                        }
                        before
                    })
                    .collect(),
            ),
        };
        self.path.push(node);
        self.switch_node(node, true);
        undo
    }

    fn leave(&mut self, undo: Undo) {
        if let Some(node) = self.path.pop() {
            self.switch_node(node, false);
        }
        match undo {
            Undo::Nothing => {}
            Undo::View(view) => self.look(view),
            Undo::Edits(edits) => {
                for (part, bytes, present, active) in edits.into_iter().rev() {
                    self.resize(part, bytes);
                    self.cells[part].present = present;
                    self.switch(part, active);
                }
            }
        }
    }
}

/// Estimated bytes and reported tokens per request, by model. Names stay in memory.
type Totals = HashMap<String, Vec<(u64, u64)>>;

fn agreement(totals: Totals) -> Option<Agreement> {
    const MINIMUM: usize = 20;
    const TOLERANCE: u8 = 20;
    let mut out = Agreement {
        requests: 0,
        within_tolerance: 0,
        tolerance_percent: TOLERANCE,
    };
    for pairs in totals.into_values().filter(|pairs| pairs.len() >= MINIMUM) {
        let mut ratios: Vec<_> = pairs
            .iter()
            .map(|(bytes, tokens)| *bytes as f64 / *tokens as f64)
            .collect();
        ratios.sort_unstable_by(f64::total_cmp);
        let median = ratios[ratios.len().div_ceil(2) - 1];
        let limit = median * f64::from(TOLERANCE) / 100.0;
        out.requests += ratios.len();
        out.within_tolerance += ratios
            .iter()
            .filter(|ratio| (*ratio - median).abs() <= limit)
            .count();
    }
    (out.requests > 0).then_some(out)
}

#[derive(Default)]
struct Collector {
    seen: HashSet<Key>,
    /// Copied entries keep one element, so forks add to the original.
    index: HashMap<(Key, Source), usize>,
    elements: Vec<ElementExposure>,
    totals: Totals,
    requests: ExposureRequests,
    undated: usize,
}

impl Collector {
    /// Whether this request is in scope and its context can be estimated.
    fn counts(
        &mut self,
        request: &Request,
        reader: Option<&str>,
        range: Option<&RangeInclusive<i64>>,
    ) -> bool {
        let new = request.key.is_none_or(|key| self.seen.insert(key));
        if request.inherited || !new {
            return false;
        }
        self.undated += usize::from(request.time.is_none());
        if !range.is_none_or(|r| request.time.is_some_and(|ms| r.contains(&ms))) {
            return false;
        }
        if !request.confirmed {
            self.requests.unconfirmed += 1;
            return false;
        }
        if reader.is_some() && reader != request.native.as_deref() {
            self.requests.unreadable_compaction += 1;
            return false;
        }
        self.requests.counted += 1;
        true
    }

    /// Returns whether the file held a counted request.
    fn replay(
        &mut self,
        history: &History,
        session: &str,
        range: Option<&RangeInclusive<i64>>,
    ) -> bool {
        let nodes = &history.nodes;
        // Link children in file order without a list per node.
        let mut roots = Vec::new();
        let mut child = vec![None; nodes.len()];
        let mut sibling = vec![None; nodes.len()];
        for (index, node) in nodes.iter().enumerate().rev() {
            match node.parent {
                Some(parent) => sibling[index] = child[parent].replace(index),
                None => roots.push(index),
            }
        }
        let mut state = Replay {
            history,
            cells: history
                .parts
                .iter()
                .map(|part| Cell {
                    bytes: part.bytes,
                    present: true,
                    since: None,
                    appearances: 0,
                    byte_requests: None,
                })
                .collect(),
            path: Vec::new(),
            depth: vec![0; nodes.len()],
            view: View::default(),
            requests: 0,
            active_bytes: 0,
        };
        let mut stack: Vec<_> = roots.into_iter().map(Visit::Enter).collect();
        while let Some(visit) = stack.pop() {
            let node = match visit {
                Visit::Enter(node) => node,
                Visit::Leave(undo) => {
                    state.leave(undo);
                    continue;
                }
            };
            // A request carries what came before it, not its own answer.
            if let Action::Request(request) = &nodes[node].action {
                let reader = state.view.summary.and_then(|n| match &nodes[n].action {
                    Action::Compact { reader, .. } => reader.as_deref(),
                    _ => None,
                });
                if self.counts(request, reader, range) {
                    state.requests += 1;
                    if let Some(tokens) = request.conversation_tokens
                        && state.active_bytes > 0
                        && let Some(model) = &request.model
                    {
                        let pair = (state.active_bytes, tokens);
                        self.totals.entry(model.clone()).or_default().push(pair);
                    }
                }
            }
            if let Some(next) = sibling[node] {
                stack.push(Visit::Enter(next));
            }
            let undo = state.enter(node);
            stack.push(Visit::Leave(undo));
            if let Some(first) = child[node] {
                stack.push(Visit::Enter(first));
            }
        }
        for (part, cell) in history.parts.iter().zip(state.cells) {
            if cell.appearances == 0 {
                continue;
            }
            let next = self.elements.len();
            let slot = match part.key {
                Some(key) => *self.index.entry((key, part.source)).or_insert(next),
                None => next,
            };
            if slot < next {
                let element = &mut self.elements[slot];
                element.appearances += cell.appearances;
                if let Some(more) = cell.byte_requests {
                    *element.byte_requests.get_or_insert(0) += more;
                }
                continue;
            }
            self.elements.push(ElementExposure {
                session: session.into(),
                line: part.line,
                source: part.source,
                initial_bytes: part.bytes,
                appearances: cell.appearances,
                byte_requests: cell.byte_requests,
                partial: part.partial,
            });
        }
        state.requests > 0
    }
}

fn by_source(elements: &[ElementExposure]) -> Vec<SourceExposure> {
    let mut rows: IndexMap<Source, SourceExposure> = IndexMap::new();
    for element in elements {
        let row = rows.entry(element.source).or_insert(SourceExposure {
            source: element.source,
            elements: 0,
            unmeasured: 0,
            initial_bytes: None,
            appearances: 0,
            byte_requests: None,
        });
        row.elements += 1;
        row.unmeasured += usize::from(element.byte_requests.is_none());
        row.appearances += u128::from(element.appearances);
        if let Some(bytes) = element.initial_bytes {
            *row.initial_bytes.get_or_insert(0) += u128::from(bytes);
        }
        if let Some(bytes) = element.byte_requests {
            *row.byte_requests.get_or_insert(0) += bytes;
        }
    }
    let mut rows: Vec<_> = rows.into_values().collect();
    rows.sort_by_key(|row| (std::cmp::Reverse(row.byte_requests), row.source));
    rows
}

/// Replay each selected journal and estimate exposure. Reads local files only.
pub fn exposure(options: &ExposureOptions) -> Result<ExposureReport, InputError> {
    let selection = Selection::new(options.last.as_deref(), options.now_ms)?;
    let found = discover::discover(options.sessions.as_deref(), &options.exclude)?;
    let mut scan = ExposureScan {
        files: found.files.len(),
        excluded: found.excluded,
        unreadable_directories: found.unreadable_directories,
        ..Default::default()
    };
    let mut diagnostics = ExposureDiagnostics::default();
    let mut sources = options.show_sources.then(IndexMap::new);
    let mut collector = Collector::default();
    for (index, file) in found.files.into_iter().enumerate() {
        let (journal, history) = match history::read(&file.path) {
            Ok(Some(read)) => read,
            Ok(None) => {
                scan.rejected_files += 1;
                continue;
            }
            Err(_) => {
                scan.unreadable_files += 1;
                continue;
            }
        };
        diagnostics.malformed += journal.malformed;
        diagnostics.oversized += journal.oversized;
        let alias = format!("S{}", index + 1);
        if collector.replay(&history, &alias, selection.range.as_ref()) {
            // Other files do not affect the result, so their gaps are not reported.
            diagnostics.broken_parents += history.broken_parents;
            diagnostics.unsupported_edits += history.unsupported_edits;
            scan.sessions += 1;
            if let Some(sources) = &mut sources {
                sources.insert(alias, file.relative);
            }
        }
    }
    let mut elements = collector.elements;
    // Stable, so ties stay in file and line order.
    elements.sort_by_key(|e| std::cmp::Reverse((e.byte_requests, e.appearances)));
    diagnostics.undated_requests = collector.undated;
    diagnostics.partial_elements = elements.iter().filter(|e| e.partial).count();
    Ok(ExposureReport {
        schema_version: 1,
        window: selection.window,
        method: "sessionReplay",
        estimator_version: ESTIMATOR_VERSION,
        unit: "utf8ByteRequests",
        scan,
        requests: collector.requests,
        total_byte_requests: elements.iter().filter_map(|e| e.byte_requests).sum(),
        by_source: by_source(&elements),
        elements,
        agreement: agreement(collector.totals),
        diagnostics,
        sources,
    })
}
