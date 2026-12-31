use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::error::{AnorError, AnorResult};
use crate::json::read_stored_json;
use crate::schema::{PhysicalUnit, ViewDescriptor};

/// Computes a lowercase hexadecimal SHA-256 digest.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Version of the `.hb` layout. Version 1 was v0.1.0, which stored pickled models.
pub const BUNDLE_FORMAT: u32 = 2;

/// `manifest.json` of a `.hb` study: what the study is, and the checksum of every file in it.
///
/// This is the only definition of the file. Fields that this version does not know end up in
/// `other` and are written back, so rewriting a manifest never loses any.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunManifest {
    pub schema_version: u32,
    pub study_revision: String,
    /// Checksum of the `study.toml` that the last plan accepted.
    pub study_sha256: String,
    /// Checksum over the checksums of all tables.
    pub input_snapshot_sha256: String,
    pub extractor_versions: BTreeMap<String, String>,
    pub seed: u64,
    pub scope: String,
    pub owner: String,
    /// When the study was created. Studies from before this was recorded have none.
    #[serde(default)]
    pub created_at: Option<String>,
    pub retention_days: u32,
    pub allowed_outputs: Vec<String>,
    #[serde(default)]
    pub view_descriptors: BTreeMap<String, ViewDescriptor>,
    #[serde(default)]
    pub artifact_checksums: BTreeMap<String, String>,
    /// The version of Halbrand that wrote each model and report. Studies from before this was
    /// recorded have none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub written_by: BTreeMap<String, String>,
    /// The settings that produced the splits, or `None` if someone supplied the splits.
    #[serde(default)]
    pub splits_made_with: Option<Value>,
    /// Every look at the test set. It is required, so that nobody can lose it by leaving it out.
    pub test_set_openings: Vec<TestOpening>,
    /// How often the bundle was changed. It shows whether a copy of the manifest is current.
    #[serde(default)]
    pub changes: u64,
    /// Whether the agents were compared on all tasks before some were kept for the test.
    #[serde(default, skip_serializing_if = "is_false")]
    pub checked_before_split: bool,
    /// How the traces were read, for a study that was imported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported_with: Option<ImportedWith>,
    #[serde(flatten)]
    pub other: BTreeMap<String, Value>,
}

fn is_false(flag: &bool) -> bool {
    !flag
}

/// How a study was imported, so that anyone can see later how the actions were counted.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportedWith {
    /// The version of Halbrand, which decides what the tools do that no own rule names.
    pub halbrand: String,
    /// Where the path of a file names the harness, the agent and the task.
    pub layout: String,
    /// The user's own rules for tools, with the same content as the file that held them.
    #[serde(default)]
    pub tools: BTreeMap<String, Value>,
    /// How many warnings the import gave. Their text is only in the report of the import, which
    /// falls with the first trial that is withdrawn.
    #[serde(default)]
    pub warnings: usize,
}

/// One look at the sealed test set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestOpening {
    pub opened_at: String,
    /// The models that were scored, by name, with the checksums of their files.
    pub models: BTreeMap<String, String>,
    /// The trials of the test set. Only the first opening lists them, for later ones to compare
    /// with. Openings from before this was recorded have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trials: Option<BTreeSet<String>>,
    #[serde(flatten)]
    pub other: BTreeMap<String, Value>,
}

impl RunManifest {
    /// Parses a manifest from JSON text.
    pub fn from_json(src: &str) -> AnorResult<Self> {
        #[derive(Deserialize)]
        struct Format {
            schema_version: u32,
        }
        // Other formats have other fields, so this has to be known before reading the rest.
        let format: Format = read_stored_json(src)?;
        if format.schema_version != BUNDLE_FORMAT {
            return Err(AnorError::UnsupportedBundleFormat {
                found: format.schema_version,
                expected: BUNDLE_FORMAT,
            });
        }
        read_stored_json(src)
    }

    /// The trials of the first test, which every later one is compared with.
    #[must_use]
    pub fn first_test_trials(&self) -> Option<&BTreeSet<String>> {
        let mut openings = self.test_set_openings.iter();
        openings.find_map(|opening| opening.trials.as_ref())
    }
}

/// What a trained model expects of the features it scores.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundleCompatibilitySpec {
    pub model_id: String,
    pub view_name: String,
    pub view_revision: String,
    pub cutoff_ms: i64,
    pub candidate_set_version: String,
    pub feature_names: Vec<String>,
    pub units: Vec<PhysicalUnit>,
    pub supported_profiles: Vec<String>,
}

/// Verifies strict feature-order, unit, revision, cutoff, and candidate-set compatibility
/// before inference. Two columns that changed places are refused, although the shape is the same.
pub fn verify_bundle_compatibility(
    expected: &BundleCompatibilitySpec,
    actual: &BundleCompatibilitySpec,
) -> AnorResult<()> {
    if expected.view_name != actual.view_name {
        return Err(AnorError::IncompatibleBundle {
            field: "view_name".to_string(),
            expected: expected.view_name.clone(),
            found: actual.view_name.clone(),
        });
    }
    if expected.view_revision != actual.view_revision {
        return Err(AnorError::IncompatibleBundle {
            field: "view_revision".to_string(),
            expected: expected.view_revision.clone(),
            found: actual.view_revision.clone(),
        });
    }
    if expected.cutoff_ms != actual.cutoff_ms {
        return Err(AnorError::IncompatibleBundle {
            field: "cutoff_ms".to_string(),
            expected: expected.cutoff_ms.to_string(),
            found: actual.cutoff_ms.to_string(),
        });
    }
    if expected.candidate_set_version != actual.candidate_set_version {
        return Err(AnorError::IncompatibleBundle {
            field: "candidate_set_version".to_string(),
            expected: expected.candidate_set_version.clone(),
            found: actual.candidate_set_version.clone(),
        });
    }
    if expected.feature_names.len() != actual.feature_names.len() {
        return Err(AnorError::IncompatibleBundle {
            field: "feature_names.len".to_string(),
            expected: expected.feature_names.len().to_string(),
            found: actual.feature_names.len().to_string(),
        });
    }
    for (idx, (exp_col, act_col)) in expected
        .feature_names
        .iter()
        .zip(actual.feature_names.iter())
        .enumerate()
    {
        if exp_col != act_col {
            return Err(AnorError::ColumnOrderMismatch {
                index: idx,
                expected: exp_col.clone(),
                found: act_col.clone(),
            });
        }
    }
    if expected.units != actual.units {
        return Err(AnorError::IncompatibleBundle {
            field: "units".to_string(),
            expected: format!("{:?}", expected.units),
            found: format!("{:?}", actual.units),
        });
    }
    Ok(())
}
