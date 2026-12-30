//! Decision trees, grown exactly as scikit-learn grows them for the same seed.

use std::sync::atomic::{AtomicBool, Ordering};

use halbrand_math::Matrix;
use serde::{Deserialize, Serialize};

use crate::error::{HollinError, HollinResult};
use crate::features::check_finite;

const DEEPEST: usize = 5;
const SMALLEST_LEAF: usize = 3;
/// Values closer than this are not told apart.
const SAME: f32 = 1e-7;

/// A tree whose first node is the root. Children always come after their parent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "TreeFile", into = "TreeFile")]
pub struct Tree {
    nodes: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq)]
struct Node {
    /// How common each class is among the training rows that reach this node.
    shares: Vec<f64>,
    split: Option<Split>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Split {
    column: usize,
    threshold: f64,
    left: usize,
    right: usize,
}

impl Tree {
    /// `labels` are class numbers below `classes`. The seed decides between equally good splits.
    /// Once `stop` is true, nothing more is split, so the tree is not finished then.
    pub fn grow(
        x: &Matrix,
        labels: &[usize],
        classes: usize,
        seed: u64,
        stop: &AtomicBool,
    ) -> Self {
        let mut grower = Grower {
            columns: (0..x.columns())
                .map(|c| x.column(c).map(|v| v as f32).collect())
                .collect(),
            labels,
            classes,
            draw: ColumnDraw::new(x.columns(), seed),
            nodes: Vec::new(),
            stop,
        };
        let everyone: Vec<usize> = (0..labels.len()).collect();
        grower.grow(everyone, 0, 0);
        Self {
            nodes: grower.nodes,
        }
    }

    /// The class shares of the leaf that these features lead to.
    pub fn probabilities(&self, features: &[f64]) -> Vec<f64> {
        let mut node = &self.nodes[0];
        while let Some(split) = node.split {
            // Thresholds were chosen between values in single precision.
            let goes_left = f64::from(features[split.column] as f32) <= split.threshold;
            node = &self.nodes[if goes_left { split.left } else { split.right }];
        }
        node.shares.clone()
    }

    /// Checks a tree that was read from a file.
    pub(crate) fn check(&self, columns: usize, classes: usize) -> HollinResult<()> {
        for node in &self.nodes {
            check_finite("leaf_shares", &node.shares, classes)?;
            if node.split.is_some_and(|split| split.column >= columns) {
                return Err(malformed("the tree splits on an unknown feature"));
            }
        }
        Ok(())
    }
}

fn malformed(detail: &str) -> HollinError {
    HollinError::MalformedModel {
        detail: detail.to_string(),
    }
}

struct Grower<'a> {
    columns: Vec<Vec<f32>>,
    labels: &'a [usize],
    classes: usize,
    draw: ColumnDraw,
    nodes: Vec<Node>,
    stop: &'a AtomicBool,
}

impl Grower<'_> {
    /// Adds a node for these rows and everything below it, and returns its position.
    /// `constant` columns at the front of the draw are known to be the same in all rows.
    fn grow(&mut self, rows: Vec<usize>, depth: usize, constant: usize) -> usize {
        let mut counts = vec![0.0; self.classes];
        for &row in &rows {
            counts[self.labels[row]] += 1.0;
        }
        let position = self.nodes.len();
        self.nodes.push(Node {
            shares: counts.iter().map(|c| c / rows.len() as f64).collect(),
            split: None,
        });
        let is_done =
            depth == DEEPEST || rows.len() < 2 * SMALLEST_LEAF || gini(&counts) <= f64::EPSILON;
        if is_done || self.stop.load(Ordering::Relaxed) {
            return position;
        }
        let (best, constant) = self.best_split(&rows, &counts, constant);
        let Some((column, threshold)) = best else {
            return position;
        };
        let values = &self.columns[column];
        let (left, right) = rows
            .into_iter()
            .partition(|&row| f64::from(values[row]) <= threshold);
        let left = self.grow(left, depth + 1, constant);
        let right = self.grow(right, depth + 1, constant);
        self.nodes[position].split = Some(Split {
            column,
            threshold,
            left,
            right,
        });
        position
    }

    /// The column and threshold with the purest children, and the number of columns now known to be
    /// constant.
    fn best_split(
        &mut self,
        rows: &[usize],
        counts: &[f64],
        constant: usize,
    ) -> (Option<(usize, f64)>, usize) {
        let mut best = None;
        let mut best_value = f64::NEG_INFINITY;
        let mut round = self.draw.start(constant);
        while let Some(column) = round.next_column() {
            let values = &self.columns[column];
            let mut sorted: Vec<(f32, usize)> =
                rows.iter().map(|&r| (values[r], self.labels[r])).collect();
            sorted.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            if sorted[sorted.len() - 1].0 <= sorted[0].0 + SAME {
                round.was_constant();
                continue;
            }
            round.was_useful();
            let mut left = vec![0.0; counts.len()];
            for (at, pair) in sorted.windows(2).enumerate() {
                left[pair[0].1] += 1.0;
                let (on_left, on_right) = (at + 1, sorted.len() - at - 1);
                if pair[1].0 <= pair[0].0 + SAME || on_left.min(on_right) < SMALLEST_LEAF {
                    continue;
                }
                let right: Vec<f64> = counts.iter().zip(&left).map(|(all, l)| all - l).collect();
                let value = -(on_right as f64) * gini(&right) - on_left as f64 * gini(&left);
                if value > best_value {
                    best_value = value;
                    let threshold = f64::from(pair[0].0) / 2.0 + f64::from(pair[1].0) / 2.0;
                    best = Some((column, threshold));
                }
            }
        }
        let constant = round.finish();
        (best, constant)
    }
}

/// How mixed the classes are: 0 when there is only one.
fn gini(counts: &[f64]) -> f64 {
    let total: f64 = counts.iter().sum();
    let squares: f64 = counts.iter().map(|c| c * c).sum();
    1.0 - squares / (total * total)
}

/// Draws the columns of each node in a random order that depends only on the seed.
///
/// Two columns can split the rows equally well. The first one drawn is then used, so this must
/// follow scikit-learn's own order for a study to keep getting the tree it always got.
struct ColumnDraw {
    order: Vec<usize>,
    constants: Vec<usize>,
    random: u32,
}

impl ColumnDraw {
    fn new(columns: usize, seed: u64) -> Self {
        Self {
            order: (0..columns).collect(),
            constants: (0..columns).collect(),
            random: first_numpy_draw((seed ^ (seed >> 32)) as u32),
        }
    }

    fn start(&mut self, known_constant: usize) -> Round<'_> {
        Round {
            undrawn_end: self.order.len(),
            draw: self,
            known_constant,
            skipped: 0,
            found_constant: 0,
            current: 0,
        }
    }

    fn below(&mut self, bound: usize) -> usize {
        self.random = self.random.max(1);
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        (self.random % (1 << 31)) as usize % bound
    }
}

/// The draw of one node. `order` holds, one after the other: known constant columns already
/// skipped, those not drawn yet, constant columns found here, undrawn columns, useful columns.
struct Round<'a> {
    draw: &'a mut ColumnDraw,
    undrawn_end: usize,
    known_constant: usize,
    skipped: usize,
    found_constant: usize,
    current: usize,
}

impl Round<'_> {
    fn next_column(&mut self) -> Option<usize> {
        while self.undrawn_end > self.known_constant + self.found_constant {
            let choices = self.undrawn_end - self.found_constant - self.skipped;
            let drawn = self.skipped + self.draw.below(choices);
            if drawn < self.known_constant {
                self.draw.order.swap(self.skipped, drawn);
                self.skipped += 1;
            } else {
                self.current = drawn + self.found_constant;
                return Some(self.draw.order[self.current]);
            }
        }
        None
    }

    fn was_constant(&mut self) {
        let constant = self.known_constant + self.found_constant;
        self.draw.order.swap(self.current, constant);
        self.found_constant += 1;
    }

    fn was_useful(&mut self) {
        self.undrawn_end -= 1;
        self.draw.order.swap(self.undrawn_end, self.current);
    }

    /// Restores the order of the known constant columns, which sibling nodes rely on.
    fn finish(self) -> usize {
        let ColumnDraw {
            order, constants, ..
        } = self.draw;
        let known = self.known_constant;
        let constant = known + self.found_constant;
        order[..known].copy_from_slice(&constants[..known]);
        constants[known..constant].copy_from_slice(&order[known..constant]);
        constant
    }
}

/// `numpy.random.RandomState(seed).randint(0, 2**31 - 1)`, which seeds scikit-learn's trees.
fn first_numpy_draw(seed: u32) -> u32 {
    const SIZE: usize = 624;
    const SHIFT: usize = 397;
    let mut state = [seed; SIZE];
    for i in 1..SIZE {
        let last = state[i - 1];
        state[i] = (last ^ (last >> 30))
            .wrapping_mul(1_812_433_253)
            .wrapping_add(i as u32);
    }
    (0..SIZE - SHIFT)
        .map(|i| {
            let mixed = (state[i] & (1 << 31)) | (state[i + 1] & !(1 << 31));
            let mut word = state[i + SHIFT] ^ (mixed >> 1) ^ ((mixed & 1) * 0x9908_b0df);
            word ^= word >> 11;
            word ^= (word << 7) & 0x9d2c_5680;
            word ^= (word << 15) & 0xefc6_0000;
            (word ^ (word >> 18)) & !(1 << 31)
        })
        .find(|word| *word < (1 << 31) - 1)
        .unwrap_or(0)
}

/// The tree as parallel lists, one entry per node. A leaf has the children -1.
#[derive(Clone, Serialize, Deserialize)]
struct TreeFile {
    left: Vec<i64>,
    right: Vec<i64>,
    feature: Vec<i64>,
    threshold: Vec<f64>,
    leaf_shares: Vec<Vec<f64>>,
}

const NO_CHILD: i64 = -1;
const NO_COLUMN: i64 = -2;

impl From<Tree> for TreeFile {
    fn from(tree: Tree) -> Self {
        let list = |field: fn(Split) -> usize, none: i64| {
            let nodes = tree.nodes.iter();
            nodes
                .map(|n| n.split.map_or(none, |s| field(s) as i64))
                .collect()
        };
        Self {
            left: list(|s| s.left, NO_CHILD),
            right: list(|s| s.right, NO_CHILD),
            feature: list(|s| s.column, NO_COLUMN),
            threshold: tree
                .nodes
                .iter()
                .map(|n| n.split.map_or(NO_COLUMN as f64, |s| s.threshold))
                .collect(),
            leaf_shares: tree.nodes.into_iter().map(|n| n.shares).collect(),
        }
    }
}

impl TryFrom<TreeFile> for Tree {
    type Error = HollinError;

    fn try_from(file: TreeFile) -> HollinResult<Self> {
        let n = file.left.len();
        let lists = [file.right.len(), file.feature.len(), file.threshold.len()];
        if n == 0 || lists.iter().any(|len| *len != n) || file.leaf_shares.len() != n {
            return Err(malformed("the tree is empty or its lists differ in length"));
        }
        check_finite("threshold", &file.threshold, n)?;
        let nodes = file.leaf_shares.into_iter().enumerate();
        let nodes = nodes.map(|(at, shares)| {
            let (left, right) = (file.left[at], file.right[at]);
            if left == NO_CHILD && right == NO_CHILD {
                return Ok(Node {
                    shares,
                    split: None,
                });
            }
            // Children always come later, so every walk down the tree ends.
            let child = |c: i64| usize::try_from(c).ok().filter(|c| (at + 1..n).contains(c));
            let column = usize::try_from(file.feature[at]).ok();
            let (Some(left), Some(right), Some(column)) = (child(left), child(right), column)
            else {
                return Err(malformed("tree children are out of order"));
            };
            let threshold = file.threshold[at];
            Ok(Node {
                shares,
                split: Some(Split {
                    column,
                    threshold,
                    left,
                    right,
                }),
            })
        });
        Ok(Self {
            nodes: nodes.collect::<HollinResult<_>>()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grow(x: &Matrix, labels: &[usize], classes: usize, seed: u64) -> Tree {
        Tree::grow(x, labels, classes, seed, &AtomicBool::new(false))
    }

    #[test]
    fn equally_good_splits_are_chosen_as_scikit_learn_chooses_them() {
        let value = |row: usize, column: usize| (row * row + 3 * column * row + column) % 5 / 2;
        let row = |row| (0..4).map(|c| value(row, c) as f64).collect::<Vec<_>>();
        let labels: Vec<usize> = (0..20).map(|row| row * 7 / 3 % 3).collect();
        let x = Matrix::from_rows(4, (0..20).map(row));
        let tree = TreeFile::from(grow(&x, &labels, 3, 2));
        // From DecisionTreeClassifier(max_depth=5, min_samples_leaf=3, random_state=2).
        assert_eq!(tree.feature, [0, 2, 1, -2, -2, -2, 3, -2, -2]);
        assert_eq!(
            tree.threshold,
            [1.0, 1.5, 1.0, -2.0, -2.0, -2.0, 1.0, -2.0, -2.0]
        );
    }

    /// The first column is constant, and the third one is below the first split. How they are drawn
    /// decides which of the other two is used there.
    #[test]
    fn constant_columns_are_skipped_as_scikit_learn_skips_them() {
        let value = |row: usize, column: usize| (row * row + 3 * column * row + column) % 4 / 2;
        let row = |row| (0..4).map(|c| value(row, c) as f64).collect::<Vec<_>>();
        let labels: Vec<usize> = (0..24).map(|r| (r * 7 / 3 + r * r / 5) % 3).collect();
        let x = Matrix::from_rows(4, (0..24).map(row));
        let tree = TreeFile::from(Tree::grow(&x, &labels, 3, 0));
        // From DecisionTreeClassifier(max_depth=5, min_samples_leaf=3, random_state=0).
        assert_eq!(tree.feature, [2, 1, -2, -2, 1, -2, -2]);
        assert_eq!(tree.threshold, [0.5, 0.5, -2.0, -2.0, 0.5, -2.0, -2.0]);
    }

    /// It has impure nodes at the lowest level on both sides, and some with five rows, which is one
    /// too few to split.
    #[test]
    fn a_deep_tree_is_the_one_that_scikit_learn_grows() {
        let value =
            |row: usize, column: usize| (2 * row * row + 3 * column * row + column) % 11 / 2;
        let row = |row| (0..4).map(|c| value(row, c) as f64).collect::<Vec<_>>();
        let labels: Vec<usize> = (0..60).map(|r| (r * 7 / 3 + r * r / 5) % 3).collect();
        let x = Matrix::from_rows(4, (0..60).map(row));
        let tree = TreeFile::from(grow(&x, &labels, 3, 0));
        // From DecisionTreeClassifier(max_depth=5, min_samples_leaf=3, random_state=0).
        assert_eq!(
            tree.feature,
            [3, 0, -2, 0, 1, -2, 2, -2, -2, 2, 2, -2, -2, -2, 2, -2, -2]
        );
        let thresholds = tree.threshold.iter().filter(|t| **t != NO_COLUMN as f64);
        assert!(thresholds.eq(&[4.5, 0.5, 3.5, 0.5, 0.5, 2.5, 0.5, 3.5]));
    }

    #[test]
    fn the_seed_decides_between_equally_good_splits() {
        let x = Matrix::from_rows(2, (0..8).map(|row| [f64::from(row); 2]));
        let labels = [0, 0, 0, 0, 1, 1, 1, 1];
        let first = |seed| TreeFile::from(grow(&x, &labels, 2, seed)).feature[0];
        let mut found = (0..20).map(first).collect::<Vec<_>>();
        assert_eq!(found, (0..20).map(first).collect::<Vec<_>>());
        found.sort_unstable();
        found.dedup();
        assert_eq!(found, [0, 1]);
    }

    #[test]
    fn a_feature_is_compared_in_single_precision() {
        // 0.7 in single precision is a little less than 0.7.
        let threshold = f64::from(0.7_f32);
        let tree = Tree::try_from(TreeFile {
            left: vec![1, -1, -1],
            right: vec![2, -1, -1],
            feature: vec![0, -2, -2],
            threshold: vec![threshold, -2.0, -2.0],
            leaf_shares: vec![vec![0.5, 0.5], vec![1.0, 0.0], vec![0.0, 1.0]],
        });
        let tree = tree.unwrap();
        assert!(threshold < 0.7);
        assert_eq!(tree.probabilities(&[0.7]), [1.0, 0.0]);
        assert_eq!(tree.probabilities(&[0.71]), [0.0, 1.0]);
    }

    #[test]
    fn a_tree_stops_growing_when_it_should() {
        let x = Matrix::from_rows(1, (0..8).map(|i| [f64::from(i)]));
        let labels = [0, 0, 0, 0, 1, 1, 1, 1];
        let nodes = |stop| {
            Tree::grow(&x, &labels, 2, 1, &AtomicBool::new(stop))
                .nodes
                .len()
        };
        assert_eq!((nodes(false), nodes(true)), (3, 1));
    }

    #[test]
    fn a_tree_file_must_be_complete() {
        let stump = || TreeFile {
            left: vec![1, -1, -1],
            right: vec![2, -1, -1],
            feature: vec![0, -2, -2],
            threshold: vec![0.5, -2.0, -2.0],
            leaf_shares: vec![vec![0.5, 0.5], vec![1.0, 0.0], vec![0.0, 1.0]],
        };
        assert!(Tree::try_from(stump()).is_ok());
        let refusal = |change: fn(&mut TreeFile)| {
            let mut file = stump();
            change(&mut file);
            let Err(error) = Tree::try_from(file) else {
                panic!("the file was accepted");
            };
            error.to_string()
        };
        let shorter: [fn(&mut TreeFile); 5] = [
            |t| t.right.truncate(2),
            |t| t.feature.truncate(2),
            |t| t.threshold.truncate(2),
            |t| t.leaf_shares.truncate(2),
            |t| {
                *t = TreeFile {
                    left: vec![],
                    right: vec![],
                    feature: vec![],
                    threshold: vec![],
                    leaf_shares: vec![],
                }
            },
        ];
        for change in shorter {
            assert!(refusal(change).contains("empty or its lists differ"));
        }
        for one_child in [
            |t: &mut TreeFile| t.left[0] = -1,
            |t: &mut TreeFile| t.right[0] = -1,
        ] {
            assert!(refusal(one_child).contains("children are out of order"));
        }
    }

    #[test]
    fn the_first_draw_matches_numpy() {
        let expected = [
            (0, 209_652_396),
            (1, 1_791_095_845),
            (111, 481_767_252),
            (u32::MAX, 419_326_371),
        ];
        for (seed, drawn) in expected {
            assert_eq!(first_numpy_draw(seed), drawn);
        }
    }
}
