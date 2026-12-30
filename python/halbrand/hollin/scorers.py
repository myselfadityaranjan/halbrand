"""The arithmetic of fitted models, kept as arrays instead of scikit-learn objects.

Training still uses scikit-learn. Scoring uses these, so the model that is calibrated is exactly
the one that is saved.
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any

import numpy as np
from scipy.special import expit, softmax


def finite_array(values: Any, shape: tuple[int, ...], what: str) -> np.ndarray:
    array = np.asarray(values, dtype=np.float64)
    if array.shape != shape:
        raise ValueError(f"{what} has shape {array.shape}, expected {shape}")
    if not np.isfinite(array).all():
        raise ValueError(f"{what} contains values that are not finite")
    return array


@dataclass(frozen=True)
class LinearScorer:
    """Logistic regression: one row of weights for two classes, otherwise one per class."""

    weights: np.ndarray
    intercepts: np.ndarray

    @classmethod
    def from_sklearn(cls, fitted: Any) -> LinearScorer:
        return cls(np.array(fitted.coef_), np.array(fitted.intercept_))

    @classmethod
    def from_state(cls, state: dict[str, Any], n_features: int, n_classes: int) -> LinearScorer:
        rows = 1 if n_classes == 2 else n_classes
        return cls(
            finite_array(state["weights"], (rows, n_features), "weights"),
            finite_array(state["intercepts"], (rows,), "intercepts"),
        )

    def to_state(self) -> dict[str, Any]:
        return {"weights": self.weights.tolist(), "intercepts": self.intercepts.tolist()}

    def probabilities(self, x: np.ndarray) -> np.ndarray:
        margins = x @ self.weights.T + self.intercepts
        if margins.shape[1] == 1:
            second = expit(margins[:, 0])
            return np.column_stack([1.0 - second, second])
        shares: np.ndarray = softmax(margins, axis=1)
        return shares


@dataclass(frozen=True)
class TreeScorer:
    """A decision tree as parallel arrays. Leaves have no children (-1)."""

    left: np.ndarray
    right: np.ndarray
    feature: np.ndarray
    threshold: np.ndarray
    leaf_shares: np.ndarray

    @classmethod
    def from_sklearn(cls, fitted: Any) -> TreeScorer:
        tree = fitted.tree_
        shares = tree.value[:, 0, :]
        return cls(
            left=np.array(tree.children_left),
            right=np.array(tree.children_right),
            feature=np.array(tree.feature),
            threshold=np.array(tree.threshold),
            leaf_shares=shares / shares.sum(axis=1, keepdims=True),
        )

    @classmethod
    def from_state(cls, state: dict[str, Any], n_features: int, n_classes: int) -> TreeScorer:
        n = len(state["left"])
        left, right, feature = (
            finite_array(state[k], (n,), k).astype(np.int64) for k in ("left", "right", "feature")
        )
        leaf = left == -1
        position = np.arange(n)
        # Children always come later, so every walk down the tree ends.
        for child in (left, right):
            if not np.all(np.where(leaf, child == -1, (child > position) & (child < n))):
                raise ValueError("tree children are out of order")
        if n == 0 or not np.all(leaf | ((feature >= 0) & (feature < n_features))):
            raise ValueError("tree is empty or splits on an unknown feature")
        return cls(
            left=left,
            right=right,
            feature=feature,
            threshold=finite_array(state["threshold"], (n,), "threshold"),
            leaf_shares=finite_array(state["leaf_shares"], (n, n_classes), "leaf_shares"),
        )

    def to_state(self) -> dict[str, Any]:
        return {
            "left": self.left.tolist(),
            "right": self.right.tolist(),
            "feature": self.feature.tolist(),
            "threshold": self.threshold.tolist(),
            "leaf_shares": self.leaf_shares.tolist(),
        }

    def probabilities(self, x: np.ndarray) -> np.ndarray:
        x = x.astype(np.float32)  # scikit-learn compares features in single precision
        rows = np.arange(len(x))
        node = np.zeros(len(x), dtype=np.int64)
        while (inside := self.left[node] != -1).any():
            below = x[rows, np.maximum(self.feature[node], 0)] <= self.threshold[node]
            step = np.where(below, self.left[node], self.right[node])
            node = np.where(inside, step, node)
        return self.leaf_shares[node]
