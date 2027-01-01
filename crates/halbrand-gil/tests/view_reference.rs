//! Every view of random recordings, checked against a slow version written straight from the rules.

use halbrand_anor::{
    AssessmentState, ClockDomain, FeatureView, InputMode, ObservationRecord, PhysicalUnit,
    QualityFlag, MAX_EXACT_INTEGER,
};
use halbrand_gil::{
    extract_view, ExtractOptions, ExtractRequest, Extraction, TrialEvents, ViewKind,
};
use halbrand_ithil::{replay_trial, to_server_clock, BatchClock, ReplayConfig, ReplaySummary};
use proptest::option::weighted;
use proptest::prelude::*;
use proptest::sample::select;

use InputMode::{Assisted, MouseKeyboard, Pen, Programmatic, Touch, Unknown};

/// What happened, before it has a place in a stream: name, mode, numbers and flag.
fn happening() -> impl Strategy<Value = ObservationRecord> {
    let kind = select(vec![
        "read",
        "open",
        "point",
        "wait",
        "other",
        "scroll",
        "scroll",
        "scroll",
        "key_press",
        "key_press",
        "key_press",
        "pointer_move",
        "pointer_move",
        "pointer_move",
    ]);
    let mode = prop_oneof![
        8 => Just(MouseKeyboard),
        1 => select(vec![Touch, Pen, Assisted, Programmatic, Unknown]),
    ];
    let largest = MAX_EXACT_INTEGER as f64;
    let number = || prop_oneof![1 => Just(0.0), 4 => -50.0..50.0, 1 => -largest..=largest];
    let numbers = (
        weighted(0.9, number()),
        weighted(0.9, number()),
        weighted(0.9, number()),
    );
    let flag = select(vec![
        QualityFlag::AutomatedInsert,
        QualityFlag::CompositionSpan,
        QualityFlag::CollectionGap,
    ]);
    (kind, mode, numbers, weighted(0.08, flag)).prop_map(
        |(kind, input_mode, (value, dx, dy), flag)| ObservationRecord {
            trial_id: "t".into(),
            stream_id: String::new(),
            seq: 0,
            event_kind: kind.into(),
            occurred_ms: 0,
            available_ms: 0,
            device_ms: None,
            clock_domain: ClockDomain::DeviceMonotonic,
            unit: PhysicalUnit::Count,
            value,
            dx,
            dy,
            segment_id: 0,
            input_mode,
            quality_flags: flag.into_iter().collect(),
            revision: 1,
        },
    )
}

/// One page on its device's clock. A step says how much later an event is, how long it took
/// to arrive, and how many were lost before it.
fn page(stream_id: &'static str) -> impl Strategy<Value = Vec<ObservationRecord>> {
    let lost = prop_oneof![12 => Just(0u64), 1 => 1..3u64];
    let step = prop_oneof![10 => 0..700i64, 1 => -300..0i64];
    let delay = prop_oneof![2 => Just(0i64), 1 => 0..900i64];
    let start = 0..2000i64;
    (
        start,
        prop::collection::vec((happening(), step, delay, lost), 0..25),
    )
        .prop_map(move |(start, steps)| {
            let (mut at, mut seq) = (start, 0);
            steps
                .into_iter()
                .map(|(event, step, delay, lost)| {
                    at = (at + step).max(0);
                    seq += 1 + lost;
                    ObservationRecord {
                        stream_id: stream_id.into(),
                        seq: seq - 1,
                        occurred_ms: at,
                        available_ms: at + delay,
                        ..event
                    }
                })
                .collect()
        })
}

fn recording() -> impl Strategy<Value = Vec<ObservationRecord>> {
    (
        page("main"),
        prop_oneof![2 => Just(vec![]), 1 => page("side")],
    )
        .prop_map(|(main, side)| [main, side].concat())
}

fn options() -> impl Strategy<Value = ExtractOptions> {
    let vocabulary = select(vec![
        vec!["read", "open", "point", "scroll", "wait"],
        vec!["open"],
        vec!["other", "key_press", "read"],
    ]);
    let modes = || {
        select(vec![
            vec![MouseKeyboard],
            vec![Touch, MouseKeyboard],
            vec![Programmatic],
        ])
    };
    (
        vocabulary,
        1..4usize,
        1..4usize,
        0..600i64,
        modes(),
        modes(),
    )
        .prop_map(
            |(
                vocabulary,
                min_timing_pairs,
                min_path_actions,
                scroll_burst_pause_ms,
                typing,
                pointer,
            )| {
                ExtractOptions {
                    bit_target_kind: vocabulary[0].into(),
                    vocabulary: vocabulary.into_iter().map(String::from).collect(),
                    min_timing_pairs,
                    min_path_actions,
                    scroll_burst_pause_ms,
                    allowed_typing_modes: typing,
                    allowed_pointer_modes: pointer,
                }
            },
        )
}

type Run = Vec<ObservationRecord>;

/// Values, readable key, and the state if there is no key.
type Expected = (Vec<Option<f64>>, Result<String, AssessmentState>);

fn of_kind(run: &Run, kind: &str) -> Run {
    run.iter()
        .filter(|e| e.event_kind == kind)
        .cloned()
        .collect()
}

fn time_between(a: &ObservationRecord, b: &ObservationRecord) -> i64 {
    match a.device_ms.zip(b.device_ms) {
        Some((earlier, later)) => later - earlier,
        None => b.occurred_ms - a.occurred_ms,
    }
}

fn reference(replay: &ReplaySummary, view: ViewKind, options: &ExtractOptions) -> Expected {
    let runs: Vec<Run> = replay
        .streams
        .values()
        .flat_map(|s| s.segments.iter().map(|run| run.events.clone()))
        .collect();
    match view {
        ViewKind::CountsV1 => counts(&runs, options),
        ViewKind::CountsBitV1 => {
            let (mut values, key) = counts(&runs, options);
            let second = replay.streams.values().next().and_then(|stream| {
                let whole = stream.gaps.iter().all(|gap| gap.observed_seq >= 2);
                let events = stream.segments.iter().flat_map(|run| &run.events);
                let start: Vec<_> = events.filter(|e| e.seq < 2).collect();
                let certain = replay.streams.len() == 1 && whole && start.len() == 2;
                certain.then(|| start[1].event_kind == options.bit_target_kind)
            });
            values.push(second.map(|hit| if hit { 1.0 } else { 0.0 }));
            let mark = second.map_or("|?", |hit| if hit { "|1" } else { "|0" });
            (values, key.map(|key| key + mark))
        }
        ViewKind::OrderV1 => {
            let known = !runs.is_empty();
            transitions(replay, options, |_| true, |_| known)
        }
        ViewKind::PathV1 => {
            let whole = replay.gaps.is_empty();
            let enough = |actions| whole && actions >= options.min_path_actions;
            transitions(replay, options, |kind| kind != "point", enough)
        }
        ViewKind::TimingV1 => median(&runs, options, "med", AssessmentState::Insufficient),
        ViewKind::TypingV1 => {
            let keys: Vec<Run> = runs.iter().map(|run| of_kind(run, "key_press")).collect();
            let inserted = |e: &ObservationRecord| {
                e.quality_flags.iter().any(|f| {
                    [QualityFlag::AutomatedInsert, QualityFlag::CompositionSpan].contains(f)
                })
            };
            let other =
                |e: &ObservationRecord| !options.allowed_typing_modes.contains(&e.input_mode);
            let typed: Vec<Run> = keys
                .iter()
                .flat_map(|run| run.split(|e| inserted(e) || other(e)))
                .map(<[_]>::to_vec)
                .collect();
            let unsupported = keys.iter().flatten().any(|e| !inserted(e) && other(e));
            median(&typed, options, "key_med", without_key(unsupported))
        }
        ViewKind::PointerV1 => pointer(&runs, options),
        ViewKind::ScrollV1 => scroll(&runs, options),
        ViewKind::RhythmV1 => rhythm(&runs, options),
        ViewKind::NgramsV1 => ngrams(&runs, options),
        ViewKind::TrajectoryV1 => trajectory(&runs, options),
    }
}

fn without_key(unsupported: bool) -> AssessmentState {
    if unsupported {
        AssessmentState::Unsupported
    } else {
        AssessmentState::Insufficient
    }
}

fn counts(runs: &[Run], options: &ExtractOptions) -> Expected {
    let kinds: Vec<&str> = runs
        .iter()
        .flatten()
        .map(|e| e.event_kind.as_str())
        .collect();
    if kinds.is_empty() {
        let values = vec![None; options.vocabulary.len() + 1];
        return (values, Err(AssessmentState::Insufficient));
    }
    let count = |word: &String| kinds.iter().filter(|kind| *kind == word).count();
    let mut values: Vec<_> = options
        .vocabulary
        .iter()
        .map(|w| Some(count(w) as f64))
        .collect();
    values.push(Some(kinds.len() as f64));
    let mut key: Vec<_> = options
        .vocabulary
        .iter()
        .map(|w| format!("{w}={}", count(w)))
        .collect();
    let unlisted = kinds
        .iter()
        .filter(|k| !options.vocabulary.contains(&k.to_string()))
        .count();
    if unlisted > 0 {
        key.push(format!("(unlisted)={unlisted}"));
    }
    (values, Ok(key.join(",")))
}

fn transitions(
    replay: &ReplaySummary,
    options: &ExtractOptions,
    counted: fn(&str) -> bool,
    enough: impl Fn(usize) -> bool,
) -> Expected {
    let mut streams: Vec<(i64, Vec<Vec<String>>)> = replay
        .streams
        .values()
        .filter(|s| s.total_visible_events > 0)
        .map(|s| {
            let runs = s.segments.iter().map(|run| {
                let kinds = run.events.iter().map(|e| e.event_kind.clone());
                kinds.filter(|k| counted(k)).collect::<Vec<_>>()
            });
            let runs = runs.filter(|run| !run.is_empty()).collect();
            (s.segments[0].events[0].occurred_ms, runs)
        })
        .collect();
    let text = |runs: &[Vec<String>]| runs.iter().map(|run| run.join(">")).collect::<Vec<_>>();
    streams.sort_by_key(|(start, runs)| (*start, text(runs)));
    let runs: Vec<Vec<String>> = streams.into_iter().flat_map(|(_, runs)| runs).collect();

    let mut pairs = Vec::new();
    for run in &runs {
        for i in 1..run.len() {
            pairs.push((&run[i - 1], &run[i]));
        }
    }
    let mut values = Vec::new();
    for a in &options.vocabulary {
        for b in &options.vocabulary {
            let n = pairs.iter().filter(|pair| **pair == (a, b)).count();
            values.push((!pairs.is_empty()).then_some(n as f64));
        }
    }
    let enough = enough(runs.iter().map(Vec::len).sum());
    values.push((enough || !pairs.is_empty()).then_some(pairs.len() as f64));
    let key = if enough {
        Ok(text(&runs).join("||"))
    } else {
        Err(AssessmentState::Insufficient)
    };
    (values, key)
}

fn median(runs: &[Run], options: &ExtractOptions, name: &str, silent: AssessmentState) -> Expected {
    let mut gaps = Vec::new();
    for run in runs {
        for i in 1..run.len() {
            gaps.push(time_between(&run[i - 1], &run[i]));
        }
    }
    gaps.retain(|gap| *gap >= 0);
    gaps.sort_unstable();
    let n = gaps.len();
    if n < options.min_timing_pairs {
        return (vec![None, Some(n as f64)], Err(silent));
    }
    let median = (gaps[(n - 1) / 2] + gaps[n / 2]) as f64 / 2.0;
    let key = format!("{name}={median}|n={n}");
    (vec![Some(median), Some(n as f64)], Ok(key))
}

fn pointer(runs: &[Run], options: &ExtractOptions) -> Expected {
    let moves: Vec<Run> = runs
        .iter()
        .map(|run| of_kind(run, "pointer_move"))
        .collect();
    let other = |e: &ObservationRecord| !options.allowed_pointer_modes.contains(&e.input_mode);
    let mut efficiencies = Vec::new();
    for path in moves.iter().flat_map(|run| run.split(other)) {
        let steps: Vec<(f64, f64)> = path.iter().filter_map(|e| e.dx.zip(e.dy)).collect();
        let (mut x, mut y, mut travelled) = (0.0, 0.0, 0.0);
        for (dx, dy) in steps {
            x += dx;
            y += dy;
            travelled += f64::sqrt(dx * dx + dy * dy);
        }
        let net = f64::sqrt(x * x + y * y);
        if travelled > 1e-9 {
            efficiencies.push(if net < travelled {
                net / travelled
            } else {
                1.0
            });
        }
    }
    if efficiencies.is_empty() {
        let unsupported = moves.iter().flatten().any(other);
        return (vec![None, None], Err(without_key(unsupported)));
    }
    efficiencies.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = efficiencies.len();
    let mean = efficiencies.into_iter().fold(0.0, |sum, e| sum + e) / n as f64;
    let key = format!("eff={mean}|segs={n}");
    (vec![Some(mean), Some(n as f64)], Ok(key))
}

fn scroll(runs: &[Run], options: &ExtractOptions) -> Expected {
    let scrolls: Vec<Run> = runs.iter().map(|run| of_kind(run, "scroll")).collect();
    let other = |e: &ObservationRecord| [Assisted, Unknown].contains(&e.input_mode);
    let (mut pairs, mut reversals) = (0, 0);
    for burst in scrolls.iter().flat_map(|run| run.split(other)) {
        let moved: Vec<_> = burst
            .iter()
            .filter(|e| e.value.unwrap_or(0.0) != 0.0)
            .collect();
        for i in 1..moved.len() {
            let gap = time_between(moved[i - 1], moved[i]);
            if gap >= 0 && gap <= options.scroll_burst_pause_ms {
                pairs += 1;
                let directions = [i - 1, i].map(|i| moved[i].value.unwrap().signum());
                reversals += i32::from(directions[0] != directions[1]);
            }
        }
    }
    if pairs == 0 {
        let unsupported = scrolls.iter().flatten().any(other);
        return (vec![None, Some(0.0)], Err(without_key(unsupported)));
    }
    let share = f64::from(reversals) / f64::from(pairs);
    let key = format!("rev={share}|pairs={pairs}");
    (vec![Some(share), Some(f64::from(pairs))], Ok(key))
}

fn rhythm(runs: &[Run], options: &ExtractOptions) -> Expected {
    use std::collections::BTreeMap;
    let vocab = &options.vocabulary;
    let all: Vec<&str> = runs
        .iter()
        .flatten()
        .map(|e| e.event_kind.as_str())
        .collect();
    let total = all.len();
    if total == 0 {
        return (
            vec![None; vocab.len() * 3 + 5],
            Err(AssessmentState::Insufficient),
        );
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for k in &all {
        *counts.entry(k).or_insert(0) += 1;
    }
    let mut first: BTreeMap<&str, f64> = BTreeMap::new();
    let mut max_run: BTreeMap<&str, usize> = BTreeMap::new();
    let mut trans: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    let (mut streaks, mut streak_sum) = (0usize, 0usize);
    for run in runs {
        let denom = run.len().saturating_sub(1).max(1) as f64;
        for (idx, ev) in run.iter().enumerate() {
            let rel = idx as f64 / denom;
            first
                .entry(ev.event_kind.as_str())
                .and_modify(|b| *b = b.min(rel))
                .or_insert(rel);
        }
        let mut i = 0;
        while i < run.len() {
            let k = run[i].event_kind.as_str();
            let mut j = i + 1;
            while j < run.len() && run[j].event_kind == k {
                j += 1;
            }
            let len = j - i;
            let entry = max_run.entry(k).or_insert(0);
            *entry = (*entry).max(len);
            streaks += 1;
            streak_sum += len;
            i = j;
        }
        for win in run.windows(2) {
            *trans
                .entry((win[0].event_kind.as_str(), win[1].event_kind.as_str()))
                .or_insert(0) += 1;
        }
    }
    let ent = halbrand_math::entropy(&counts.values().copied().collect::<Vec<_>>());
    let tent = halbrand_math::entropy(&trans.values().copied().collect::<Vec<_>>());
    let mrl = streak_sum as f64 / streaks as f64;
    let mut vals = Vec::new();
    for a in vocab {
        let c = *counts.get(a.as_str()).unwrap_or(&0);
        vals.push(Some(c as f64 / total as f64));
        vals.push(Some(*max_run.get(a.as_str()).unwrap_or(&0) as f64));
        vals.push(Some(*first.get(a.as_str()).unwrap_or(&1.0)));
    }
    vals.extend([
        Some(ent),
        Some(tent),
        Some(mrl),
        Some(counts.len() as f64),
        Some(total as f64),
    ]);
    let key = format!("rhythm|ent={ent:.4}|tent={tent:.4}|mrl={mrl:.4}|n={total}");
    (vals, Ok(key))
}

fn ngrams(runs: &[Run], options: &ExtractOptions) -> Expected {
    use std::collections::BTreeMap;
    let vocab = &options.vocabulary;
    let mut triples: BTreeMap<(&str, &str, &str), usize> = BTreeMap::new();
    let mut eligible = 0usize;
    for run in runs {
        for win in run.windows(3) {
            *triples
                .entry((
                    win[0].event_kind.as_str(),
                    win[1].event_kind.as_str(),
                    win[2].event_kind.as_str(),
                ))
                .or_insert(0) += 1;
            eligible += 1;
        }
    }
    if eligible == 0 {
        let mut vals = vec![None; vocab.len().pow(3)];
        vals.push(Some(0.0));
        return (vals, Err(AssessmentState::Insufficient));
    }
    let mut vals = Vec::new();
    let mut parts = Vec::new();
    for a in vocab {
        for b in vocab {
            for c in vocab {
                let n = *triples
                    .get(&(a.as_str(), b.as_str(), c.as_str()))
                    .unwrap_or(&0);
                vals.push(Some(n as f64));
                if n > 0 {
                    parts.push(format!("{a}>{b}>{c}={n}"));
                }
            }
        }
    }
    vals.push(Some(eligible as f64));
    (vals, Ok(format!("tri|n={eligible}|{}", parts.join(","))))
}

fn trajectory(runs: &[Run], options: &ExtractOptions) -> Expected {
    use std::collections::BTreeMap;
    let vocab = &options.vocabulary;
    let total: usize = runs.iter().map(Vec::len).sum();
    if total == 0 {
        return (
            vec![None; vocab.len() * 4 + 1],
            Err(AssessmentState::Insufficient),
        );
    }
    if total < 4 {
        let mut vals = vec![None; vocab.len() * 4];
        vals.push(Some(total as f64));
        return (vals, Err(AssessmentState::Insufficient));
    }
    let mut q_totals = [0usize; 4];
    let mut q_counts: [BTreeMap<&str, usize>; 4] = Default::default();
    for run in runs {
        let n = run.len();
        for (i, ev) in run.iter().enumerate() {
            let q = ((i * 4) / n).min(3);
            q_totals[q] += 1;
            *q_counts[q].entry(ev.event_kind.as_str()).or_insert(0) += 1;
        }
    }
    let mut vals = Vec::new();
    let mut parts = Vec::new();
    for q in 0..4 {
        let qn = q_totals[q];
        for a in vocab {
            let share = if qn > 0 {
                *q_counts[q].get(a.as_str()).unwrap_or(&0) as f64 / qn as f64
            } else {
                0.0
            };
            vals.push(Some(share));
            if share > 0.0 {
                parts.push(format!("q{}{a}={share:.3}", q + 1));
            }
        }
    }
    vals.push(Some(total as f64));
    (vals, Ok(format!("traj|n={total}|{}", parts.join(","))))
}

fn check(found: &FeatureView, expected: &Expected) -> Result<(), TestCaseError> {
    let (values, key) = expected;
    let masked: Vec<Option<f64>> = found
        .values
        .iter()
        .zip(&found.validity_mask)
        .map(|(value, valid)| valid.then_some(*value))
        .collect();
    prop_assert_eq!(&masked, values, "{}", found.view_name);
    prop_assert_eq!(found.exact_key.as_ref(), key.as_ref().ok());
    let state = key
        .as_ref()
        .err()
        .copied()
        .unwrap_or(AssessmentState::Issued);
    prop_assert_eq!(found.state, state);
    prop_assert_eq!(found.reason.is_some(), key.is_err());
    let known = values.iter().filter(|v| v.is_some()).count();
    prop_assert_eq!(found.coverage, known as f64 / values.len() as f64);
    let input_key: Vec<_> = values
        .iter()
        .map(|v| v.map_or("_".to_string(), |v| format!("{v}")))
        .collect();
    prop_assert_eq!(found.input_key.clone(), Some(input_key.join(",")));
    Ok(())
}

fn replay(events: &[ObservationRecord], cutoff_ms: i64) -> ReplaySummary {
    replay_trial("t", events, &ReplayConfig::at_cutoff(cutoff_ms)).unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn views_follow_their_rules(
        events in recording(),
        options in options(),
        cutoff_ms in 0..12_000i64,
        convert in any::<bool>(),
    ) {
        let events = if convert {
            let clock = BatchClock { device_offset_ms: 500, received_ms: 2000 };
            to_server_clock(events, clock).unwrap()
        } else {
            events
        };
        let replay = replay(&events, cutoff_ms);
        for view in ViewKind::ALL {
            let found = extract_view(&replay, view, &options).unwrap();
            check(&found, &reference(&replay, view, &options))?;
            prop_assert_eq!(found.available_at_ms, replay.max_available_ms);
        }
    }

    #[test]
    fn the_names_of_streams_do_not_matter(events in recording(), options in options()) {
        let renamed: Vec<_> = events
            .iter()
            .map(|e| ObservationRecord {
                stream_id: if e.stream_id == "main" { "z" } else { "a" }.into(),
                ..e.clone()
            })
            .collect();
        for view in ViewKind::ALL {
            let [before, after] = [&events, &renamed]
                .map(|events| extract_view(&replay(events, 100_000), view, &options).unwrap());
            prop_assert_eq!(before, after);
        }
    }

    /// `batches` says where a page was cut, how late each part arrived and how far its clock
    /// estimate was off. The true offset is 0, so that some events seem to lie before the start.
    #[test]
    fn features_do_not_depend_on_how_a_page_was_sent(
        page in page("main"),
        batches in prop::collection::vec((1..10usize, 0..500i64, -40..40i64), 1..6),
        options in options(),
    ) {
        let last = page.iter().map(|e| e.occurred_ms).max().unwrap_or(0);
        let at_once = BatchClock { device_offset_ms: 0, received_ms: last };
        let whole = to_server_clock(page.clone(), at_once).unwrap();

        let mut parts = Vec::new();
        let mut rest = page.as_slice();
        for (size, delay, error) in batches.iter().cycle() {
            if rest.is_empty() {
                break;
            }
            let (part, later) = rest.split_at(rest.len().min(*size));
            rest = later;
            let sent = part.iter().map(|e| e.occurred_ms).max().unwrap();
            let clock = BatchClock {
                device_offset_ms: *error,
                received_ms: sent + delay,
            };
            parts.extend(to_server_clock(part.to_vec(), clock).unwrap());
        }
        for view in ViewKind::ALL {
            let [mut one, mut many] = [&whole, &parts]
                .map(|events| extract_view(&replay(events, 100_000), view, &options).unwrap());
            one.available_at_ms = 0;
            many.available_at_ms = 0;
            prop_assert_eq!(one, many);
        }
    }

    #[test]
    fn one_call_gives_what_single_calls_give(
        trials in prop::collection::vec(recording(), 0..4),
        views in prop::sample::subsequence(ViewKind::ALL.to_vec(), 0..=8),
        cutoffs_ms in prop::collection::vec(0..12_000i64, 0..4),
        options in options(),
    ) {
        let trials: Vec<TrialEvents> = (0..)
            .zip(trials)
            .map(|(i, mut observations)| {
                let trial_id = format!("t{i}");
                observations.iter_mut().for_each(|e| e.trial_id.clone_from(&trial_id));
                TrialEvents { trial_id, observations }
            })
            .collect();
        let request = ExtractRequest {
            views: views.clone(),
            cutoffs_ms: cutoffs_ms.clone(),
            options: options.clone().into(),
            ..serde_json::from_str(r#"{"views": [], "cutoffs_ms": []}"#).unwrap()
        };
        let extraction = Extraction::new(&request).unwrap();
        let rows = trials.iter().map(|trial| extraction.rows(trial).unwrap()).collect();
        let tables = extraction.tables(rows);
        let replayed: Vec<_> = trials.iter().map(|t| extraction.with_replays(t).unwrap()).collect();

        let pairs: Vec<_> = views.iter().flat_map(|v| cutoffs_ms.iter().map(move |c| (*v, *c))).collect();
        prop_assert_eq!(tables.len(), pairs.len());
        for (i, (view, cutoff_ms)) in pairs.into_iter().enumerate() {
            let table = &tables[i];
            prop_assert_eq!(table.rows.len(), trials.len());
            for (j, trial) in trials.iter().enumerate() {
                let config = ReplayConfig::at_cutoff(cutoff_ms);
                let replay = replay_trial(&trial.trial_id, &trial.observations, &config).unwrap();
                let single = extract_view(&replay, view, &options).unwrap();
                let row = table.rows[j].clone();
                let joined = FeatureView {
                    trial_id: row.trial_id,
                    cutoff_ms: table.cutoff_ms,
                    view_name: table.view_name.clone(),
                    view_revision: table.view_revision.clone(),
                    feature_names: table.feature_names.clone(),
                    units: table.units.clone(),
                    values: row.values,
                    validity_mask: row.validity_mask,
                    coverage: row.coverage,
                    state: row.state,
                    reason: row.reason,
                    exact_key: row.exact_key,
                    input_key: row.input_key,
                    available_at_ms: row.available_at_ms,
                };
                prop_assert_eq!(&joined, &single);
                prop_assert_eq!(&replayed[j][i].view, &single);
                prop_assert_eq!(&replayed[j][i].replay, &replay);
                prop_assert_eq!(&replayed[j][i].trial_id, &trial.trial_id);
            }
        }
    }
}
