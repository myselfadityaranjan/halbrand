use halbrand_anor::{InputMode, PhysicalUnit, ViewDescriptor};
use serde::{Deserialize, Serialize};

use crate::error::{GilError, GilResult};
use crate::extractors::Extractor;
use crate::options::ExtractOptions;
use crate::GIL_EXTRACTOR_REVISION;

/// The views: small sets of numbers that describe behaviour without its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "&'static str")]
pub enum ViewKind {
    /// How often each action was used.
    CountsV1,
    /// The counts, and whether the second event was a certain action.
    CountsBitV1,
    /// Which action follows which.
    OrderV1,
    /// Like `order_v1`, but `point` events are left out first, and the recording must be whole.
    PathV1,
    /// The pace of a run.
    TimingV1,
    /// How directly the pointer moves.
    PointerV1,
    /// How often scrolling changes direction.
    ScrollV1,
    /// The rhythm of typing, without the keys.
    TypingV1,
    /// Action shares, burst lengths, first-occurrence positions, and sequence entropies.
    RhythmV1,
    /// Uninterrupted 3-action (trigram) motifs within segments.
    NgramsV1,
    /// Four-quartile action-share profile across the prefix from start to cutoff.
    TrajectoryV1,
}

impl ViewKind {
    /// Every view.
    pub const ALL: [Self; 11] = [
        Self::CountsV1,
        Self::CountsBitV1,
        Self::OrderV1,
        Self::PathV1,
        Self::TimingV1,
        Self::PointerV1,
        Self::ScrollV1,
        Self::TypingV1,
        Self::RhythmV1,
        Self::NgramsV1,
        Self::TrajectoryV1,
    ];

    /// Reads a view name, with or without its `_v1`.
    pub fn parse(name: &str) -> GilResult<Self> {
        Self::ALL
            .into_iter()
            .find(|view| {
                let full = view.canonical_name();
                name == full || Some(name) == full.strip_suffix("_v1")
            })
            .ok_or_else(|| GilError::UnknownView {
                view: name.to_string(),
                known: Self::ALL.map(Self::canonical_name).join(", "),
            })
    }

    /// The full name, such as `counts_v1`.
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
            Self::RhythmV1 => "rhythm_v1",
            Self::NgramsV1 => "ngrams_v1",
            Self::TrajectoryV1 => "trajectory_v1",
        }
    }

    /// Whether the view only sees the actions listed in the vocabulary.
    pub fn uses_vocabulary(self) -> bool {
        matches!(
            self,
            Self::CountsV1
                | Self::CountsBitV1
                | Self::OrderV1
                | Self::PathV1
                | Self::RhythmV1
                | Self::NgramsV1
                | Self::TrajectoryV1
        )
    }

    /// Whether the view reads which event follows which. Only plain counts do without.
    pub fn requires_adjacency(self) -> bool {
        self != Self::CountsV1
    }

    /// Whether the view needs real times, which a study with numbered steps does not have.
    pub fn measures_time(self) -> bool {
        matches!(self, Self::TimingV1 | Self::ScrollV1 | Self::TypingV1)
    }
}

impl TryFrom<String> for ViewKind {
    type Error = GilError;

    fn try_from(name: String) -> GilResult<Self> {
        Self::parse(&name)
    }
}

impl From<ViewKind> for &'static str {
    fn from(view: ViewKind) -> Self {
        view.canonical_name()
    }
}

/// Names, units and meanings of a view's columns, in the order of its values.
pub fn descriptor_for_view(view: ViewKind, options: &ExtractOptions) -> GilResult<ViewDescriptor> {
    Ok(Extractor::new(view, options)?.descriptor().clone())
}

struct Column {
    name: String,
    unit: PhysicalUnit,
    meaning: String,
}

fn column(name: impl Into<String>, unit: PhysicalUnit, meaning: impl Into<String>) -> Column {
    Column {
        name: name.into(),
        unit,
        meaning: meaning.into(),
    }
}

/// Describes a view under options that have been checked.
pub(crate) fn describe(view: ViewKind, options: &ExtractOptions) -> ViewDescriptor {
    let columns = columns(view, options);
    ViewDescriptor {
        name: view.canonical_name().to_string(),
        revision: GIL_EXTRACTOR_REVISION.to_string(),
        feature_names: columns.iter().map(|c| c.name.clone()).collect(),
        units: columns.iter().map(|c| c.unit).collect(),
        feature_meanings: columns.into_iter().map(|c| c.meaning).collect(),
        requires_adjacency: view.requires_adjacency(),
        supported_input_modes: supported_input_modes(view, options),
    }
}

fn supported_input_modes(view: ViewKind, options: &ExtractOptions) -> Vec<InputMode> {
    use InputMode::{Assisted, MouseKeyboard, Pen, Programmatic, Touch, Unknown};
    match view {
        ViewKind::PointerV1 => options.allowed_pointer_modes.clone(),
        ViewKind::TypingV1 => options.allowed_typing_modes.clone(),
        ViewKind::ScrollV1 => vec![MouseKeyboard, Touch, Pen, Programmatic],
        // What was done, in which order and when, does not depend on the input device.
        ViewKind::CountsV1
        | ViewKind::CountsBitV1
        | ViewKind::OrderV1
        | ViewKind::PathV1
        | ViewKind::TimingV1
        | ViewKind::RhythmV1
        | ViewKind::NgramsV1
        | ViewKind::TrajectoryV1 => {
            vec![MouseKeyboard, Touch, Pen, Assisted, Programmatic, Unknown]
        }
    }
}

fn columns(view: ViewKind, options: &ExtractOptions) -> Vec<Column> {
    use PhysicalUnit::{BooleanFlag, Count, Dimensionless, Milliseconds, Ratio};
    let vocabulary = &options.vocabulary;
    match view {
        ViewKind::CountsV1 | ViewKind::CountsBitV1 => {
            let mut columns: Vec<Column> = vocabulary
                .iter()
                .map(|a| {
                    let meaning = format!("How many events are named '{a}'.");
                    column(format!("count_{a}"), Count, meaning)
                })
                .collect();
            columns.push(column(
                "total_observed_events",
                Count,
                "How many events there are, including those outside the vocabulary.",
            ));
            if view == ViewKind::CountsBitV1 {
                let target = &options.bit_target_kind;
                columns.push(column(
                    format!("second_is_{target}"),
                    BooleanFlag,
                    format!("1 if the second event is '{target}', and 0 if it is another one."),
                ));
            }
            columns
        }
        ViewKind::OrderV1 | ViewKind::PathV1 => {
            let skipped = match view {
                ViewKind::PathV1 => ", after leaving out 'point' events",
                _ => "",
            };
            let mut columns: Vec<Column> = vocabulary
                .iter()
                .flat_map(|a| vocabulary.iter().map(move |b| (a, b)))
                .map(|(a, b)| {
                    let meaning = format!("How often '{a}' came right before '{b}'{skipped}.");
                    column(format!("trans_{a}_to_{b}"), Count, meaning)
                })
                .collect();
            columns.push(column(
                "eligible_pair_count",
                Count,
                format!("How many pairs of neighbouring events there are{skipped}, including pairs outside the vocabulary."),
            ));
            columns
        }
        ViewKind::TimingV1 => vec![
            column(
                "median_gap_ms",
                Milliseconds,
                "The median time from one event to the next.",
            ),
            column(
                "valid_pair_count",
                Count,
                "How many times between events the median is taken over.",
            ),
        ],
        ViewKind::PointerV1 => vec![
            column(
                "path_efficiency",
                Ratio,
                "How direct the pointer paths are: the distance from start to end divided by the distance travelled, averaged over the paths. 1 is a straight line.",
            ),
            column(
                "valid_segment_count",
                Count,
                "How many pointer paths the average is taken over.",
            ),
        ],
        ViewKind::ScrollV1 => vec![
            column(
                "reversal_fraction",
                Ratio,
                "The share of neighbouring scrolls in a burst that go in opposite directions.",
            ),
            column(
                "valid_scroll_pair_count",
                Count,
                "How many pairs of neighbouring scrolls in a burst the share is taken over.",
            ),
        ],
        ViewKind::TypingV1 => vec![
            column(
                "median_key_gap_ms",
                Milliseconds,
                "The median time from one key press to the next.",
            ),
            column(
                "valid_key_pair_count",
                Count,
                "How many times between key presses the median is taken over.",
            ),
        ],
        ViewKind::RhythmV1 => {
            let mut cols = Vec::with_capacity(vocabulary.len() * 3 + 5);
            for a in vocabulary {
                cols.push(column(
                    format!("share_{a}"),
                    Ratio,
                    format!("Share of visible events named '{a}'."),
                ));
                cols.push(column(
                    format!("max_run_{a}"),
                    Count,
                    format!("Longest uninterrupted streak of '{a}' events."),
                ));
                cols.push(column(
                    format!("first_pos_{a}"),
                    Ratio,
                    format!("Relative position of the first '{a}' event, or 1 if absent."),
                ));
            }
            cols.push(column(
                "action_entropy",
                Dimensionless,
                "Shannon entropy in nats over observed action kinds.",
            ));
            cols.push(column(
                "transition_entropy",
                Dimensionless,
                "Shannon entropy in nats over uninterrupted neighbouring action pairs.",
            ));
            cols.push(column(
                "mean_run_length",
                Ratio,
                "Mean length of uninterrupted streaks of the same action kind.",
            ));
            cols.push(column(
                "unique_action_count",
                Count,
                "Number of distinct action kinds observed.",
            ));
            cols.push(column(
                "total_observed_events",
                Count,
                "How many events there are, including those outside the vocabulary.",
            ));
            cols
        }
        ViewKind::NgramsV1 => {
            let mut cols = Vec::with_capacity(vocabulary.len().pow(3) + 1);
            for a in vocabulary {
                for b in vocabulary {
                    for c in vocabulary {
                        cols.push(column(
                            format!("trigram_{a}_{b}_{c}"),
                            Count,
                            format!("How often '{a}', '{b}', '{c}' occurred in order without a gap."),
                        ));
                    }
                }
            }
            cols.push(column(
                "eligible_triple_count",
                Count,
                "How many uninterrupted triples of neighbouring events there are, including triples outside the vocabulary.",
            ));
            cols
        }
        ViewKind::TrajectoryV1 => {
            let mut cols = Vec::with_capacity(vocabulary.len() * 4 + 1);
            for q in 1..=4 {
                for a in vocabulary {
                    cols.push(column(
                        format!("q{q}_share_{a}"),
                        Ratio,
                        format!("Share of events in quartile {q} of the prefix named '{a}'."),
                    ));
                }
            }
            cols.push(column(
                "total_observed_events",
                Count,
                "How many events there are, including those outside the vocabulary.",
            ));
            cols
        }
    }
}
