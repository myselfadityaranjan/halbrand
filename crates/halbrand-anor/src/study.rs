use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::error::{AnorError, AnorResult};
use crate::schema::{
    is_name, validate_identifier, ClaimLevel, InputMode, RecipeKind, LONGEST_TEXT,
};

/// Default demonstration random seed across Halbrand synthetic studies.
pub const DEFAULT_SEED: u64 = 111;

/// The widest table that may be solved by trying every combination. One more doubles the work.
pub const MAX_SOLVER_WIDTH_CAP: usize = 20;

/// What the feasibility audit asks, and how hard it tries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AuditConfig {
    /// Blocks that a model has to name without a mistake.
    pub min_complete_blocks: usize,
    /// Known trials that it may give a wrong name.
    pub max_known_errors: usize,
    /// Outsiders that it may give a name.
    pub max_outside_names: usize,
    /// Tables up to this wide are solved by trying every combination, wider ones by a search.
    pub solver_width_cap: usize,
    /// Steps of work for one table. The same steps give the same answer on every machine.
    pub solver_work_limit: u64,
    /// Longest time to spend on one table, in case a machine is very slow.
    pub solver_time_limit_s: u64,
}

impl Default for AuditConfig {
    fn default() -> Self {
        Self {
            min_complete_blocks: 1,
            max_known_errors: 0,
            max_outside_names: 0,
            solver_width_cap: 16,
            solver_work_limit: 5_000_000_000,
            solver_time_limit_s: 60,
        }
    }
}

impl AuditConfig {
    /// Says what is wrong with the settings, if anything is.
    pub fn problem(&self) -> Option<String> {
        if self.min_complete_blocks == 0 {
            return Some(
                "the audit target must be at least 1 complete block, because every study \
                 completes 0 (min_complete_blocks is 0)"
                    .to_string(),
            );
        }
        (self.solver_width_cap > MAX_SOLVER_WIDTH_CAP).then(|| {
            format!(
                "solver_width_cap can be at most {MAX_SOLVER_WIDTH_CAP}; wider tables are solved \
                 by a search that needs no such setting"
            )
        })
    }
}

/// Limits a trained model must meet on calibration data before it may name an agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GateConfig {
    /// Largest share of calibration outsiders that may be given a known name.
    pub max_outsider_naming_rate: f64,
}

impl Default for GateConfig {
    fn default() -> Self {
        Self {
            max_outsider_naming_rate: 0.10,
        }
    }
}

/// Feature extraction settings shared by audit, training and evaluation.
///
/// Unset fields use the extractor defaults (`halbrand_gil::ExtractOptions`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtractConfig {
    /// Action names counted by the counts, order and path views.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vocabulary: Option<Vec<String>>,
    /// The action that `counts_bit_v1` looks for in second place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bit_target_kind: Option<String>,
    /// Fewest times between events that `timing_v1` and `typing_v1` need.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_timing_pairs: Option<usize>,
    /// Fewest actions, not counting `point`, that `path_v1` needs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_path_actions: Option<usize>,
    /// Longest pause between two scrolls of one burst, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll_burst_pause_ms: Option<i64>,
    /// Input modes that `typing_v1` accepts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_typing_modes: Option<Vec<InputMode>>,
    /// Input modes that `pointer_v1` accepts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_pointer_modes: Option<Vec<InputMode>>,
}

impl ExtractConfig {
    /// Refuses settings under which no view could work. The extractors use the same rules.
    pub fn validate(&self) -> AnorResult<()> {
        let malformed = |error: AnorError| AnorError::MalformedStudy {
            detail: error.to_string(),
        };
        if let Some(vocabulary) = &self.vocabulary {
            if vocabulary.is_empty() {
                return Err(AnorError::MalformedStudy {
                    detail: "extract.vocabulary cannot be empty".to_string(),
                });
            }
            let mut seen = HashSet::new();
            for (i, token) in vocabulary.iter().enumerate() {
                validate_identifier(&format!("extract.vocabulary[{i}]"), token, 48)
                    .map_err(malformed)?;
                if !seen.insert(token.as_str()) {
                    return Err(AnorError::MalformedStudy {
                        detail: format!("extract.vocabulary[{i}] is listed twice"),
                    });
                }
            }
        }
        if let Some(kind) = &self.bit_target_kind {
            validate_identifier("extract.bit_target_kind", kind, 48).map_err(malformed)?;
        }
        for (name, minimum) in [
            ("min_timing_pairs", self.min_timing_pairs),
            ("min_path_actions", self.min_path_actions),
        ] {
            if minimum == Some(0) {
                return Err(AnorError::MalformedStudy {
                    detail: format!(
                        "extract.{name} must be at least 1, or a trial without events would count \
                         as evidence"
                    ),
                });
            }
        }
        if self.scroll_burst_pause_ms.is_some_and(|pause| pause < 0) {
            return Err(AnorError::MalformedStudy {
                detail: "extract.scroll_burst_pause_ms cannot be negative".to_string(),
            });
        }
        for (name, modes) in [
            ("allowed_typing_modes", &self.allowed_typing_modes),
            ("allowed_pointer_modes", &self.allowed_pointer_modes),
        ] {
            if modes.as_ref().is_some_and(Vec::is_empty) {
                return Err(AnorError::MalformedStudy {
                    detail: format!("extract.{name} needs at least one input mode"),
                });
            }
        }
        Ok(())
    }
}

/// Optional parameters for `enrolled_continuity` studies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContinuityConfig {
    /// Fewest values that a feature needs in a session before it counts.
    #[serde(default = "default_min_samples")]
    pub min_samples: usize,
    /// Fewest features that a session and a profile must have in common.
    #[serde(default = "default_min_overlap")]
    pub min_feature_overlap: usize,
    /// Largest share of strangers that the chosen threshold may let in, from 0 to 1.
    #[serde(default = "default_dev_fmr_limit")]
    pub dev_false_match_limit: f64,
}

fn default_min_samples() -> usize {
    3
}

fn default_min_overlap() -> usize {
    1
}

fn default_dev_fmr_limit() -> f64 {
    0.05
}

impl Default for ContinuityConfig {
    fn default() -> Self {
        Self {
            min_samples: default_min_samples(),
            min_feature_overlap: default_min_overlap(),
            dev_false_match_limit: default_dev_fmr_limit(),
        }
    }
}

/// What a study may record, and for how long it keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivacyConfig {
    /// The plan warns once the study is older than this. Halbrand never deletes a study by itself.
    #[serde(default = "default_retention_days")]
    pub retention_days: u32,
    /// Always `false`, because Halbrand uses no features of the network.
    #[serde(default)]
    pub allow_network_features: bool,
    /// Always `true`, because a study never contains messages, code or the arguments of commands.
    #[serde(default = "default_true")]
    pub forbid_raw_content: bool,
}

fn default_retention_days() -> u32 {
    90
}

fn default_true() -> bool {
    true
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            retention_days: default_retention_days(),
            allow_network_features: false,
            forbid_raw_content: true,
        }
    }
}

/// What `study.toml` says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StudyConfig {
    /// The version of this file format, which is 1.
    pub version: u32,
    /// What the study asks.
    pub recipe: RecipeKind,
    /// What a name in `candidates` stands for. Reports repeat it. It changes no number.
    pub claim: ClaimLevel,
    /// The agents that are compared. Any other agent in the study is an outsider.
    #[serde(default)]
    pub candidates: Vec<String>,
    /// Context fields that every candidate should be seen under. The plan checks them.
    #[serde(default)]
    pub vary: Vec<String>,
    /// Context fields that define a group of related trials. Defaults to the task lineage.
    #[serde(default)]
    pub group_by: Vec<String>,
    /// What a model may see of a run.
    pub views: Vec<String>,
    /// The times after the start of a run at which the recording is cut off, in milliseconds. A
    /// study has these or `cutoffs_steps`.
    #[serde(default)]
    pub cutoffs_ms: Vec<i64>,
    /// Step numbers after which evidence is cut off, for traces without times.
    #[serde(default)]
    pub cutoffs_steps: Vec<i64>,
    /// The view and the cutoff that a training uses, such as `order_v1@20000`.
    pub primary: String,
    /// Whether a model must be tried on outsiders before it may name anyone.
    #[serde(default = "default_true")]
    pub outside_candidate_test: bool,
    /// Decides everything that is left to chance, such as which task goes into which part.
    #[serde(default = "default_seed")]
    pub seed: u64,
    /// What the audit asks.
    #[serde(default)]
    pub audit: AuditConfig,
    /// What the views count.
    #[serde(default)]
    pub extract: ExtractConfig,
    /// When a model may name an agent.
    #[serde(default)]
    pub gate: GateConfig,
    /// Settings for a study of kind [`RecipeKind::EnrolledContinuity`].
    #[serde(default)]
    pub continuity: Option<ContinuityConfig>,
    /// What is kept.
    #[serde(default)]
    pub privacy: PrivacyConfig,
}

fn default_seed() -> u64 {
    DEFAULT_SEED
}

impl StudyConfig {
    /// Whether the study counts steps because its traces have no times.
    pub fn in_steps(&self) -> bool {
        !self.cutoffs_steps.is_empty()
    }

    /// Where evidence is cut off, in [`cutoff_unit`](Self::cutoff_unit)s.
    pub fn cutoffs(&self) -> &[i64] {
        if self.in_steps() {
            &self.cutoffs_steps
        } else {
            &self.cutoffs_ms
        }
    }

    /// What the cutoffs count: `steps` or `ms`.
    pub fn cutoff_unit(&self) -> &'static str {
        if self.in_steps() {
            "steps"
        } else {
            "ms"
        }
    }

    /// Parses `primary` into `(view_name, cutoff)`.
    pub fn primary_target(&self) -> AnorResult<(&str, i64)> {
        let target = self.primary.split_once('@');
        let target = target.and_then(|(view, cutoff)| Some((view, cutoff.parse().ok()?)));
        target.ok_or_else(|| AnorError::MalformedStudy {
            detail: "primary must be a view and a cutoff, such as 'counts_v1@800'".to_string(),
        })
    }

    /// Runs semantic invariant checks on the parsed `study.toml`.
    pub fn validate(&self) -> AnorResult<()> {
        if self.version != 1 {
            return Err(AnorError::UnsupportedStudyVersion {
                found: self.version,
            });
        }
        if self.recipe == RecipeKind::Agent && self.candidates.len() < 2 {
            return Err(AnorError::MalformedStudy {
                detail: "agent recipe requires at least two declared candidates".to_string(),
            });
        }
        for (setting, names) in [
            ("candidates", &self.candidates),
            ("views", &self.views),
            ("vary", &self.vary),
            ("group_by", &self.group_by),
        ] {
            if let Some(detail) = problem_with_names(setting, names) {
                return Err(AnorError::MalformedStudy { detail });
            }
        }
        if self.views.is_empty() {
            return Err(AnorError::MalformedStudy {
                detail: "at least one permitted observation view must be specified".to_string(),
            });
        }
        if self.cutoffs_ms.is_empty() == self.cutoffs_steps.is_empty() {
            return Err(AnorError::MalformedStudy {
                detail: "a study needs either cutoffs_ms or cutoffs_steps".to_string(),
            });
        }
        let cutoffs = self.cutoffs();
        let setting = format!("cutoffs_{}", self.cutoff_unit());
        if cutoffs.iter().any(|&c| c <= 0) {
            return Err(AnorError::MalformedStudy {
                detail: format!("all {setting} must be strictly positive"),
            });
        }
        let mut sorted_cutoffs = cutoffs.to_vec();
        sorted_cutoffs.sort_unstable();
        sorted_cutoffs.dedup();
        if sorted_cutoffs.len() != cutoffs.len() {
            return Err(AnorError::MalformedStudy {
                detail: format!("{setting} lists a cutoff twice"),
            });
        }
        self.extract.validate()?;
        let vocabulary = self.extract.vocabulary.iter().flatten().enumerate();
        let kinds = vocabulary.map(|(i, kind)| (format!("vocabulary[{i}]"), kind));
        let target = self.extract.bit_target_kind.iter();
        let mut kinds = kinds.chain(target.map(|kind| ("bit_target_kind".to_owned(), kind)));
        if let Some((setting, _)) = kinds.find(|(_, kind)| kind.contains('/')) {
            return Err(AnorError::MalformedStudy {
                detail: format!(
                    "extract.{setting} has a '/', but no event of a study can have such a name"
                ),
            });
        }
        if let Some(detail) = self.audit.problem() {
            return Err(AnorError::MalformedStudy { detail });
        }
        if !(0.0..=1.0).contains(&self.gate.max_outsider_naming_rate) {
            return Err(AnorError::MalformedStudy {
                detail: "gate.max_outsider_naming_rate must be from 0 to 1".to_string(),
            });
        }
        let (primary_view, primary_cutoff) = self.primary_target()?;
        if !self.views.iter().any(|v| v == primary_view) {
            return Err(AnorError::MalformedStudy {
                detail: "primary names a view that is not listed in views".to_string(),
            });
        }
        if !cutoffs.contains(&primary_cutoff) {
            return Err(AnorError::MalformedStudy {
                detail: format!("primary names a cutoff that is not listed in {setting}"),
            });
        }
        let enrolled = self.recipe == RecipeKind::EnrolledContinuity;
        if enrolled != (self.claim == ClaimLevel::EnrolledContinuity) {
            return Err(AnorError::MalformedStudy {
                detail:
                    "recipe = 'enrolled_continuity' and claim = 'enrolled_continuity' go together"
                        .to_string(),
            });
        }
        if self.continuity.is_some() && !enrolled {
            return Err(AnorError::MalformedStudy {
                detail: "[continuity] applies only to recipe = 'enrolled_continuity'".to_string(),
            });
        }
        if let Some(ref c) = self.continuity {
            for (setting, least) in [
                ("min_samples", c.min_samples),
                ("min_feature_overlap", c.min_feature_overlap),
            ] {
                if least == 0 {
                    return Err(AnorError::MalformedStudy {
                        detail: format!(
                            "continuity.{setting} must be at least 1, or a comparison without \
                             evidence would count"
                        ),
                    });
                }
            }
            if !(0.0..=1.0).contains(&c.dev_false_match_limit) {
                return Err(AnorError::MalformedStudy {
                    detail: "continuity.dev_false_match_limit must be in [0.0, 1.0]".to_string(),
                });
            }
        }
        if self.privacy.allow_network_features {
            return Err(AnorError::MalformedStudy {
                detail: "privacy.allow_network_features cannot be enabled: no view reads network features".to_string(),
            });
        }
        if !self.privacy.forbid_raw_content {
            return Err(AnorError::MalformedStudy {
                detail:
                    "privacy.forbid_raw_content cannot be disabled in standard Halbrand studies"
                        .to_string(),
            });
        }
        Ok(())
    }
}

/// What is wrong with a list of names, if anything, such as `candidates[1] is listed twice`. Each
/// must be a name, and be there once.
#[must_use]
pub fn problem_with_names(list: &str, names: &[String]) -> Option<String> {
    let mut seen = HashSet::new();
    names.iter().enumerate().find_map(|(i, name)| {
        if !is_name(name) {
            Some(format!(
                "{list}[{i}] must be one line of at most {LONGEST_TEXT} characters, some of them \
                 visible"
            ))
        } else if !seen.insert(name) {
            Some(format!("{list}[{i}] is listed twice"))
        } else {
            None
        }
    })
}

/// Parses and validates a `study.toml` v1 document.
pub fn parse_study_toml(src: &str) -> AnorResult<StudyConfig> {
    let study: StudyConfig = serde_path_to_error::deserialize(toml::Deserializer::new(src))
        .map_err(|error| unreadable(src, &error.path().to_string(), error.inner()))?;
    study.validate()?;
    Ok(study)
}

/// Says where a `study.toml` is wrong and what belongs there, and leaves out what is there.
fn unreadable(src: &str, setting: &str, error: &toml::de::Error) -> AnorError {
    let message = error.message();
    let expected = match message.rsplit_once(", expected ") {
        Some((found, expected)) if !found.starts_with("unknown field") => Some(expected),
        _ => message.strip_prefix("wanted "),
    };
    let problem = match expected {
        Some(expected) => format!("{setting} must be {}", in_words(expected)),
        // Everything else names a setting at most.
        None => message.replace('\n', ", "),
    };
    let start = error.span().map_or(0, |span| span.start);
    let lines_before = src.bytes().take(start).filter(|b| *b == b'\n').count();
    AnorError::UnreadableStudy {
        line: lines_before + 1,
        problem,
    }
}

/// What the TOML library expected, for someone who does not know the types of Rust.
fn in_words(expected: &str) -> &str {
    match expected {
        "u32" => "a whole number from 0 to 4294967295",
        "u64" | "usize" => "a whole number from 0",
        "i64" => "a whole number",
        "f64" => "a number",
        "a boolean" => "true or false",
        "a string" | "string or table" => "text in quotes",
        "a sequence" => "a list",
        expected if expected.starts_with("struct ") => "a section",
        expected => expected,
    }
}
