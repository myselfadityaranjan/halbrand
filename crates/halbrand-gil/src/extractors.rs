use std::collections::BTreeMap;

use halbrand_anor::{
    AssessmentState, FeatureView, InputMode, PhysicalUnit, SourceGranularity, ViewDescriptor,
};
use halbrand_ithil::ReplaySummary;
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const GIL_EXTRACTOR_REVISION: &str = "gil-1.1.0";

pub type GilResult<T> = Result<T, GilError>;

/// Errors raised when an extractor is invoked on an incompatible telemetry source or configuration.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum GilError {
    #[error("view '{view}' requires event-level adjacency, which is forbidden on summary_only telemetry")]
    SummaryOnlyForbidsAdjacency { view: String },

    #[error("unrecognized view name: '{view}'")]
    UnknownView { view: String },

    #[error("invalid extractor configuration: {detail}")]
    InvalidConfig { detail: String },
}

/// Supported content-free behavioral views (Blueprint p. 15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewKind {
    CountsV1,
    CountsBitV1,
    OrderV1,
    PathV1,
    TimingV1,
    PointerV1,
    ScrollV1,
    TypingV1,
}

impl ViewKind {
    pub fn parse(name: &str) -> GilResult<Self> {
        match name {
            "counts" | "counts_v1" => Ok(Self::CountsV1),
            "counts_bit" | "counts_bit_v1" => Ok(Self::CountsBitV1),
            "order" | "order_v1" => Ok(Self::OrderV1),
            "path" | "path_v1" => Ok(Self::PathV1),
            "timing" | "timing_v1" => Ok(Self::TimingV1),
            "pointer" | "pointer_v1" => Ok(Self::PointerV1),
            "scroll" | "scroll_v1" => Ok(Self::ScrollV1),
            "typing" | "typing_v1" => Ok(Self::TypingV1),
            other => Err(GilError::UnknownView {
                view: other.to_string(),
            }),
        }
    }

    pub fn canonical_name(self) -> &'static str {
        match self {
            Self::CountsV1 => "counts_v1",
            Self::CountsBitV1 => "counts_bit_v1",
            Self::OrderV1 => "order_v1",
            Self::PathV1 => "path_v1",
            Self::TimingV1 => "timing_v1",
            Self::PointerV1 => "pointer_v1",
            Self::ScrollV1 => "scroll_v1",
            Self::TypingV1 => "typing_v1",
        }
    }

    /// Whether the view only sees the actions listed in the vocabulary.
    pub fn uses_vocabulary(self) -> bool {
        matches!(
            self,
            Self::CountsV1 | Self::CountsBitV1 | Self::OrderV1 | Self::PathV1
        )
    }

    pub fn requires_adjacency(self) -> bool {
        matches!(
            self,
            Self::CountsBitV1
                | Self::OrderV1
                | Self::PathV1
                | Self::TimingV1
                | Self::PointerV1
                | Self::ScrollV1
                | Self::TypingV1
        )
    }
}

/// Configurable extraction options shared across Python, Rust, and Browser WASM hosts.
///
/// Fields left out of a JSON payload use their defaults; unknown fields are rejected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ExtractOptions {
    /// Approved action vocabulary for counts/order views.
    pub vocabulary: Vec<String>,
    /// Target event kind checked at the 2nd visible position (0-based index 1) for `counts_bit_v1`.
    pub bit_target_kind: String,
    /// Minimum valid consecutive pairs required for `timing_v1` and `typing_v1`.
    pub min_timing_pairs: usize,
    /// Minimum valid non-point actions required for `path_v1`.
    pub min_path_actions: usize,
    /// Pause threshold (ms) separating scroll bursts in `scroll_v1`.
    pub scroll_burst_pause_ms: i64,
    /// Allowed input modes for typing/pointer views.
    pub allowed_typing_modes: Vec<InputMode>,
    pub allowed_pointer_modes: Vec<InputMode>,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            vocabulary: vec![
                "read".to_string(),
                "open".to_string(),
                "point".to_string(),
                "scroll".to_string(),
                "wait".to_string(),
            ],
            bit_target_kind: "read".to_string(),
            min_timing_pairs: 2,
            min_path_actions: 2,
            scroll_burst_pause_ms: 500,
            allowed_typing_modes: vec![InputMode::MouseKeyboard],
            allowed_pointer_modes: vec![InputMode::MouseKeyboard, InputMode::Programmatic],
        }
    }
}

/// Builds the frozen `ViewDescriptor` for a given view and options.
pub fn descriptor_for_view(view: ViewKind, opts: &ExtractOptions) -> ViewDescriptor {
    let mut feature_names = Vec::new();
    let mut units = Vec::new();
    let mut modes = vec![
        InputMode::MouseKeyboard,
        InputMode::Touch,
        InputMode::Programmatic,
    ];

    match view {
        ViewKind::CountsV1 => {
            for tok in &opts.vocabulary {
                feature_names.push(format!("count_{tok}"));
                units.push(PhysicalUnit::Count);
            }
            feature_names.push("total_observed_events".to_string());
            units.push(PhysicalUnit::Count);
        }
        ViewKind::CountsBitV1 => {
            for tok in &opts.vocabulary {
                feature_names.push(format!("count_{tok}"));
                units.push(PhysicalUnit::Count);
            }
            feature_names.push("total_observed_events".to_string());
            units.push(PhysicalUnit::Count);
            feature_names.push(format!("second_is_{}", opts.bit_target_kind));
            units.push(PhysicalUnit::BooleanFlag);
        }
        ViewKind::OrderV1 | ViewKind::PathV1 => {
            for a in &opts.vocabulary {
                for b in &opts.vocabulary {
                    feature_names.push(format!("trans_{a}_to_{b}"));
                    units.push(PhysicalUnit::Count);
                }
            }
            feature_names.push("eligible_pair_count".to_string());
            units.push(PhysicalUnit::Count);
        }
        ViewKind::TimingV1 => {
            feature_names.push("median_gap_ms".to_string());
            units.push(PhysicalUnit::Milliseconds);
            feature_names.push("valid_pair_count".to_string());
            units.push(PhysicalUnit::Count);
        }
        ViewKind::PointerV1 => {
            feature_names.push("path_efficiency".to_string());
            units.push(PhysicalUnit::Ratio);
            feature_names.push("valid_segment_count".to_string());
            units.push(PhysicalUnit::Count);
            modes = opts.allowed_pointer_modes.clone();
        }
        ViewKind::ScrollV1 => {
            feature_names.push("reversal_fraction".to_string());
            units.push(PhysicalUnit::Ratio);
            feature_names.push("valid_scroll_pair_count".to_string());
            units.push(PhysicalUnit::Count);
        }
        ViewKind::TypingV1 => {
            feature_names.push("median_key_gap_ms".to_string());
            units.push(PhysicalUnit::Milliseconds);
            feature_names.push("valid_key_pair_count".to_string());
            units.push(PhysicalUnit::Count);
            modes = opts.allowed_typing_modes.clone();
        }
    }

    ViewDescriptor {
        name: view.canonical_name().to_string(),
        revision: GIL_EXTRACTOR_REVISION.to_string(),
        feature_names,
        units,
        requires_adjacency: view.requires_adjacency(),
        supported_input_modes: modes,
    }
}

fn median_f64(vals: &mut [f64]) -> Option<f64> {
    if vals.is_empty() {
        return None;
    }
    vals.sort_by(|a, b| a.total_cmp(b));
    let mid = vals.len() / 2;
    if vals.len() % 2 == 1 {
        Some(vals[mid])
    } else {
        Some(0.5 * (vals[mid - 1] + vals[mid]))
    }
}

fn compute_coverage(mask: &[bool]) -> f64 {
    if mask.is_empty() {
        return 0.0;
    }
    let valid = mask.iter().filter(|&&b| b).count();
    valid as f64 / mask.len() as f64
}

/// Exact key over what a vector model receives: every valid value, with masked columns as `_`.
///
/// `f64` display output round-trips, so two keys are equal only when the values are equal.
fn input_key(values: &[f64], mask: &[bool]) -> String {
    values
        .iter()
        .zip(mask)
        // Adding 0.0 turns -0.0 into 0.0, which models cannot tell apart.
        .map(|(v, ok)| {
            if *ok {
                (v + 0.0).to_string()
            } else {
                "_".to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn preserve_degraded(
    summary: &ReplaySummary,
    computed: AssessmentState,
) -> (AssessmentState, Option<String>) {
    if summary.state == AssessmentState::Degraded {
        (AssessmentState::Degraded, summary.degraded_reason.clone())
    } else {
        (computed, None)
    }
}

/// Extracts a deterministic, content-free `FeatureView` from a `ReplaySummary`.
pub fn extract_view(
    summary: &ReplaySummary,
    view: ViewKind,
    opts: &ExtractOptions,
) -> GilResult<FeatureView> {
    if opts.vocabulary.is_empty() {
        return Err(GilError::InvalidConfig {
            detail: "vocabulary cannot be empty".to_string(),
        });
    }

    // Blueprint Fault 04: Summary-only sources forbid any extractor requiring adjacency or order.
    if summary.source_granularity == SourceGranularity::SummaryOnly && view.requires_adjacency() {
        return Err(GilError::SummaryOnlyForbidsAdjacency {
            view: view.canonical_name().to_string(),
        });
    }

    let desc = descriptor_for_view(view, opts);

    let mut extracted = match view {
        ViewKind::CountsV1 => extract_counts(summary, opts, desc, false),
        ViewKind::CountsBitV1 => extract_counts(summary, opts, desc, true),
        ViewKind::OrderV1 => extract_order(summary, opts, desc, false),
        ViewKind::PathV1 => extract_order(summary, opts, desc, true),
        ViewKind::TimingV1 => extract_timing(summary, opts, desc),
        ViewKind::PointerV1 => extract_pointer(summary, opts, desc),
        ViewKind::ScrollV1 => extract_scroll(summary, opts, desc),
        ViewKind::TypingV1 => extract_typing(summary, opts, desc),
    };
    extracted.input_key = Some(input_key(&extracted.values, &extracted.validity_mask));
    Ok(extracted)
}

fn extract_counts(
    summary: &ReplaySummary,
    opts: &ExtractOptions,
    desc: ViewDescriptor,
    include_bit: bool,
) -> FeatureView {
    let visible = summary.visible_events();
    let has_events = !visible.is_empty();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for ev in &visible {
        *counts.entry(ev.event_kind.as_str()).or_insert(0) += 1;
    }

    let mut values = Vec::with_capacity(desc.feature_names.len());
    let mut mask = Vec::with_capacity(desc.feature_names.len());
    let mut key_parts = Vec::new();

    for tok in &opts.vocabulary {
        let c = *counts.get(tok.as_str()).unwrap_or(&0);
        values.push(c as f64);
        mask.push(has_events);
        key_parts.push(format!("{tok}={c}"));
    }
    // The model sees the total, so the key must also count events outside the vocabulary.
    let listed: usize = opts
        .vocabulary
        .iter()
        .map(|tok| counts.get(tok.as_str()).copied().unwrap_or(0))
        .sum();
    if visible.len() > listed {
        key_parts.push(format!("(unlisted)={}", visible.len() - listed));
    }
    values.push(visible.len() as f64);
    mask.push(has_events);

    let mut exact_key = if has_events {
        Some(key_parts.join(","))
    } else {
        None
    };

    if include_bit {
        // The second-action bit is only valid when the first uninterrupted segment
        // contains at least 2 events starting from seq 0 without missing predecessor.
        let bit_opt = summary
            .streams
            .values()
            .next()
            .filter(|s| s.gaps.iter().all(|g| g.expected_seq > 1))
            .and_then(|s| s.segments.first())
            .and_then(|seg| seg.events.get(1))
            .map(|ev| ev.event_kind == opts.bit_target_kind);

        match bit_opt {
            Some(b) => {
                values.push(if b { 1.0 } else { 0.0 });
                mask.push(true);
                if let Some(ref mut k) = exact_key {
                    k.push_str(if b { "|1" } else { "|0" });
                }
            }
            None => {
                values.push(0.0);
                mask.push(false);
                if let Some(ref mut k) = exact_key {
                    k.push_str("|?");
                }
            }
        }
    }

    let base_state = if has_events {
        AssessmentState::Issued
    } else {
        AssessmentState::Insufficient
    };
    let (state, reason) = preserve_degraded(summary, base_state);

    FeatureView {
        trial_id: summary.trial_id.clone(),
        cutoff_ms: summary.cutoff_ms,
        view_name: desc.name,
        view_revision: desc.revision,
        feature_names: desc.feature_names,
        units: desc.units,
        coverage: compute_coverage(&mask),
        values,
        validity_mask: mask,
        state,
        reason: reason.or_else(|| {
            if !has_events {
                Some("no_visible_events_at_cutoff".to_string())
            } else {
                None
            }
        }),
        exact_key,
        input_key: None,
        available_at_ms: summary.max_available_ms,
    }
}

fn extract_order(
    summary: &ReplaySummary,
    opts: &ExtractOptions,
    desc: ViewDescriptor,
    non_point_path_mode: bool,
) -> FeatureView {
    let mut transitions: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    let mut eligible_pairs = 0usize;
    let mut path_actions = 0usize;
    let mut segment_keys: Vec<String> = Vec::new();

    for stream in summary.streams.values() {
        for seg in &stream.segments {
            let filtered: Vec<&str> = seg
                .events
                .iter()
                .map(|e| e.event_kind.as_str())
                .filter(|&k| !non_point_path_mode || k != "point")
                .collect();

            path_actions += filtered.len();
            // Segments stay separate so gaps and streams never look like adjacent actions.
            if !filtered.is_empty() {
                segment_keys.push(filtered.join(">"));
            }
            for win in filtered.windows(2) {
                *transitions.entry((win[0], win[1])).or_insert(0) += 1;
                eligible_pairs += 1;
            }
        }
    }

    let sufficient = if non_point_path_mode {
        !summary.has_discontinuity() && path_actions >= opts.min_path_actions
    } else {
        !summary.visible_events().is_empty()
    };

    let mut values = Vec::with_capacity(desc.feature_names.len());
    let mut mask = Vec::with_capacity(desc.feature_names.len());

    for a in &opts.vocabulary {
        for b in &opts.vocabulary {
            let c = *transitions.get(&(a.as_str(), b.as_str())).unwrap_or(&0);
            values.push(c as f64);
            mask.push(eligible_pairs > 0);
        }
    }
    values.push(eligible_pairs as f64);
    mask.push(sufficient || eligible_pairs > 0);

    let exact_key = sufficient.then(|| segment_keys.join("||"));

    let base_state = if sufficient {
        AssessmentState::Issued
    } else {
        AssessmentState::Insufficient
    };
    let (state, reason) = preserve_degraded(summary, base_state);

    FeatureView {
        trial_id: summary.trial_id.clone(),
        cutoff_ms: summary.cutoff_ms,
        view_name: desc.name,
        view_revision: desc.revision,
        feature_names: desc.feature_names,
        units: desc.units,
        coverage: compute_coverage(&mask),
        values,
        validity_mask: mask,
        state,
        reason: reason.or_else(|| {
            if !sufficient {
                Some("insufficient_uninterrupted_actions".to_string())
            } else {
                None
            }
        }),
        exact_key,
        input_key: None,
        available_at_ms: summary.max_available_ms,
    }
}

fn extract_timing(
    summary: &ReplaySummary,
    opts: &ExtractOptions,
    desc: ViewDescriptor,
) -> FeatureView {
    let mut gaps_ms = Vec::new();
    for stream in summary.streams.values() {
        for seg in &stream.segments {
            for win in seg.events.windows(2) {
                let dt = win[1].occurred_ms - win[0].occurred_ms;
                if dt >= 0 {
                    gaps_ms.push(dt as f64);
                }
            }
        }
    }
    let valid_pairs = gaps_ms.len();
    let enough = valid_pairs >= opts.min_timing_pairs;
    let med = if enough {
        median_f64(&mut gaps_ms).unwrap_or(0.0)
    } else {
        0.0
    };

    let values = vec![med, valid_pairs as f64];
    let mask = vec![enough, true];
    let base_state = if enough {
        AssessmentState::Issued
    } else {
        AssessmentState::Insufficient
    };
    let (state, reason) = preserve_degraded(summary, base_state);

    FeatureView {
        trial_id: summary.trial_id.clone(),
        cutoff_ms: summary.cutoff_ms,
        view_name: desc.name,
        view_revision: desc.revision,
        feature_names: desc.feature_names,
        units: desc.units,
        coverage: compute_coverage(&mask),
        values,
        validity_mask: mask,
        state,
        reason: reason.or_else(|| {
            if !enough {
                Some(format!(
                    "valid_pairs_{valid_pairs}_below_min_{}",
                    opts.min_timing_pairs
                ))
            } else {
                None
            }
        }),
        exact_key: if enough {
            Some(format!("med={med}|n={valid_pairs}"))
        } else {
            None
        },
        input_key: None,
        available_at_ms: summary.max_available_ms,
    }
}

fn extract_pointer(
    summary: &ReplaySummary,
    opts: &ExtractOptions,
    desc: ViewDescriptor,
) -> FeatureView {
    let mut unsupported_seen = false;
    let mut efficiencies = Vec::new();

    for stream in summary.streams.values() {
        for seg in &stream.segments {
            let mut sum_dx = 0.0f64;
            let mut sum_dy = 0.0f64;
            let mut path_len = 0.0f64;
            let mut has_pointer = false;

            for ev in &seg.events {
                if ev.event_kind != "pointer_move" {
                    continue;
                }
                if !opts.allowed_pointer_modes.contains(&ev.input_mode) {
                    unsupported_seen = true;
                    continue;
                }
                if let (Some(dx), Some(dy)) = (ev.dx, ev.dy) {
                    has_pointer = true;
                    sum_dx += dx;
                    sum_dy += dy;
                    path_len += dx.hypot(dy);
                }
            }
            // Exclude zero-length paths (Blueprint p. 15).
            if has_pointer && path_len > 1e-9 {
                let displacement = sum_dx.hypot(sum_dy);
                efficiencies.push((displacement / path_len).clamp(0.0, 1.0));
            }
        }
    }

    let valid_segments = efficiencies.len();
    let (base_state, eff, valid_eff, reason) = if valid_segments > 0 {
        let mean_eff = efficiencies.iter().sum::<f64>() / valid_segments as f64;
        (AssessmentState::Issued, mean_eff, true, None)
    } else if unsupported_seen {
        (
            AssessmentState::Unsupported,
            0.0,
            false,
            Some("unsupported_pointer_input_mode".to_string()),
        )
    } else {
        (
            AssessmentState::Insufficient,
            0.0,
            false,
            Some("no_nonzero_pointer_paths".to_string()),
        )
    };

    let (state, degraded) = preserve_degraded(summary, base_state);
    let mask = vec![valid_eff, valid_segments > 0];

    FeatureView {
        trial_id: summary.trial_id.clone(),
        cutoff_ms: summary.cutoff_ms,
        view_name: desc.name,
        view_revision: desc.revision,
        feature_names: desc.feature_names,
        units: desc.units,
        coverage: compute_coverage(&mask),
        values: vec![eff, valid_segments as f64],
        validity_mask: mask,
        state,
        reason: degraded.or(reason),
        exact_key: if valid_eff {
            Some(format!("eff={eff}|segs={valid_segments}"))
        } else {
            None
        },
        input_key: None,
        available_at_ms: summary.max_available_ms,
    }
}

fn extract_scroll(
    summary: &ReplaySummary,
    opts: &ExtractOptions,
    desc: ViewDescriptor,
) -> FeatureView {
    let mut reversals = 0usize;
    let mut pairs = 0usize;

    for stream in summary.streams.values() {
        for seg in &stream.segments {
            let mut prev: Option<(i64, f64)> = None;
            for ev in &seg.events {
                if ev.event_kind != "scroll" {
                    continue;
                }
                let Some(delta) = ev.value else {
                    continue;
                };
                if delta.abs() <= 1e-12 {
                    continue;
                }
                if let Some((prev_t, prev_d)) = prev {
                    if ev.occurred_ms - prev_t <= opts.scroll_burst_pause_ms {
                        pairs += 1;
                        if (prev_d > 0.0 && delta < 0.0) || (prev_d < 0.0 && delta > 0.0) {
                            reversals += 1;
                        }
                    }
                }
                prev = Some((ev.occurred_ms, delta));
            }
        }
    }

    let enough = pairs > 0;
    let frac = if enough {
        reversals as f64 / pairs as f64
    } else {
        0.0
    };
    let mask = vec![enough, true];
    let base_state = if enough {
        AssessmentState::Issued
    } else {
        AssessmentState::Insufficient
    };
    let (state, degraded) = preserve_degraded(summary, base_state);

    FeatureView {
        trial_id: summary.trial_id.clone(),
        cutoff_ms: summary.cutoff_ms,
        view_name: desc.name,
        view_revision: desc.revision,
        feature_names: desc.feature_names,
        units: desc.units,
        coverage: compute_coverage(&mask),
        values: vec![frac, pairs as f64],
        validity_mask: mask,
        state,
        reason: degraded.or_else(|| {
            if !enough {
                Some("single_or_zero_scroll_deltas_in_burst".to_string())
            } else {
                None
            }
        }),
        exact_key: if enough {
            Some(format!("rev={frac}|pairs={pairs}"))
        } else {
            None
        },
        input_key: None,
        available_at_ms: summary.max_available_ms,
    }
}

fn extract_typing(
    summary: &ReplaySummary,
    opts: &ExtractOptions,
    desc: ViewDescriptor,
) -> FeatureView {
    let mut unsupported_seen = false;
    let mut gaps_ms = Vec::new();

    for stream in summary.streams.values() {
        for seg in &stream.segments {
            let mut prev_t: Option<i64> = None;
            for ev in &seg.events {
                if ev.event_kind != "key_press" {
                    continue;
                }
                if ev
                    .quality_flags
                    .iter()
                    .any(|f| f == "automated_insert" || f == "composition_span")
                {
                    prev_t = None;
                    continue;
                }
                if !opts.allowed_typing_modes.contains(&ev.input_mode) {
                    unsupported_seen = true;
                    prev_t = None;
                    continue;
                }
                if let Some(pt) = prev_t {
                    let dt = ev.occurred_ms - pt;
                    if dt >= 0 {
                        gaps_ms.push(dt as f64);
                    }
                }
                prev_t = Some(ev.occurred_ms);
            }
        }
    }

    let valid_pairs = gaps_ms.len();
    let enough = valid_pairs >= opts.min_timing_pairs;
    let (base_state, med, valid_med, reason) = if enough {
        (
            AssessmentState::Issued,
            median_f64(&mut gaps_ms).unwrap_or(0.0),
            true,
            None,
        )
    } else if unsupported_seen {
        (
            AssessmentState::Unsupported,
            0.0,
            false,
            Some("unsupported_typing_input_mode".to_string()),
        )
    } else {
        (
            AssessmentState::Insufficient,
            0.0,
            false,
            Some(format!(
                "valid_key_pairs_{valid_pairs}_below_min_{}",
                opts.min_timing_pairs
            )),
        )
    };

    let (state, degraded) = preserve_degraded(summary, base_state);
    let mask = vec![valid_med, true];

    FeatureView {
        trial_id: summary.trial_id.clone(),
        cutoff_ms: summary.cutoff_ms,
        view_name: desc.name,
        view_revision: desc.revision,
        feature_names: desc.feature_names,
        units: desc.units,
        coverage: compute_coverage(&mask),
        values: vec![med, valid_pairs as f64],
        validity_mask: mask,
        state,
        reason: degraded.or(reason),
        exact_key: if valid_med {
            Some(format!("key_med={med}|n={valid_pairs}"))
        } else {
            None
        },
        input_key: None,
        available_at_ms: summary.max_available_ms,
    }
}
