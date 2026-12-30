"""Protocol A attribution baselines and challengers hosted inside `hollin` (Blueprint pp. 25-26)."""

from __future__ import annotations

from collections import Counter, defaultdict
from typing import Any

import numpy as np
from sklearn.linear_model import LogisticRegression
from sklearn.model_selection import GroupKFold
from sklearn.tree import DecisionTreeClassifier

from halbrand.hollin.contracts import (
    FrozenPreprocessor,
    Margins,
    ScoringBatch,
    TrainingBatch,
)
from halbrand.hollin.scorers import LinearScorer, TreeScorer, finite_array


def _class_names(state: dict[str, Any]) -> list[str]:
    names = state["classes"]
    if not names or len(set(names)) != len(names) or not all(isinstance(n, str) for n in names):
        raise ValueError("classes must be distinct names")
    return list(names)


class MajorityBaseline:
    """Always scores the most common training candidate highest (shortcut sanity baseline)."""

    name = "majority"
    audit_input = "feature_vector"

    def __init__(self) -> None:
        self.preprocessor = FrozenPreprocessor(model_id=self.name)
        self.classes_: list[str] = []
        self.priors_: np.ndarray = np.array([])

    def fit(self, train: TrainingBatch, seed: int = 111) -> MajorityBaseline:
        _ = seed
        self.preprocessor.fit(train)
        counts = Counter(train.labels)
        self.classes_ = sorted(counts)
        total = float(len(train.labels))
        self.priors_ = np.array([counts[c] / total for c in self.classes_], dtype=np.float64)
        return self

    def score(self, batch: ScoringBatch) -> Margins:
        self.preprocessor.transform(batch)
        n = batch.values.shape[0]
        scores = np.tile(self.priors_, (n, 1))
        return Margins(classes=list(self.classes_), scores=scores, score_kind="training_prior")

    def to_state(self) -> dict[str, Any]:
        return {
            "preprocessor": self.preprocessor.to_state(),
            "classes": self.classes_,
            "priors": self.priors_.tolist(),
        }

    def load_state(self, state: dict[str, Any]) -> None:
        self.preprocessor.load_state(state["preprocessor"])
        self.classes_ = _class_names(state)
        self.priors_ = finite_array(state["priors"], (len(self.classes_),), "priors")


class SingleFeatureBaseline:
    """Fits a 1D logistic model per scalar feature on training data alone and selects the best."""

    name = "single_feature"
    audit_input = "feature_vector"

    def __init__(self) -> None:
        self.preprocessor = FrozenPreprocessor(model_id=self.name)
        self.best_feature_idx_: int = 0
        self.best_feature_name_: str = ""
        self.model_: LinearScorer | None = None
        self.classes_: list[str] = []

    def fit(self, train: TrainingBatch, seed: int = 111) -> SingleFeatureBaseline:
        x = self.preprocessor.fit(train).transform_training(train)
        y = np.asarray(train.labels)
        best_acc = -1.0
        best_j = 0
        best_clf: LogisticRegression | None = None
        for j in range(x.shape[1]):
            clf = LogisticRegression(max_iter=500, random_state=seed)
            clf.fit(x[:, [j]], y)
            acc = float(np.mean(clf.predict(x[:, [j]]) == y))
            if acc > best_acc:
                best_acc = acc
                best_j = j
                best_clf = clf
        assert best_clf is not None
        self.best_feature_idx_ = best_j
        self.best_feature_name_ = train.feature_names[best_j]
        self.model_ = LinearScorer.from_sklearn(best_clf)
        self.classes_ = [str(c) for c in best_clf.classes_]
        return self

    def score(self, batch: ScoringBatch) -> Margins:
        assert self.model_ is not None
        x = self.preprocessor.transform(batch)
        return Margins(
            classes=list(self.classes_),
            scores=self.model_.probabilities(x[:, [self.best_feature_idx_]]),
            score_kind="single_feature_probability",
        )

    def to_state(self) -> dict[str, Any]:
        assert self.model_ is not None
        return {
            "preprocessor": self.preprocessor.to_state(),
            "classes": self.classes_,
            "feature": self.best_feature_name_,
            "linear": self.model_.to_state(),
        }

    def load_state(self, state: dict[str, Any]) -> None:
        self.preprocessor.load_state(state["preprocessor"])
        self.classes_ = _class_names(state)
        self.best_feature_name_ = state["feature"]
        names = self.preprocessor.expected_spec["feature_names"]
        self.best_feature_idx_ = names.index(self.best_feature_name_)
        self.model_ = LinearScorer.from_state(state["linear"], 1, len(self.classes_))


class CellPurityBaseline:
    """Exact-key empirical table with support/purity thresholds (halbrand-lab parity)."""

    name = "cell_purity"
    audit_input = "exact_key"

    def __init__(self, *, min_support: int = 5, min_purity: float = 0.75) -> None:
        if min_support < 1 or not (0.5 < min_purity <= 1.0):
            raise ValueError("require min_support >= 1 and min_purity in (0.5, 1.0]")
        self.min_support = int(min_support)
        self.min_purity = float(min_purity)
        self.preprocessor = FrozenPreprocessor(model_id=self.name)
        self.classes_: list[str] = []
        self.cells_: dict[str, tuple[str, float, int, dict[str, float]]] = {}

    def fit(self, train: TrainingBatch, seed: int = 111) -> CellPurityBaseline:
        _ = seed
        self.preprocessor.fit(train)
        self.classes_ = sorted(set(train.labels))
        table: dict[str, Counter[str]] = defaultdict(Counter)
        for key, lbl in zip(train.exact_keys, train.labels, strict=True):
            if key is not None:
                table[key][lbl] += 1
        self.cells_ = {}
        for key, counts in table.items():
            total = sum(counts.values())
            winner = min(counts, key=lambda c: (-counts[c], c))
            purity = counts[winner] / total
            shares = {c: counts.get(c, 0) / total for c in self.classes_}
            self.cells_[key] = (winner, purity, total, shares)
        return self

    def score(self, batch: ScoringBatch) -> Margins:
        self.preprocessor.transform(batch)
        n = len(batch.exact_keys)
        scores = np.zeros((n, len(self.classes_)), dtype=np.float64)
        for i, key in enumerate(batch.exact_keys):
            if key is not None and key in self.cells_:
                _, _, _, shares = self.cells_[key]
                for j, cls in enumerate(self.classes_):
                    scores[i, j] = shares[cls]
        return Margins(classes=list(self.classes_), scores=scores, score_kind="cell_purity")

    def predict_stateful(self, batch: ScoringBatch) -> list[tuple[str, str | None, str]]:
        """Direct exact-key prediction matching halbrand-lab's support/purity abstention rule."""
        self.preprocessor.transform(batch)
        out: list[tuple[str, str | None, str]] = []
        for state, key in zip(batch.states, batch.exact_keys, strict=True):
            if state in ("insufficient", "unsupported", "degraded") or key is None:
                out.append((state if state != "issued" else "insufficient", None, "missing_key"))
                continue
            if key not in self.cells_:
                out.append(("abstain", None, "unseen_exact_key"))
                continue
            winner, purity, support, _ = self.cells_[key]
            if support >= self.min_support and purity >= self.min_purity:
                out.append(("issued", winner, "cell_purity_passed"))
            else:
                out.append(("abstain", None, "below_support_or_purity"))
        return out

    def to_state(self) -> dict[str, Any]:
        return {
            "preprocessor": self.preprocessor.to_state(),
            "classes": self.classes_,
            "min_support": self.min_support,
            "min_purity": self.min_purity,
            "cells": [
                {"key": key, "support": support, "shares": [shares[c] for c in self.classes_]}
                for key, (_, _, support, shares) in sorted(self.cells_.items())
            ],
        }

    def load_state(self, state: dict[str, Any]) -> None:
        self.preprocessor.load_state(state["preprocessor"])
        self.classes_ = _class_names(state)
        self.min_support = int(state["min_support"])
        self.min_purity = float(state["min_purity"])
        self.cells_ = {}
        for cell in state["cells"]:
            shares = finite_array(cell["shares"], (len(self.classes_),), "shares").tolist()
            # Classes are sorted, so the first largest share is the winner `fit` would pick.
            best = max(shares)
            self.cells_[str(cell["key"])] = (
                self.classes_[shares.index(best)],
                best,
                int(cell["support"]),
                dict(zip(self.classes_, shares, strict=True)),
            )

    def export_cells(self) -> list[dict[str, Any]]:
        return [
            {"key": k, "label": v[0], "purity": v[1], "support": v[2]}
            for k, v in sorted(self.cells_.items())
        ]


class LogisticBaseline:
    """Regularized L2 logistic regression over frozen standardized behavioral features."""

    name = "logistic"
    audit_input = "feature_vector"

    def __init__(self, *, regularization: float = 1.0) -> None:
        self.regularization = float(regularization)
        self.preprocessor = FrozenPreprocessor(model_id=self.name)
        self.model_: LinearScorer | None = None
        self.classes_: list[str] = []

    def fit(self, train: TrainingBatch, seed: int = 111) -> LogisticBaseline:
        x = self.preprocessor.fit(train).transform_training(train)
        kwargs: dict[str, Any] = {"max_iter": 1000, "random_state": seed}
        if abs(self.regularization - 1.0) > 1e-12:
            kwargs["C"] = self.regularization
        clf = LogisticRegression(**kwargs)
        clf.fit(x, train.labels)
        self.model_ = LinearScorer.from_sklearn(clf)
        self.classes_ = [str(c) for c in clf.classes_]
        return self

    def score(self, batch: ScoringBatch) -> Margins:
        assert self.model_ is not None
        return Margins(
            classes=list(self.classes_),
            scores=self.model_.probabilities(self.preprocessor.transform(batch)),
            score_kind="uncalibrated_probability",
        )

    def to_state(self) -> dict[str, Any]:
        assert self.model_ is not None
        return {
            "preprocessor": self.preprocessor.to_state(),
            "classes": self.classes_,
            "linear": self.model_.to_state(),
        }

    def load_state(self, state: dict[str, Any]) -> None:
        self.preprocessor.load_state(state["preprocessor"])
        self.classes_ = _class_names(state)
        n_features = len(self.preprocessor.expected_spec["feature_names"])
        self.model_ = LinearScorer.from_state(state["linear"], n_features, len(self.classes_))


class WhiteTreeChallenger:
    """`white_tree` — Regularized decision-tree challenger estimator in `hollin`."""

    name = "white_tree"
    audit_input = "feature_vector"

    def __init__(self, *, max_depth: int = 5, min_samples_leaf: int = 3) -> None:
        self.max_depth = int(max_depth)
        self.min_samples_leaf = int(min_samples_leaf)
        self.preprocessor = FrozenPreprocessor(model_id=self.name)
        self.model_: TreeScorer | None = None
        self.classes_: list[str] = []

    def fit(self, train: TrainingBatch, seed: int = 111) -> WhiteTreeChallenger:
        x = self.preprocessor.fit(train).transform_training(train)
        clf = DecisionTreeClassifier(
            max_depth=self.max_depth,
            min_samples_leaf=self.min_samples_leaf,
            random_state=seed,
        )
        clf.fit(x, train.labels)
        self.model_ = TreeScorer.from_sklearn(clf)
        self.classes_ = [str(c) for c in clf.classes_]
        return self

    def score(self, batch: ScoringBatch) -> Margins:
        assert self.model_ is not None
        return Margins(
            classes=list(self.classes_),
            scores=self.model_.probabilities(self.preprocessor.transform(batch)),
            score_kind="tree_leaf_probability",
        )

    def to_state(self) -> dict[str, Any]:
        assert self.model_ is not None
        return {
            "preprocessor": self.preprocessor.to_state(),
            "classes": self.classes_,
            "tree": self.model_.to_state(),
        }

    def load_state(self, state: dict[str, Any]) -> None:
        self.preprocessor.load_state(state["preprocessor"])
        self.classes_ = _class_names(state)
        n_features = len(self.preprocessor.expected_spec["feature_names"])
        self.model_ = TreeScorer.from_state(state["tree"], n_features, len(self.classes_))


def _context_tokens(row: dict[str, Any]) -> list[str]:
    """Everything recorded about the setup, except names that are unique to a trial or task."""
    return [f"{k}={v}" for k, v in row.items() if k not in ("trial_id", "task_lineage")]


class ContextShortcutDiagnostic:
    """Fits a control model from environment metadata alone (Blueprint p. 25).

    High accuracy here warns of an imbalanced experimental design (runner/platform shortcut).
    """

    name = "context_only_diagnostic"

    def __init__(self) -> None:
        self.vocab_: list[str] = []
        self.clf_: LogisticRegression | None = None
        self.classes_: list[str] = []

    def _encode(self, context_rows: list[dict[str, Any]]) -> np.ndarray:
        x = np.zeros((len(context_rows), len(self.vocab_)), dtype=np.float64)
        idx = {tok: i for i, tok in enumerate(self.vocab_)}
        for r_i, row in enumerate(context_rows):
            for tok in _context_tokens(row):
                if tok in idx:
                    x[r_i, idx[tok]] = 1.0
        return x

    def fit(
        self, context_rows: list[dict[str, Any]], labels: list[str], seed: int = 111
    ) -> ContextShortcutDiagnostic:
        vocab: set[str] = set()
        for row in context_rows:
            vocab.update(_context_tokens(row))
        self.vocab_ = sorted(vocab)
        x = self._encode(context_rows)
        clf = LogisticRegression(max_iter=500, random_state=seed)
        clf.fit(x, labels)
        self.clf_ = clf
        self.classes_ = [str(c) for c in clf.classes_]
        return self

    def accuracy(self, context_rows: list[dict[str, Any]], labels: list[str]) -> float:
        assert self.clf_ is not None
        if not labels:
            return 0.0
        preds = self.clf_.predict(self._encode(context_rows))
        return float(np.mean(preds == np.asarray(labels)))

    @classmethod
    def held_out_accuracy(
        cls,
        context_rows: list[dict[str, Any]],
        labels: list[str],
        groups: list[str],
        *,
        seed: int = 111,
    ) -> float | None:
        """Accuracy on groups that were not used for fitting; None if it cannot be measured."""
        folds = min(5, len(set(groups)))
        if folds < 2 or len(set(labels)) < 2:
            return None
        hits = 0
        for fit, held_out in GroupKFold(n_splits=folds).split(context_rows, labels, groups):
            fit_labels = [labels[i] for i in fit]
            truth = [labels[i] for i in held_out]
            if len(set(fit_labels)) < 2:
                hits += truth.count(fit_labels[0])
                continue
            model = cls().fit([context_rows[i] for i in fit], fit_labels, seed=seed)
            hits += round(model.accuracy([context_rows[i] for i in held_out], truth) * len(truth))
        return hits / len(labels)


_REGISTRY: dict[str, type[Any]] = {
    cls.name: cls
    for cls in (
        MajorityBaseline,
        SingleFeatureBaseline,
        CellPurityBaseline,
        LogisticBaseline,
        WhiteTreeChallenger,
    )
}


def build_estimator(name: str, **kwargs: Any) -> Any:
    if name not in _REGISTRY:
        raise ValueError(f"unknown estimator '{name}'; expected one of {sorted(_REGISTRY)}")
    return _REGISTRY[name](**kwargs)


def estimators_for_input(audit_input: str) -> list[str]:
    """Names of the estimators whose predictions depend only on this kind of input."""
    return sorted(name for name, cls in _REGISTRY.items() if cls.audit_input == audit_input)
