use std::collections::BTreeMap;

use halbrand_anor::{
    AssessmentState, FeatureView, InputMode, ObservationRecord, QualityFlag, SourceGranularity,
    ViewDescriptor,
};
use halbrand_ithil::{ReplaySegment, ReplaySummary};
use halbrand_math::{entropy, median};

use crate::batch::FeatureRow;
use crate::error::{GilError, GilResult};
use crate::options::ExtractOptions;
use crate::view::{describe, ViewKind};

/// One view with settings that have been checked, ready to measure any number of trials.
#[derive(Debug, Clone)]
pub struct Extractor {
    view: ViewKind,
    options: ExtractOptions,
    descriptor: ViewDescriptor,
}

/// Extracts one view from one replayed trial.
pub fn extract_view(
    replay: &ReplaySummary,
    view: ViewKind,
    options: &ExtractOptions,
) -> GilResult<FeatureView> {
    Extractor::new(view, options)?.view(replay)
}

impl Extractor {
    /// Checks the settings of a view.
    pub fn new(view: ViewKind, options: &ExtractOptions) -> GilResult<Self> {
        options.validate()?;
        if view == ViewKind::NgramsV1 && options.vocabulary.len() > 16 {
            return Err(GilError::InvalidConfig {
                detail: "ngrams_v1 supports at most 16 vocabulary actions".to_string(),
            });
        }
        Ok(Self {
            view,
            options: options.clone(),
            descriptor: describe(view, options),
        })
    }

    /// The names and the units of the numbers.
    pub fn descriptor(&self) -> &ViewDescriptor {
        &self.descriptor
    }

    /// The numbers with their names and units, for a single trial.
    pub fn view(&self, replay: &ReplaySummary) -> GilResult<FeatureView> {
        let row = self.row(replay)?;
        Ok(FeatureView {
            trial_id: row.trial_id,
            cutoff_ms: replay.cutoff_ms,
            view_name: self.descriptor.name.clone(),
            view_revision: self.descriptor.revision.clone(),
            feature_names: self.descriptor.feature_names.clone(),
            units: self.descriptor.units.clone(),
            values: row.values,
            validity_mask: row.validity_mask,
            coverage: row.coverage,
            state: row.state,
            reason: row.reason,
            exact_key: row.exact_key,
            input_key: row.input_key,
            available_at_ms: row.available_at_ms,
        })
    }

    /// The numbers alone, in the order of the descriptor.
    pub fn row(&self, replay: &ReplaySummary) -> GilResult<FeatureRow> {
        if replay.source_granularity == SourceGranularity::SummaryOnly
            && self.view.requires_adjacency()
        {
            return Err(GilError::SummaryOnlyForbidsAdjacency {
                view: self.view.canonical_name().to_string(),
            });
        }
        let options = &self.options;
        let found = match self.view {
            ViewKind::CountsV1 => counts(replay, options),
            ViewKind::CountsBitV1 => counts_and_second_action(replay, options),
            ViewKind::OrderV1 => order(replay, options),
            ViewKind::PathV1 => path(replay, options),
            ViewKind::TimingV1 => timing(replay, options),
            ViewKind::PointerV1 => pointer(replay, options),
            ViewKind::ScrollV1 => scroll(replay, options, &self.descriptor.supported_input_modes),
            ViewKind::TypingV1 => typing(replay, options),
            ViewKind::RhythmV1 => rhythm(replay, options),
            ViewKind::NgramsV1 => ngrams(replay, options),
            ViewKind::TrajectoryV1 => trajectory(replay, options),
        };
        Ok(found.into_row(replay))
    }
}

/// Why a view has no result for a trial.
struct Silence {
    state: AssessmentState,
    reason: String,
}

fn insufficient(reason: impl Into<String>) -> Silence {
    Silence {
        state: AssessmentState::Insufficient,
        reason: reason.into(),
    }
}

fn unsupported(reason: &str) -> Silence {
    Silence {
        state: AssessmentState::Unsupported,
        reason: reason.to_string(),
    }
}

/// What a view measured in one trial. A masked column has no value.
struct Found {
    columns: Vec<Option<f64>>,
    /// The readable key of the evidence, or why there is none.
    key: Result<String, Silence>,
}

impl Found {
    fn into_row(self, replay: &ReplaySummary) -> FeatureRow {
        let (exact_key, silence) = match self.key {
            Ok(key) => (Some(key), None),
            Err(silence) => (None, Some(silence)),
        };
        let (mut state, mut reason) = match silence {
            Some(silence) => (silence.state, Some(silence.reason)),
            None => (AssessmentState::Issued, None),
        };
        if replay.state == AssessmentState::Degraded {
            state = AssessmentState::Degraded;
            reason = replay.degraded_reason.clone().or(reason);
        }
        let valid = self.columns.iter().flatten().count();
        FeatureRow {
            trial_id: replay.trial_id.clone(),
            coverage: valid as f64 / self.columns.len() as f64,
            input_key: Some(input_key(&self.columns)),
            validity_mask: self.columns.iter().map(Option::is_some).collect(),
            values: self.columns.iter().map(|c| c.unwrap_or(0.0)).collect(),
            state,
            reason,
            exact_key,
            available_at_ms: replay.max_available_ms,
        }
    }
}

/// Exact key over what a vector model receives: every valid value, with masked columns as `_`.
///
/// `f64` display output round-trips, so two keys are equal only when the values are equal.
fn input_key(columns: &[Option<f64>]) -> String {
    columns
        .iter()
        .map(|c| c.map_or_else(|| "_".to_string(), |v| v.to_string()))
        .collect::<Vec<_>>()
        .join(",")
}

/// The uninterrupted runs of events in all streams.
fn runs(replay: &ReplaySummary) -> impl Iterator<Item = &ReplaySegment> {
    replay.streams.values().flat_map(|s| &s.segments)
}

/// Time from one event to a later one, or `None` if the clock ran backwards in between.
fn gap_ms(from: &ObservationRecord, to: &ObservationRecord) -> Option<i64> {
    let gap = match (from.device_ms, to.device_ms) {
        // Converted times are estimates. The device's own clock measured the gap itself.
        (Some(from), Some(to)) => to - from,
        _ => to.occurred_ms - from.occurred_ms,
    };
    (gap >= 0).then_some(gap)
}

fn counts(replay: &ReplaySummary, options: &ExtractOptions) -> Found {
    let mut by_kind: BTreeMap<&str, usize> = BTreeMap::new();
    for event in runs(replay).flat_map(|r| &r.events) {
        *by_kind.entry(&event.event_kind).or_default() += 1;
    }
    let total: usize = by_kind.values().sum();
    let listed: Vec<usize> = options
        .vocabulary
        .iter()
        .map(|kind| by_kind.get(kind.as_str()).copied().unwrap_or(0))
        .collect();
    let columns = listed
        .iter()
        .chain([&total])
        .map(|&n| (total > 0).then_some(n as f64))
        .collect();
    if total == 0 {
        let key = Err(insufficient("no_visible_events_at_cutoff"));
        return Found { columns, key };
    }

    let mut key: Vec<String> = options
        .vocabulary
        .iter()
        .zip(&listed)
        .map(|(kind, n)| format!("{kind}={n}"))
        .collect();
    // The model sees the total, so the key must also count events outside the vocabulary.
    let unlisted = total - listed.iter().sum::<usize>();
    if unlisted > 0 {
        key.push(format!("(unlisted)={unlisted}"));
    }
    Found {
        columns,
        key: Ok(key.join(",")),
    }
}

fn counts_and_second_action(replay: &ReplaySummary, options: &ExtractOptions) -> Found {
    let mut found = counts(replay, options);
    let hit = second_action(replay).map(|kind| kind == options.bit_target_kind);
    found.columns.push(hit.map(|hit| f64::from(u8::from(hit))));
    found.key = found.key.map(|key| match hit {
        Some(true) => key + "|1",
        Some(false) => key + "|0",
        None => key + "|?",
    });
    found
}

/// The second action of a trial, if the recording says for certain which one it was.
fn second_action(replay: &ReplaySummary) -> Option<&str> {
    let mut streams = replay.streams.values();
    let (Some(stream), None) = (streams.next(), streams.next()) else {
        // Nothing orders the events of one stream against those of another.
        return None;
    };
    let start = &stream.segments.first()?.events;
    let gap_before_start = stream.gaps.iter().any(|g| g.observed_seq <= start[0].seq);
    if gap_before_start {
        return None;
    }
    start.get(1).map(|event| event.event_kind.as_str())
}

/// How often each action came right before each other one, and the actions themselves.
struct Transitions {
    columns: Vec<Option<f64>>,
    pairs: usize,
    actions: usize,
    key: String,
}

fn transitions(
    replay: &ReplaySummary,
    options: &ExtractOptions,
    include: fn(&str) -> bool,
) -> Transitions {
    let mut times: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    let mut pairs = 0;
    let mut actions = 0;
    let mut streams: Vec<(i64, Vec<String>)> = Vec::new();
    for stream in replay.streams.values() {
        let mut written = Vec::new();
        for run in &stream.segments {
            let kinds: Vec<&str> = run
                .events
                .iter()
                .map(|e| e.event_kind.as_str())
                .filter(|kind| include(kind))
                .collect();
            for pair in kinds.windows(2) {
                *times.entry((pair[0], pair[1])).or_default() += 1;
                pairs += 1;
            }
            actions += kinds.len();
            if !kinds.is_empty() {
                written.push(kinds.join(">"));
            }
        }
        if let Some(first) = stream.segments.first().and_then(|run| run.events.first()) {
            streams.push((first.occurred_ms, written));
        }
    }
    // Streams follow each other in the order they started. Their names may be random.
    streams.sort();
    let key = streams.into_iter().flat_map(|(_, written)| written);

    let columns = options
        .vocabulary
        .iter()
        .flat_map(|a| options.vocabulary.iter().map(move |b| (a, b)))
        .map(|(a, b)| {
            let n = times.get(&(a.as_str(), b.as_str())).copied().unwrap_or(0);
            (pairs > 0).then_some(n as f64)
        })
        .collect();
    Transitions {
        columns,
        pairs,
        actions,
        key: key.collect::<Vec<_>>().join("||"),
    }
}

impl Transitions {
    fn found(mut self, sufficient: bool) -> Found {
        let count_is_known = sufficient || self.pairs > 0;
        self.columns
            .push(count_is_known.then_some(self.pairs as f64));
        Found {
            columns: self.columns,
            key: if sufficient {
                Ok(self.key)
            } else {
                Err(insufficient("insufficient_uninterrupted_actions"))
            },
        }
    }
}

fn order(replay: &ReplaySummary, options: &ExtractOptions) -> Found {
    let seen = transitions(replay, options, |_| true);
    let sufficient = seen.actions > 0;
    seen.found(sufficient)
}

/// Like `order`, but without `point` events, and only for a recording without any gap.
fn path(replay: &ReplaySummary, options: &ExtractOptions) -> Found {
    let seen = transitions(replay, options, |kind| kind != "point");
    let sufficient = !replay.has_discontinuity() && seen.actions >= options.min_path_actions;
    seen.found(sufficient)
}

fn timing(replay: &ReplaySummary, options: &ExtractOptions) -> Found {
    let gaps: Vec<f64> = runs(replay)
        .flat_map(|run| run.events.windows(2))
        .filter_map(|pair| Some(gap_ms(&pair[0], &pair[1])? as f64))
        .collect();
    let n = gaps.len();
    let median = median(&gaps).filter(|_| n >= options.min_timing_pairs);
    let minimum = options.min_timing_pairs;
    Found {
        columns: vec![median, Some(n as f64)],
        key: match median {
            Some(median) => Ok(format!("med={median}|n={n}")),
            None => Err(insufficient(format!("valid_pairs_{n}_below_min_{minimum}"))),
        },
    }
}

/// One uninterrupted pointer movement.
#[derive(Default)]
struct PointerPath {
    dx: f64,
    dy: f64,
    travelled: f64,
}

fn length(x: f64, y: f64) -> f64 {
    (x * x + y * y).sqrt()
}

impl PointerPath {
    fn add(&mut self, dx: f64, dy: f64) {
        self.dx += dx;
        self.dy += dy;
        self.travelled += length(dx, dy);
    }

    /// Net distance over travelled distance, or `None` if the pointer did not move.
    fn efficiency(&self) -> Option<f64> {
        (self.travelled > 1e-9).then(|| (length(self.dx, self.dy) / self.travelled).min(1.0))
    }
}

fn pointer(replay: &ReplaySummary, options: &ExtractOptions) -> Found {
    let mut other_mode_seen = false;
    let mut efficiencies: Vec<f64> = Vec::new();
    for run in runs(replay) {
        let mut path = PointerPath::default();
        for event in run.events.iter().filter(|e| e.event_kind == "pointer_move") {
            if !options.allowed_pointer_modes.contains(&event.input_mode) {
                other_mode_seen = true;
                efficiencies.extend(std::mem::take(&mut path).efficiency());
            } else if let (Some(dx), Some(dy)) = (event.dx, event.dy) {
                path.add(dx, dy);
            }
        }
        efficiencies.extend(path.efficiency());
    }

    let n = efficiencies.len();
    if n == 0 {
        return Found {
            columns: vec![None, None],
            key: Err(if other_mode_seen {
                unsupported("unsupported_pointer_input_mode")
            } else {
                insufficient("no_nonzero_pointer_paths")
            }),
        };
    }
    // Adding in order of size keeps the last digit independent of the names of the streams.
    efficiencies.sort_by(f64::total_cmp);
    let mean = efficiencies.iter().sum::<f64>() / n as f64;
    Found {
        columns: vec![Some(mean), Some(n as f64)],
        key: Ok(format!("eff={mean}|segs={n}")),
    }
}

fn scroll(replay: &ReplaySummary, options: &ExtractOptions, modes: &[InputMode]) -> Found {
    let mut other_mode_seen = false;
    let mut pairs = 0usize;
    let mut reversals = 0usize;
    for run in runs(replay) {
        let mut previous: Option<(&ObservationRecord, f64)> = None;
        for event in run.events.iter().filter(|e| e.event_kind == "scroll") {
            if !modes.contains(&event.input_mode) {
                other_mode_seen = true;
                previous = None;
                continue;
            }
            let Some(delta) = event.value.filter(|delta| delta.abs() > 1e-12) else {
                continue;
            };
            if let Some((earlier, earlier_delta)) = previous {
                if gap_ms(earlier, event).is_some_and(|gap| gap <= options.scroll_burst_pause_ms) {
                    pairs += 1;
                    reversals += usize::from((earlier_delta > 0.0) != (delta > 0.0));
                }
            }
            previous = Some((event, delta));
        }
    }

    let reversed = (pairs > 0).then_some(reversals as f64 / pairs as f64);
    Found {
        columns: vec![reversed, Some(pairs as f64)],
        key: match reversed {
            Some(reversed) => Ok(format!("rev={reversed}|pairs={pairs}")),
            None if other_mode_seen => Err(unsupported("unsupported_scroll_input_mode")),
            None => Err(insufficient("single_or_zero_scroll_deltas_in_burst")),
        },
    }
}

fn typing(replay: &ReplaySummary, options: &ExtractOptions) -> Found {
    let mut other_mode_seen = false;
    let mut gaps: Vec<f64> = Vec::new();
    for run in runs(replay) {
        let mut previous: Option<&ObservationRecord> = None;
        for event in run.events.iter().filter(|e| e.event_kind == "key_press") {
            let not_typed = event.quality_flags.iter().any(|flag| {
                matches!(
                    flag,
                    QualityFlag::AutomatedInsert | QualityFlag::CompositionSpan
                )
            });
            let other_mode = !options.allowed_typing_modes.contains(&event.input_mode);
            if not_typed || other_mode {
                other_mode_seen |= !not_typed;
                previous = None;
                continue;
            }
            let gap = previous.and_then(|earlier| gap_ms(earlier, event));
            gaps.extend(gap.map(|gap| gap as f64));
            previous = Some(event);
        }
    }

    let n = gaps.len();
    let minimum = options.min_timing_pairs;
    let median = median(&gaps).filter(|_| n >= minimum);
    Found {
        columns: vec![median, Some(n as f64)],
        key: match median {
            Some(median) => Ok(format!("key_med={median}|n={n}")),
            None if other_mode_seen => Err(unsupported("unsupported_typing_input_mode")),
            None => Err(insufficient(format!(
                "valid_key_pairs_{n}_below_min_{minimum}"
            ))),
        },
    }
}

fn rhythm(replay: &ReplaySummary, options: &ExtractOptions) -> Found {
    let vocab = &options.vocabulary;
    let visible = replay.visible_events();
    let total = visible.len();
    if total == 0 {
        return Found {
            columns: vec![None; vocab.len() * 3 + 5],
            key: Err(insufficient("no_visible_events_at_cutoff")),
        };
    }

    let mut kind_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for ev in &visible {
        *kind_counts.entry(ev.event_kind.as_str()).or_insert(0) += 1;
    }

    let mut first_pos: BTreeMap<&str, f64> = BTreeMap::new();
    let mut max_run: BTreeMap<&str, usize> = BTreeMap::new();
    let mut trans_counts: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    let mut streak_count = 0usize;
    let mut streak_total_len = 0usize;

    for run in runs(replay) {
        let seg_denom = run.events.len().saturating_sub(1).max(1) as f64;
        let mut prev: Option<&str> = None;
        let mut current_streak = 0usize;
        for (idx, ev) in run.events.iter().enumerate() {
            let kind = ev.event_kind.as_str();
            let rel = idx as f64 / seg_denom;
            first_pos
                .entry(kind)
                .and_modify(|best| *best = best.min(rel))
                .or_insert(rel);
            if let Some(earlier) = prev {
                *trans_counts.entry((earlier, kind)).or_insert(0) += 1;
                if earlier == kind {
                    current_streak += 1;
                } else {
                    streak_count += 1;
                    streak_total_len += current_streak;
                    let entry = max_run.entry(earlier).or_insert(0);
                    *entry = (*entry).max(current_streak);
                    current_streak = 1;
                }
            } else {
                current_streak = 1;
            }
            prev = Some(kind);
        }
        if let Some(last) = prev {
            streak_count += 1;
            streak_total_len += current_streak;
            let entry = max_run.entry(last).or_insert(0);
            *entry = (*entry).max(current_streak);
        }
    }

    let action_ent = entropy(&kind_counts.values().copied().collect::<Vec<_>>());
    let trans_ent = entropy(&trans_counts.values().copied().collect::<Vec<_>>());
    let mean_rl = if streak_count > 0 {
        streak_total_len as f64 / streak_count as f64
    } else {
        0.0
    };

    let mut cols = Vec::with_capacity(vocab.len() * 3 + 5);
    for a in vocab {
        let count = *kind_counts.get(a.as_str()).unwrap_or(&0);
        let share = count as f64 / total as f64;
        let mr = *max_run.get(a.as_str()).unwrap_or(&0) as f64;
        let fp = *first_pos.get(a.as_str()).unwrap_or(&1.0);
        cols.push(Some(share));
        cols.push(Some(mr));
        cols.push(Some(fp));
    }
    cols.push(Some(action_ent));
    cols.push(Some(trans_ent));
    cols.push(Some(mean_rl));
    cols.push(Some(kind_counts.len() as f64));
    cols.push(Some(total as f64));

    let key = format!("rhythm|ent={action_ent:.4}|tent={trans_ent:.4}|mrl={mean_rl:.4}|n={total}");
    Found {
        columns: cols,
        key: Ok(key),
    }
}

fn ngrams(replay: &ReplaySummary, options: &ExtractOptions) -> Found {
    let vocab = &options.vocabulary;
    let mut triples: BTreeMap<(&str, &str, &str), usize> = BTreeMap::new();
    let mut eligible = 0usize;

    for run in runs(replay) {
        for win in run.events.windows(3) {
            let key = (
                win[0].event_kind.as_str(),
                win[1].event_kind.as_str(),
                win[2].event_kind.as_str(),
            );
            *triples.entry(key).or_insert(0) += 1;
            eligible += 1;
        }
    }

    if eligible == 0 {
        let mut cols = vec![None; vocab.len().pow(3)];
        cols.push(Some(0.0));
        return Found {
            columns: cols,
            key: Err(insufficient("no_valid_triples_in_segments")),
        };
    }

    let mut cols = Vec::with_capacity(vocab.len().pow(3) + 1);
    let mut key_parts = Vec::new();
    for a in vocab {
        for b in vocab {
            for c in vocab {
                let count = *triples
                    .get(&(a.as_str(), b.as_str(), c.as_str()))
                    .unwrap_or(&0);
                cols.push(Some(count as f64));
                if count > 0 {
                    key_parts.push(format!("{a}>{b}>{c}={count}"));
                }
            }
        }
    }
    cols.push(Some(eligible as f64));
    let exact = format!("tri|n={eligible}|{}", key_parts.join(","));
    Found {
        columns: cols,
        key: Ok(exact),
    }
}

fn trajectory(replay: &ReplaySummary, options: &ExtractOptions) -> Found {
    let vocab = &options.vocabulary;
    let total = replay.visible_events().len();
    if total == 0 {
        return Found {
            columns: vec![None; vocab.len() * 4 + 1],
            key: Err(insufficient("no_visible_events_at_cutoff")),
        };
    }
    if total < 4 {
        let mut cols = vec![None; vocab.len() * 4];
        cols.push(Some(total as f64));
        return Found {
            columns: cols,
            key: Err(insufficient("fewer_than_four_events")),
        };
    }

    let mut q_totals = [0usize; 4];
    let mut q_counts: [BTreeMap<&str, usize>; 4] = Default::default();
    for run in runs(replay) {
        let seg_len = run.events.len();
        if seg_len == 0 {
            continue;
        }
        for (idx, ev) in run.events.iter().enumerate() {
            let q = ((idx * 4) / seg_len).min(3);
            q_totals[q] += 1;
            *q_counts[q].entry(ev.event_kind.as_str()).or_insert(0) += 1;
        }
    }

    let mut cols = Vec::with_capacity(vocab.len() * 4 + 1);
    let mut key_parts = Vec::new();
    for q in 0..4 {
        let qn = q_totals[q];
        for a in vocab {
            let share = if qn > 0 {
                *q_counts[q].get(a.as_str()).unwrap_or(&0) as f64 / qn as f64
            } else {
                0.0
            };
            cols.push(Some(share));
            if share > 0.0 {
                key_parts.push(format!("q{}{a}={share:.3}", q + 1));
            }
        }
    }
    cols.push(Some(total as f64));
    Found {
        columns: cols,
        key: Ok(format!("traj|n={total}|{}", key_parts.join(","))),
    }
}
