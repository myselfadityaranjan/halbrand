use halbrand_anor::{ExtractConfig, InputMode};
use serde::{Deserialize, Serialize};

use crate::error::GilResult;

/// Settings of the views, the same in Python, Rust and the browser.
///
/// Fields left out of a JSON payload use their defaults; unknown fields are rejected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ExtractOptions {
    /// Action names that the counts, order and path views give a column.
    pub vocabulary: Vec<String>,
    /// The action that `counts_bit_v1` looks for in second place.
    pub bit_target_kind: String,
    /// Fewest gaps between events that `timing_v1` and `typing_v1` need.
    pub min_timing_pairs: usize,
    /// Fewest actions, not counting `point`, that `path_v1` needs.
    pub min_path_actions: usize,
    /// Longest pause between two scrolls of one burst, for `scroll_v1`.
    pub scroll_burst_pause_ms: i64,
    /// Input modes that `typing_v1` accepts.
    pub allowed_typing_modes: Vec<InputMode>,
    /// Input modes that `pointer_v1` accepts.
    pub allowed_pointer_modes: Vec<InputMode>,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            vocabulary: ["read", "open", "point", "scroll", "wait"]
                .map(String::from)
                .to_vec(),
            bit_target_kind: "read".to_string(),
            min_timing_pairs: 2,
            min_path_actions: 2,
            scroll_burst_pause_ms: 500,
            allowed_typing_modes: vec![InputMode::MouseKeyboard],
            allowed_pointer_modes: vec![InputMode::MouseKeyboard, InputMode::Programmatic],
        }
    }
}

impl From<&ExtractConfig> for ExtractOptions {
    /// What `study.toml` leaves out has its default.
    fn from(config: &ExtractConfig) -> Self {
        let set = config.clone();
        let usual = Self::default();
        Self {
            vocabulary: set.vocabulary.unwrap_or(usual.vocabulary),
            bit_target_kind: set.bit_target_kind.unwrap_or(usual.bit_target_kind),
            min_timing_pairs: set.min_timing_pairs.unwrap_or(usual.min_timing_pairs),
            min_path_actions: set.min_path_actions.unwrap_or(usual.min_path_actions),
            scroll_burst_pause_ms: set
                .scroll_burst_pause_ms
                .unwrap_or(usual.scroll_burst_pause_ms),
            allowed_typing_modes: set
                .allowed_typing_modes
                .unwrap_or(usual.allowed_typing_modes),
            allowed_pointer_modes: set
                .allowed_pointer_modes
                .unwrap_or(usual.allowed_pointer_modes),
        }
    }
}

impl From<ExtractOptions> for ExtractConfig {
    fn from(options: ExtractOptions) -> Self {
        Self {
            vocabulary: Some(options.vocabulary),
            bit_target_kind: Some(options.bit_target_kind),
            min_timing_pairs: Some(options.min_timing_pairs),
            min_path_actions: Some(options.min_path_actions),
            scroll_burst_pause_ms: Some(options.scroll_burst_pause_ms),
            allowed_typing_modes: Some(options.allowed_typing_modes),
            allowed_pointer_modes: Some(options.allowed_pointer_modes),
        }
    }
}

impl ExtractOptions {
    /// Refuses what `[extract]` in `study.toml` refuses, by the same rules.
    pub fn validate(&self) -> GilResult<()> {
        ExtractConfig::from(self.clone()).validate()?;
        Ok(())
    }
}
