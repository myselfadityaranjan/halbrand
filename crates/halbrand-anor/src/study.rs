use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::error::{AnorError, AnorResult};
use crate::schema::{
    is_name, validate_identifier, ClaimLevel, InputMode, RecipeKind, LONGEST_TEXT,
};
use crate::text::{printable, shortened};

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
    pub fn check(&self) -> Result<(), String> {
        if self.min_complete_blocks == 0 {
            return Err(
                "the audit target must be at least 1 complete block, because every study \
                 completes 0 (min_complete_blocks is 0)"
                    .to_string(),
            );
        }
        if self.solver_width_cap > MAX_SOLVER_WIDTH_CAP {
            return Err(format!(
                "solver_width_cap can be at most {MAX_SOLVER_WIDTH_CAP} (got {}); wider tables \
                 are solved by a search that needs no such setting",
                self.solver_width_cap
            ));
        }
        Ok(())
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bit_target_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_timing_pairs: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_path_actions: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll_burst_pause_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_typing_modes: Option<Vec<InputMode>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_pointer_modes: Option<Vec<InputMode>>,
}

impl ExtractConfig {
    /// Refuses settings under which no view could work. The extractors use the same rules.
    pub fn validate(&self) -> AnorResult<()> {
        if let Some(vocabulary) = &self.vocabulary {
            if vocabulary.is_empty() {
                return Err(AnorError::MalformedStudy {
                    detail: "extract.vocabulary cannot be empty".to_string(),
                });
            }
            let mut seen = HashSet::new();
            for token in vocabulary {
                validate_identifier(&format!("'{token}' in extract.vocabulary"), token, 48)?;
                if !seen.insert(token.as_str()) {
                    return Err(AnorError::MalformedStudy {
                        detail: format!("extract.vocabulary lists '{token}' more than once"),
                    });
                }
            }
        }
        if let Some(kind) = &self.bit_target_kind {
            validate_identifier("extract.bit_target_kind", kind, 48)?;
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
        if let Some(pause) = self.scroll_burst_pause_ms.filter(|&pause| pause < 0) {
            return Err(AnorError::MalformedStudy {
                detail: format!("extract.scroll_burst_pause_ms cannot be negative (got {pause})"),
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
    #[serde(default = "default_min_samples")]
    pub min_samples: usize,
    #[serde(default = "default_min_overlap")]
    pub min_feature_overlap: usize,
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
    #[serde(default = "default_retention_days")]
    pub retention_days: u32,
    #[serde(default)]
    pub allow_network_features: bool,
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
    pub version: u32,
    pub recipe: RecipeKind,
    pub claim: ClaimLevel,
    #[serde(default)]
    pub candidates: Vec<String>,
    /// Context fields that every candidate should be seen under. The plan checks them.
    #[serde(default)]
    pub vary: Vec<String>,
    /// Context fields that define a group of related trials. Defaults to the task lineage.
    #[serde(default)]
    pub group_by: Vec<String>,
    pub views: Vec<String>,
    /// Server times at which evidence is cut off. A study has these or `cutoffs_steps`.
    #[serde(default)]
    pub cutoffs_ms: Vec<i64>,
    /// Step numbers after which evidence is cut off, for traces without times.
    #[serde(default)]
    pub cutoffs_steps: Vec<i64>,
    pub primary: String,
    #[serde(default = "default_true")]
    pub outside_candidate_test: bool,
    #[serde(default = "default_seed")]
    pub seed: u64,
    #[serde(default)]
    pub audit: AuditConfig,
    #[serde(default)]
    pub extract: ExtractConfig,
    #[serde(default)]
    pub gate: GateConfig,
    #[serde(default)]
    pub continuity: Option<ContinuityConfig>,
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
        let Some((view, ms_str)) = self.primary.split_once('@') else {
            return Err(AnorError::MalformedStudy {
                detail: format!(
                    "primary target '{}' must have format '<view>@<cutoff>'",
                    self.primary
                ),
            });
        };
        let cutoff: i64 = ms_str.parse().map_err(|_| AnorError::MalformedStudy {
            detail: format!(
                "invalid cutoff integer in primary target '{}'",
                self.primary
            ),
        })?;
        Ok((view, cutoff))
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
            check_names(setting, names)?;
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
        let vocabulary = self.extract.vocabulary.iter().flatten();
        let names = vocabulary.chain(&self.extract.bit_target_kind);
        if let Some(name) = names.clone().find(|name| name.contains('/')) {
            return Err(AnorError::MalformedStudy {
                detail: format!(
                    "[extract] names the action '{name}', but no event of a study can have a name \
                     with '/'"
                ),
            });
        }
        let audit = self.audit.check();
        audit.map_err(|detail| AnorError::MalformedStudy { detail })?;
        let limit = self.gate.max_outsider_naming_rate;
        if !(0.0..=1.0).contains(&limit) {
            return Err(AnorError::MalformedStudy {
                detail: format!("gate.max_outsider_naming_rate must be from 0 to 1 (got {limit})"),
            });
        }
        let (primary_view, primary_cutoff) = self.primary_target()?;
        if !self.views.iter().any(|v| v == primary_view) {
            return Err(AnorError::MalformedStudy {
                detail: format!("primary view '{primary_view}' is not listed in views"),
            });
        }
        if !cutoffs.contains(&primary_cutoff) {
            return Err(AnorError::MalformedStudy {
                detail: format!("primary cutoff {primary_cutoff} is not listed in {setting}"),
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

/// A name in a list must be one that a label or a context field can have, and be there once.
fn check_names(setting: &str, names: &[String]) -> AnorResult<()> {
    let mut seen = HashSet::new();
    for name in names {
        let problem = if name.is_empty() {
            "lists an empty name".to_string()
        } else if !is_name(name) {
            format!(
                "lists '{}', which is not one line of at most {LONGEST_TEXT} characters",
                shortened(name, 80)
            )
        } else if !seen.insert(name) {
            format!("lists '{}' twice", printable(name))
        } else {
            continue;
        };
        return Err(AnorError::MalformedStudy {
            detail: format!("{setting} {problem}"),
        });
    }
    Ok(())
}

/// What is wrong with a TOML file, on one line.
pub fn toml_problem(src: &str, error: &toml::de::Error) -> String {
    let message = error.message().replace('\n', ", ");
    match error.span().and_then(|span| src.get(..span.start)) {
        Some(before) => format!("line {}: {message}", before.matches('\n').count() + 1),
        None => message,
    }
}

/// Parses and validates a `study.toml` v1 document.
pub fn parse_study_toml(src: &str) -> AnorResult<StudyConfig> {
    let cfg: StudyConfig =
        toml::from_str(src).map_err(|e| AnorError::TomlParse(toml_problem(src, &e)))?;
    cfg.validate()?;
    Ok(cfg)
}
