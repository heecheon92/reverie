//! Context and cost per recorded model request. docs/observe.md defines the terms.
use crate::{
    ContextStats, CostMeasure, Group, GroupBy, Groups, InputError, RequestStats, Requests, Window,
    iso,
};
use chrono::DateTime;
use indexmap::IndexMap;
use std::cmp::Reverse;

pub(crate) struct Request {
    pub time: Option<i64>,
    /// None for an assistant message, the purpose family for a side request.
    pub purpose: Option<&'static str>,
    /// Input, cache read and cache write tokens. None when not measured.
    pub context: Option<u64>,
    pub cost: Option<f64>,
    /// Kept only when grouping by model.
    pub model: Option<String>,
}

/// Every selected record with the number of the session it belongs to.
#[derive(Default)]
pub(crate) struct Log {
    pub requests: Vec<(usize, Request)>,
    pub compactions: Vec<(usize, Option<i64>)>,
}

// Purposes come from the trace, so only names OMP itself defines may reach a report.
const PURPOSES: &[&str] = &[
    "auto-graph",
    "auto-parallel",
    "auto-thinking",
    "branch-summary",
    "btw",
    "cache-warm",
    "commit",
    "compaction",
    "completion",
    "composer-prediction",
    "discarded-turn",
    "edit-repair",
    "find",
    "image-describe",
    "image-gen",
    "image-question",
    "job-caption",
    "job-widget",
    "judge",
    "judge_batch",
    "magic-edit",
    "mcp-namespace-hint",
    "memory",
    "memory-relevance",
    "omfg",
    "recap",
    "sharpshooter",
    "skill-description",
    "speech-rewrite",
    "stream-retry",
    "task-completion-probe",
    "task-label",
    "title",
    "title-drift",
    "ttsr",
    "unexpected-stop",
    "web-search",
];

/// Drop a detail suffix such as `compaction:remote`. Unknown names become `other`.
pub(crate) fn purpose(raw: Option<&str>) -> &'static str {
    let family = raw.map(|s| s.split_once(':').map_or(s, |(family, _)| family));
    PURPOSES
        .iter()
        .find(|known| Some(**known) == family)
        .copied()
        .unwrap_or("other")
}

fn stats<'a>(requests: impl Iterator<Item = &'a Request>, threshold: Option<u64>) -> RequestStats {
    let mut count = 0;
    let mut cost = CostMeasure::default();
    let mut sizes = Vec::new();
    for request in requests {
        count += 1;
        cost.add(request.cost);
        sizes.extend(request.context);
    }
    sizes.sort_unstable();
    // Nearest rank: the smallest observed value with at least p% of values at or below it.
    let rank = |p: usize| sizes[(sizes.len() * p).div_ceil(100) - 1];
    let context = (!sizes.is_empty()).then(|| ContextStats {
        sum: sizes.iter().map(|n| u128::from(*n)).sum(),
        p50: rank(50),
        p90: rank(90),
        p95: rank(95),
        max: rank(100),
        over_threshold: threshold.map(|t| sizes.len() - sizes.partition_point(|n| *n <= t)),
    });
    RequestStats {
        requests: count,
        measured: sizes.len(),
        context,
        recorded_cost: cost.rounded(),
    }
}

impl Log {
    pub fn summarize(&self, threshold: Option<u64>) -> Requests {
        let all = || self.requests.iter().map(|(_, r)| r);
        let mut purposes: IndexMap<&'static str, Vec<&Request>> = IndexMap::new();
        for request in all() {
            if let Some(purpose) = request.purpose {
                purposes.entry(purpose).or_default().push(request);
            }
        }
        purposes.sort_by(|a, x, b, y| y.len().cmp(&x.len()).then(a.cmp(b)));
        Requests {
            context_threshold: threshold,
            main: stats(all().filter(|r| r.purpose.is_none()), threshold),
            side: stats(all().filter(|r| r.purpose.is_some()), threshold),
            side_by_purpose: purposes
                .into_iter()
                .map(|(purpose, list)| (purpose, stats(list.into_iter(), threshold)))
                .collect(),
            compactions: self.compactions.len(),
        }
    }

    /// Weeks are seven-day periods counted back from `end`, clipped to `start`.
    pub fn group(
        &self,
        by: &[GroupBy],
        threshold: Option<u64>,
        start: Option<i64>,
        end: i64,
    ) -> Result<Groups, InputError> {
        const WEEK: i64 = 7 * 86_400_000;
        #[derive(Clone, PartialEq, Eq, Hash)]
        struct Key<'a> {
            week: Option<i64>,
            session: Option<usize>,
            model: Option<&'a str>,
        }
        #[derive(Default)]
        struct Members<'a> {
            main: Vec<&'a Request>,
            side: Vec<&'a Request>,
            compactions: usize,
        }
        let has = |dimension| by.contains(&dimension);
        // None when a record has no usable place on the timeline.
        let key = |session, time: Option<i64>, model| {
            let week = if has(GroupBy::Week) {
                let age = end.checked_sub(time?).filter(|age| *age >= 0)?;
                // The oldest instant of a window belongs to its last full week.
                let week = (age - 1).max(0) / WEEK;
                DateTime::from_timestamp_millis(end.checked_sub((week + 1) * WEEK)?)?;
                Some(week)
            } else {
                None
            };
            Some(Key {
                week,
                session: has(GroupBy::Session).then_some(session),
                model,
            })
        };
        let models = has(GroupBy::Model);
        let mut groups: IndexMap<Key, Members> = IndexMap::new();
        let mut ungrouped = 0;
        for (session, request) in &self.requests {
            let model = models.then(|| request.model.as_deref().unwrap_or("unknown"));
            let Some(key) = key(*session, request.time, model) else {
                ungrouped += 1;
                continue;
            };
            let members = groups.entry(key).or_default();
            if request.purpose.is_none() {
                members.main.push(request);
            } else {
                members.side.push(request);
            }
        }
        // A compaction entry names no model, so it cannot be split by one.
        if !models {
            for (session, time) in &self.compactions {
                match key(*session, *time, None) {
                    Some(key) => groups.entry(key).or_default().compactions += 1,
                    None => ungrouped += 1,
                }
            }
        }
        let order = |k: &Key, m: &Members| {
            (
                Reverse(k.week),
                Reverse(m.main.len()),
                Reverse(m.side.len()),
                k.session,
                k.model.map(str::to_owned),
            )
        };
        groups.sort_by(|a, x, b, y| order(a, x).cmp(&order(b, y)));
        let rows = groups
            .into_iter()
            .map(|(key, members)| {
                let week = match key.week {
                    Some(week) => {
                        let from = end - (week + 1) * WEEK;
                        Some(Window {
                            from: iso(start.map_or(from, |start| from.max(start)))?,
                            to: iso(end - week * WEEK)?,
                        })
                    }
                    None => None,
                };
                Ok(Group {
                    week,
                    session: key.session.map(|n| format!("S{n}")),
                    model: key.model.map(str::to_owned),
                    main: stats(members.main.into_iter(), threshold),
                    side: stats(members.side.into_iter(), threshold),
                    compactions: (!models).then_some(members.compactions),
                })
            })
            .collect::<Result<_, InputError>>()?;
        Ok(Groups {
            by: by.to_vec(),
            ungrouped,
            rows,
        })
    }
}
