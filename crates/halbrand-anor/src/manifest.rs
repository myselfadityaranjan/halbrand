use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{AnorError, AnorResult};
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

/// Portable `.hb/manifest.json` describing an immutable study run directory (Blueprint p. 13).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunManifest {
    pub schema_version: u32,
    pub study_revision: String,
    pub study_sha256: String,
    pub input_snapshot_sha256: String,
    pub extractor_versions: BTreeMap<String, String>,
    pub seed: u64,
    pub scope: String,
    pub owner: String,
    pub retention_days: u32,
    pub allowed_outputs: Vec<String>,
    #[serde(default)]
    pub view_descriptors: BTreeMap<String, ViewDescriptor>,
    #[serde(default)]
    pub artifact_checksums: BTreeMap<String, String>,
}

impl RunManifest {
    /// Serializes the manifest to canonical pretty JSON.
    pub fn to_json_pretty(&self) -> AnorResult<String> {
        serde_json::to_string_pretty(self).map_err(|e| AnorError::Json(e.to_string()))
    }

    /// Parses a manifest from JSON text.
    pub fn from_json(src: &str) -> AnorResult<Self> {
        let m: Self = serde_json::from_str(src).map_err(|e| AnorError::Json(e.to_string()))?;
        if m.schema_version != BUNDLE_FORMAT {
            return Err(AnorError::UnsupportedStudyVersion {
                found: m.schema_version,
            });
        }
        Ok(m)
    }
}

/// Frozen compatibility specification carried alongside a trained model bundle (Blueprint pp. 26, 32, 40).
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
/// before inference. Reordering two columns while preserving array shape fails explicitly
/// (Blueprint Fault 10).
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
