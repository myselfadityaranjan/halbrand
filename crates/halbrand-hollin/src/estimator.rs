//! The estimators a study can train, by name.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;
use std::sync::atomic::AtomicBool;

use halbrand_math::{largest, Matrix};
use serde::{Deserialize, Serialize};

use crate::error::{HollinError, HollinResult};
use crate::features::{check_finite, Evidence};
use crate::linear::LinearModel;
use crate::tree::Tree;

const MIN_SUPPORT: usize = 5;
const MIN_PURITY: f64 = 0.75;

/// The kinds of models that can be trained.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EstimatorName {
    /// Always scores the most common agent highest.
    Majority,
    /// Logistic regression on the one feature that works best on the fit trials.
    SingleFeature,
    /// Looks up which agent usually leaves exactly this evidence.
    CellPurity,
    /// Logistic regression on all features.
    Logistic,
    /// Logistic regression trained on per-runner residualized features to neutralize harness shifts.
    ResidualLogistic,
    /// A small decision tree.
    WhiteTree,
}

/// What the scores of an estimator depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelInput {
    /// The numbers of a view.
    FeatureVector,
    /// The key of a run.
    ExactKey,
}

impl ModelInput {
    /// The name of this kind of input, as reports write it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FeatureVector => "feature_vector",
            Self::ExactKey => "exact_key",
        }
    }
}

impl EstimatorName {
    /// Every kind of model.
    pub const ALL: [Self; 6] = [
        Self::Majority,
        Self::SingleFeature,
        Self::CellPurity,
        Self::Logistic,
        Self::ResidualLogistic,
        Self::WhiteTree,
    ];

    /// The name, as settings and reports write it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Majority => "majority",
            Self::SingleFeature => "single_feature",
            Self::CellPurity => "cell_purity",
            Self::Logistic => "logistic",
            Self::ResidualLogistic => "residual_logistic",
            Self::WhiteTree => "white_tree",
        }
    }

    /// What such a model reads.
    pub fn input(self) -> ModelInput {
        match self {
            Self::CellPurity => ModelInput::ExactKey,
            _ => ModelInput::FeatureVector,
        }
    }
}

impl fmt::Display for EstimatorName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for EstimatorName {
    type Err = HollinError;

    fn from_str(name: &str) -> HollinResult<Self> {
        Self::ALL
            .into_iter()
            .find(|known| known.as_str() == name)
            .ok_or_else(|| HollinError::UnknownEstimator {
                found: name.to_string(),
                expected: Self::ALL.map(Self::as_str).join(", "),
            })
    }
}

/// How an estimator turns scaled features into a score for each agent.
#[derive(Debug, Clone, PartialEq)]
pub enum Scorer {
    Priors(Vec<f64>),
    OneFeature { column: usize, linear: LinearModel },
    Linear(LinearModel),
    Tree(Tree),
}

impl Scorer {
    pub fn scores(&self, features: &[f64]) -> Vec<f64> {
        match self {
            Self::Priors(priors) => priors.clone(),
            Self::OneFeature { column, linear } => {
                linear.probabilities(&features[*column..=*column])
            }
            Self::Linear(linear) => linear.probabilities(features),
            Self::Tree(tree) => tree.probabilities(features),
        }
    }

    pub fn majority(labels: &[usize], classes: usize) -> Self {
        let mut priors = vec![0.0; classes];
        for &label in labels {
            priors[label] += 1.0;
        }
        priors.iter_mut().for_each(|p| *p /= labels.len() as f64);
        Self::Priors(priors)
    }

    /// Checks a scorer that was read from a file.
    pub(crate) fn check(&self, columns: usize, classes: usize) -> HollinResult<()> {
        match self {
            Self::Priors(priors) => check_finite("priors", priors, classes),
            Self::OneFeature { linear, .. } => linear.check(1, classes),
            Self::Linear(linear) => linear.check(columns, classes),
            Self::Tree(tree) => tree.check(columns, classes),
        }
    }

    /// Fits every feature on its own and keeps the first that names the most fit trials right.
    pub fn one_feature(
        x: &Matrix,
        labels: &[usize],
        classes: usize,
        stop: &AtomicBool,
    ) -> HollinResult<Self> {
        let mut best: Option<(usize, Self)> = None;
        for column in 0..x.columns() {
            let alone = Matrix::from_rows(1, x.column(column).map(|value| [value]));
            let linear = LinearModel::fit(&alone, labels, classes, stop)?;
            let trials = alone.rows().zip(labels);
            let right = trials
                .filter(|(row, label)| linear.predict(row) == **label)
                .count();
            if best.as_ref().is_none_or(|(most, _)| right > *most) {
                best = Some((right, Self::OneFeature { column, linear }));
            }
        }
        best.map(|(_, scorer)| scorer)
            .ok_or(HollinError::NotSettled)
    }
}

/// How often each exact key belonged to each agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "CellFile", into = "CellFile")]
pub struct CellTable {
    pub min_support: usize,
    pub min_purity: f64,
    cells: BTreeMap<String, Cell>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Cell {
    support: usize,
    shares: Vec<f64>,
}

/// What the table says about one key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CellAnswer {
    Unseen,
    /// The most common agent, by position, if the key is common and pure enough to rely on.
    Seen {
        best: usize,
        reliable: bool,
    },
}

impl CellTable {
    pub fn count(fit: &Evidence, labels: &[usize], classes: usize) -> Self {
        let mut counts: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (key, &label) in fit.keys().zip(labels) {
            if let Some(key) = key {
                counts.entry(key).or_insert_with(|| vec![0; classes])[label] += 1;
            }
        }
        let cells = counts.into_iter().map(|(key, counts)| {
            let support = counts.iter().sum();
            let shares = counts.iter().map(|c| *c as f64 / support as f64).collect();
            (key.to_string(), Cell { support, shares })
        });
        Self {
            min_support: MIN_SUPPORT,
            min_purity: MIN_PURITY,
            cells: cells.collect(),
        }
    }

    pub fn look_up(&self, key: &str) -> CellAnswer {
        let Some(cell) = self.cells.get(key) else {
            return CellAnswer::Unseen;
        };
        // Classes are sorted by name, so the first of equally common agents is used.
        let (best, purity) = largest(&cell.shares).unwrap_or((0, 0.0));
        CellAnswer::Seen {
            best,
            reliable: cell.support >= self.min_support && purity >= self.min_purity,
        }
    }

    /// The share of each agent among fit trials with this key, or zeros for an unseen key.
    pub fn scores(&self, key: Option<&str>, classes: usize) -> Vec<f64> {
        key.and_then(|key| self.cells.get(key))
            .map_or_else(|| vec![0.0; classes], |cell| cell.shares.clone())
    }

    pub(crate) fn check(&self, classes: usize) -> HollinResult<()> {
        check_finite("min_purity", &[self.min_purity], 1)?;
        self.cells
            .values()
            .try_for_each(|cell| check_finite("shares", &cell.shares, classes))
    }
}

impl From<CellTable> for CellFile {
    fn from(table: CellTable) -> Self {
        let cells = table.cells.into_iter();
        Self {
            min_support: table.min_support,
            min_purity: table.min_purity,
            cells: cells.map(|(key, cell)| KeyedCell { key, cell }).collect(),
        }
    }
}

impl From<CellFile> for CellTable {
    fn from(file: CellFile) -> Self {
        Self {
            min_support: file.min_support,
            min_purity: file.min_purity,
            cells: file.cells.into_iter().map(|c| (c.key, c.cell)).collect(),
        }
    }
}

/// The table as it is written in a model file.
#[derive(Clone, Serialize, Deserialize)]
struct CellFile {
    min_support: usize,
    min_purity: f64,
    cells: Vec<KeyedCell>,
}

#[derive(Clone, Serialize, Deserialize)]
struct KeyedCell {
    key: String,
    #[serde(flatten)]
    cell: Cell,
}
