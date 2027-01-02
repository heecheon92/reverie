//! Context and cost per recorded model request. docs/observe.md defines the terms.
use crate::{
    ContextStats, CostMeasure, FirstEdit, Group, GroupBy, Groups, InputError, Period, RequestStats,
    Requests, Subagents, Typical, Window, iso,
    session::{Compaction, CostTotal, Request, Session, Start},
};
use chrono::DateTime;
use indexmap::IndexMap;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashSet},
    ops::RangeInclusive,
};

/// Every selected record with the number of the session it belongs to.
#[derive(Default)]
pub(crate) struct Log {
    pub requests: Vec<(usize, Option<i64>, Request)>,
    pub compactions: Vec<(usize, Compaction)>,
    /// Running totals, or what each one added once `settle_costs` has run.
    pub costs: Vec<(usize, CostTotal)>,
    /// None when the selected sessions have no subagent files.
    pub subagents: Option<Vec<SubagentRequest>>,
    /// How subagents began, with the selected session at the top of the tree.
    pub starts: Vec<(usize, Start)>,
}

pub(crate) struct SubagentRequest {
    /// The selected session at the top of the tree.
    pub session: usize,
    /// Tells subagents apart. Never shown.
    pub agent: usize,
    pub time: Option<i64>,
    pub request: Request,
}

/// Nearest rank: the smallest observed value with at least p% of values at or below it.
fn rank(sorted: &[u64], p: usize) -> u64 {
    sorted[(sorted.len() * p).div_ceil(100) - 1]
}

fn typical(values: impl Iterator<Item = u64>) -> Option<Typical> {
    let mut values: Vec<_> = values.collect();
    values.sort_unstable();
    (!values.is_empty()).then(|| Typical {
        measured: values.len(),
        p50: rank(&values, 50),
        p90: rank(&values, 90),
    })
}

fn first_edit(starts: &[&Start]) -> Option<FirstEdit> {
    let edited = || starts.iter().filter(|s| s.edited);
    (!starts.is_empty()).then(|| FirstEdit {
        started: starts.len(),
        edited: edited().count(),
        calls: typical(edited().map(|s| s.calls)),
        lookups: typical(edited().map(|s| s.lookups)),
        context: typical(edited().filter_map(|s| s.context)),
    })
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
    let context = (!sizes.is_empty()).then(|| ContextStats {
        sum: sizes.iter().map(|n| u128::from(*n)).sum(),
        p50: rank(&sizes, 50),
        p90: rank(&sizes, 90),
        p95: rank(&sizes, 95),
        max: rank(&sizes, 100),
        over_threshold: threshold.map(|t| sizes.len() - sizes.partition_point(|n| *n <= t)),
    });
    RequestStats {
        requests: count,
        measured: sizes.len(),
        context,
        recorded_cost: cost,
    }
}

fn subagents(
    requests: &[&SubagentRequest],
    starts: &[&Start],
    threshold: Option<u64>,
) -> Subagents {
    let part = |side: bool| {
        let own = requests.iter().map(|r| &r.request);
        stats(own.filter(|r| r.purpose.is_some() == side), threshold)
    };
    Subagents {
        sessions: requests
            .iter()
            .map(|r| r.agent)
            .collect::<HashSet<_>>()
            .len(),
        conversation: part(false),
        side: part(true),
        first_edit: first_edit(starts),
    }
}

fn total(main: &RequestStats, side: &RequestStats, subagents: &Subagents) -> CostMeasure {
    [main, side, &subagents.conversation, &subagents.side]
        .iter()
        .fold(CostMeasure::default(), |sum, stats| {
            sum.merge(&stats.recorded_cost)
        })
}

/// Counts sessions, because one session saves many totals.
fn session_cost<'a>(costs: impl Iterator<Item = &'a (usize, CostTotal)>) -> Option<CostMeasure> {
    let mut sessions = BTreeMap::new();
    for (session, added) in costs {
        *sessions.entry(session).or_insert(0.0) += added.cost;
    }
    let mut measure = CostMeasure::default();
    for cost in sessions.values() {
        measure.add(Some(*cost));
    }
    (measure.reported > 0).then_some(measure)
}

impl Log {
    /// Replace each running total by what it added to the one before, wherever that
    /// was saved, then drop what was saved outside the window.
    pub fn settle_costs(&mut self, range: Option<&RangeInclusive<i64>>) {
        self.costs.sort_by(|(_, a), (_, b)| {
            let run = (a.run, &a.model).cmp(&(b.run, &b.model));
            // Of equal totals, the first one saved did the adding.
            let undated = |t: &CostTotal| (t.time.is_none(), t.time);
            run.then(a.cost.total_cmp(&b.cost))
                .then(undated(a).cmp(&undated(b)))
        });
        for run in self
            .costs
            .chunk_by_mut(|(_, a), (_, b)| a.run == b.run && a.model == b.model)
        {
            let mut before = 0.0;
            for (_, total) in run {
                let cost = total.cost;
                total.cost -= before;
                before = cost;
            }
        }
        self.costs.retain(|(_, added)| {
            added.cost > 0.0
                && range.is_none_or(|r| added.time.is_some_and(|time| r.contains(&time)))
        });
    }

    pub fn add_main(&mut self, number: usize, session: &mut Session) {
        self.requests.extend(
            session
                .records
                .iter_mut()
                .filter_map(|record| Some((number, record.time, record.request.take()?))),
        );
        self.compactions
            .extend(session.compactions.drain(..).map(|c| (number, c)));
        self.costs
            .extend(session.costs.drain(..).map(|c| (number, c)));
    }

    pub fn summarize(&self, threshold: Option<u64>) -> Requests {
        let all = || self.requests.iter().map(|(_, _, r)| r);
        let mut purposes: IndexMap<&'static str, Vec<&Request>> = IndexMap::new();
        for request in all() {
            if let Some(purpose) = request.purpose {
                purposes.entry(purpose).or_default().push(request);
            }
        }
        purposes.sort_by(|a, x, b, y| y.len().cmp(&x.len()).then(a.cmp(b)));
        let main = stats(all().filter(|r| r.purpose.is_none()), threshold);
        let side = stats(all().filter(|r| r.purpose.is_some()), threshold);
        let starts: Vec<_> = self.starts.iter().map(|(_, start)| start).collect();
        let subagents = self
            .subagents
            .as_ref()
            .map(|list| subagents(&list.iter().collect::<Vec<_>>(), &starts, threshold));
        Requests {
            context_threshold: threshold,
            total_cost: subagents.as_ref().map(|s| total(&main, &side, s)),
            subagents,
            main,
            side,
            side_by_purpose: purposes
                .into_iter()
                .map(|(purpose, list)| (purpose, stats(list.into_iter(), threshold)))
                .collect(),
            compactions: self.compactions.len(),
            session_cost: session_cost(self.costs.iter()),
        }
    }

    /// Weeks are seven-day periods counted back from `end`, clipped to `start`.
    pub fn group(
        &self,
        by: &[GroupBy],
        split: Option<i64>,
        threshold: Option<u64>,
        start: Option<i64>,
        end: i64,
    ) -> Result<Groups, InputError> {
        const WEEK: i64 = 7 * 86_400_000;
        #[derive(Clone, PartialEq, Eq, Hash)]
        struct Key<'a> {
            period: Option<Period>,
            week: Option<i64>,
            session: Option<usize>,
            model: Option<&'a str>,
        }
        #[derive(Default)]
        struct Members<'a> {
            main: Vec<&'a Request>,
            side: Vec<&'a Request>,
            compactions: usize,
            subagents: Vec<&'a SubagentRequest>,
            starts: Vec<&'a Start>,
            costs: Vec<&'a (usize, CostTotal)>,
        }
        let has = |dimension| by.contains(&dimension);
        // None when a record has no usable place on the timeline.
        let key = |session, time: Option<i64>, model| {
            let period = match split {
                Some(split) if time? < split => Some(Period::Before),
                Some(_) => Some(Period::After),
                None => None,
            };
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
                period,
                week,
                session: has(GroupBy::Session).then_some(session),
                model,
            })
        };
        let models = has(GroupBy::Model);
        let mut groups: IndexMap<Key, Members> = IndexMap::new();
        let mut ungrouped = 0;
        for (session, time, request) in &self.requests {
            let model = models.then(|| request.model.as_deref().unwrap_or("unknown"));
            let Some(key) = key(*session, *time, model) else {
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
        for entry in self.subagents.iter().flatten() {
            let request = &entry.request;
            let model = models.then(|| request.model.as_deref().unwrap_or("unknown"));
            match key(entry.session, entry.time, model) {
                Some(key) => groups.entry(key).or_default().subagents.push(entry),
                None => ungrouped += 1,
            }
        }
        // Its first request is already in a group or counted as ungrouped.
        for (session, start) in &self.starts {
            let model = models.then(|| start.model.as_deref().unwrap_or("unknown"));
            if let Some(key) = key(*session, start.time, model) {
                groups.entry(key).or_default().starts.push(start);
            }
        }
        for (session, compaction) in &self.compactions {
            let model = models.then(|| compaction.model.as_deref().unwrap_or("unknown"));
            match key(*session, compaction.time, model) {
                Some(key) => groups.entry(key).or_default().compactions += 1,
                None => ungrouped += 1,
            }
        }
        for entry in &self.costs {
            let (session, added) = entry;
            let model = models.then(|| added.model.as_deref().unwrap_or("unknown"));
            match key(*session, added.time, model) {
                Some(key) => groups.entry(key).or_default().costs.push(entry),
                None => ungrouped += 1,
            }
        }
        let order = |k: &Key, m: &Members| {
            (
                k.period,
                Reverse(k.week),
                Reverse(m.main.len()),
                Reverse(m.side.len()),
                Reverse(m.subagents.len()),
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
                let main = stats(members.main.into_iter(), threshold);
                let side = stats(members.side.into_iter(), threshold);
                let subagents = self
                    .subagents
                    .is_some()
                    .then(|| subagents(&members.subagents, &members.starts, threshold));
                Ok(Group {
                    period: key.period,
                    week,
                    session: key.session.map(|n| format!("S{n}")),
                    model: key.model.map(str::to_owned),
                    total_cost: subagents.as_ref().map(|s| total(&main, &side, s)),
                    subagents,
                    main,
                    side,
                    compactions: members.compactions,
                    session_cost: session_cost(members.costs.into_iter()),
                })
            })
            .collect::<Result<_, InputError>>()?;
        Ok(Groups {
            by: by.to_vec(),
            split_at: split.map(iso).transpose()?,
            ungrouped,
            rows,
        })
    }
}
