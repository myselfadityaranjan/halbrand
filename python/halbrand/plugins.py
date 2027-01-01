"""Safe, non-pickle Python ML plug-ins for Halbrand studies.

Core `pip install halbrand` remains zero-dependency. Install optional ML dependencies with:

    pip install "halbrand[ml]"

Every plug-in serializes strictly to JSON metadata plus NumPy `.npz` numeric arrays loaded with
`allow_pickle=False` — never `pickle`. Plug-ins integrate with `Study.train_plugin` and
`Study.evaluate_plugin` to inherit Halbrand's grouped splits, two-clock feature extraction,
positional column-order guards, SHA-256 manifest verification, withdrawal lineage, and sealed-test
opening counter.
"""

from __future__ import annotations

import hashlib
import json
import math
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import TYPE_CHECKING, Any, Literal, Protocol, runtime_checkable

from halbrand._bridge import extract_features
from halbrand.errors import HalbrandError

if TYPE_CHECKING:
    import numpy as np
    from numpy.typing import NDArray

    from halbrand.study import Study

OodMethod = Literal["class_mahalanobis", "knn", "energy", "conformal"]

PLUGIN_FORMAT = "halbrand-plugin-1"

__all__ = [
    "ContrastiveMetricPlugin",
    "EstimatorPlugin",
    "GradientBoostedPlugin",
    "MlpPlugin",
    "OodMethod",
    "PluginGate",
    "calibrate_plugin_gate",
    "evaluate_study_plugin",
    "load_plugin",
    "train_study_plugin",
]


def _require_numpy() -> Any:
    try:
        import numpy as np
    except ImportError as exc:
        raise ImportError(
            "halbrand.plugins requires numpy; install with: pip install 'halbrand[ml]'"
        ) from exc
    return np


def _require_sklearn() -> tuple[Any, Any]:
    np = _require_numpy()
    try:
        import sklearn  # type: ignore[import-untyped]
    except ImportError as exc:
        raise ImportError(
            "This plug-in requires scikit-learn; install with: pip install 'halbrand[ml]'"
        ) from exc
    return np, sklearn


def _require_scipy_optimize() -> Any:
    try:
        from scipy import optimize  # type: ignore[import-untyped]
    except ImportError as exc:
        raise ImportError(
            "ContrastiveMetricPlugin requires scipy; install with: pip install 'halbrand[ml]'"
        ) from exc
    return optimize


def _sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def _softmax(logits: Any) -> Any:
    np = _require_numpy()
    shifted = logits - np.max(logits, axis=1, keepdims=True)
    exps = np.exp(shifted)
    return exps / np.sum(exps, axis=1, keepdims=True)


def _check_finite_array(name: str, arr: Any) -> Any:
    np = _require_numpy()
    out = np.asarray(arr, dtype=np.float64)
    if not np.all(np.isfinite(out)):
        raise HalbrandError(f"Plugin array {name!r} contains non-finite values")
    return out


class _StandardImputer:
    """Fit-only median imputation and standardization, serialized as plain float64 arrays."""

    def __init__(self) -> None:
        self.medians: Any = None
        self.mean: Any = None
        self.std: Any = None

    def fit_transform(self, x: Any, mask: Any) -> Any:
        np = _require_numpy()
        x_arr = np.asarray(x, dtype=np.float64)
        m_arr = np.asarray(mask, dtype=bool)
        _, n_cols = x_arr.shape
        medians = np.zeros(n_cols, dtype=np.float64)
        for j in range(n_cols):
            valid = x_arr[m_arr[:, j], j]
            medians[j] = float(np.median(valid)) if valid.size > 0 else 0.0
        filled = np.where(m_arr, x_arr, medians[None, :])
        mean = np.mean(filled, axis=0)
        std = np.std(filled, axis=0)
        std = np.where(std > 1e-6, std, 1.0)
        self.medians = medians
        self.mean = mean
        self.std = std
        return (filled - mean[None, :]) / std[None, :]

    def transform(self, x: Any, mask: Any) -> Any:
        np = _require_numpy()
        if self.medians is None or self.mean is None or self.std is None:
            raise HalbrandError("Plugin preprocessor has not been fitted")
        x_arr = np.asarray(x, dtype=np.float64)
        m_arr = np.asarray(mask, dtype=bool)
        if x_arr.shape[1] != self.medians.shape[0]:
            raise HalbrandError(f"Expected {self.medians.shape[0]} features, got {x_arr.shape[1]}")
        filled = np.where(m_arr, x_arr, self.medians[None, :])
        return (filled - self.mean[None, :]) / self.std[None, :]

    def to_arrays(self) -> dict[str, Any]:
        return {
            "scaler_medians": self.medians,
            "scaler_mean": self.mean,
            "scaler_std": self.std,
        }

    def load_arrays(self, arrays: Any) -> None:
        self.medians = _check_finite_array("scaler_medians", arrays["scaler_medians"])
        self.mean = _check_finite_array("scaler_mean", arrays["scaler_mean"])
        self.std = _check_finite_array("scaler_std", arrays["scaler_std"])


@runtime_checkable
class EstimatorPlugin(Protocol):
    """Protocol for safe, non-pickle Python ML estimators plugged into Halbrand studies."""

    name: str
    plugin_kind: str

    def fit(
        self,
        train_x: NDArray[np.float64],
        train_mask: NDArray[np.bool_],
        labels: Sequence[str],
        *,
        runners: Sequence[str | None] | None = None,
        seed: int = 0,
    ) -> None:
        """Fits the estimator on training trials alone."""

    def score(
        self, x: NDArray[np.float64], mask: NDArray[np.bool_]
    ) -> tuple[list[str], NDArray[np.float64]]:
        """Returns sorted candidate class names and finite class probabilities of shape (N, C)."""

    def embed(self, x: NDArray[np.float64], mask: NDArray[np.bool_]) -> NDArray[np.float64]:
        """Returns finite embeddings of shape (N, D) for open-set OOD distance computation."""

    def save(self, directory: Path) -> None:
        """Saves model metadata (JSON) and weights (.npz, never pickle) into `directory`."""

    @classmethod
    def load(cls, directory: Path) -> EstimatorPlugin:
        """Loads a saved model strictly without pickle."""


class GradientBoostedPlugin:
    """Gradient-boosted decision trees serialized as raw split arrays (zero pickle).

    Fits `sklearn.ensemble.GradientBoostingClassifier` and exports every internal CART tree's
    numeric split arrays (`children_left`, `children_right`, `feature`, `threshold`, `value`) into
    `weights.npz` so inference and reload never touch `pickle`.
    """

    plugin_kind: str = "gradient_boosted"

    def __init__(
        self,
        name: str = "gradient_boosted",
        *,
        n_estimators: int = 60,
        max_depth: int = 3,
        learning_rate: float = 0.08,
        min_samples_leaf: int = 4,
        subsample: float = 0.85,
        residualize_runners: bool = False,
    ) -> None:
        self.name = name
        self.n_estimators = n_estimators
        self.max_depth = max_depth
        self.learning_rate = learning_rate
        self.min_samples_leaf = min_samples_leaf
        self.subsample = subsample
        self.residualize_runners = residualize_runners
        self.classes: list[str] = []
        self._scaler = _StandardImputer()
        self._init_raw: Any = None
        self._trees: list[dict[str, Any]] = []
        self._n_stages: int = 0
        self._n_cols_raw: int = 0

    def fit(
        self,
        train_x: Any,
        train_mask: Any,
        labels: Sequence[str],
        *,
        runners: Sequence[str | None] | None = None,
        seed: int = 0,
    ) -> None:
        np, _ = _require_sklearn()
        from sklearn.ensemble import GradientBoostingClassifier  # type: ignore[import-untyped]

        x_std = self._scaler.fit_transform(train_x, train_mask)
        if self.residualize_runners and runners is not None:
            x_std = _residualize_matrix(x_std, runners)
        classes = sorted(set(labels))
        if len(classes) < 2:
            raise HalbrandError("GradientBoostedPlugin requires at least two known classes")
        class_to_idx = {c: i for i, c in enumerate(classes)}
        y = np.array([class_to_idx[lbl] for lbl in labels], dtype=np.int64)

        clf = GradientBoostingClassifier(
            n_estimators=self.n_estimators,
            max_depth=self.max_depth,
            learning_rate=self.learning_rate,
            min_samples_leaf=self.min_samples_leaf,
            subsample=self.subsample,
            random_state=seed,
        )
        clf.fit(x_std, y)

        self.classes = classes
        self._n_stages = clf.estimators_.shape[0]
        self._n_cols_raw = clf.estimators_.shape[1]
        # Compute exact constant initial log-odds / log-prior vector from clf._raw_predict_init
        init_row = clf._raw_predict_init(x_std[:1])[0]
        self._init_raw = np.asarray(init_row, dtype=np.float64)
        self._trees = []
        for s in range(self._n_stages):
            for k in range(self._n_cols_raw):
                t = clf.estimators_[s, k].tree_
                self._trees.append(
                    {
                        "children_left": np.asarray(t.children_left, dtype=np.int32),
                        "children_right": np.asarray(t.children_right, dtype=np.int32),
                        "feature": np.asarray(t.feature, dtype=np.int32),
                        "threshold": np.asarray(t.threshold, dtype=np.float64),
                        "value": np.asarray(t.value[:, 0, 0], dtype=np.float64),
                    }
                )

    def _raw_logits(self, x_std: Any) -> Any:
        np = _require_numpy()
        n = x_std.shape[0]
        raw = np.broadcast_to(self._init_raw[None, :], (n, self._n_cols_raw)).copy()
        idx = 0
        for _ in range(self._n_stages):
            for k in range(self._n_cols_raw):
                tree = self._trees[idx]
                idx += 1
                left = tree["children_left"]
                right = tree["children_right"]
                feat = tree["feature"]
                thresh = tree["threshold"]
                val = tree["value"]
                nodes = np.zeros(n, dtype=np.int32)
                while True:
                    active = left[nodes] != -1
                    if not np.any(active):
                        break
                    act_nodes = nodes[active]
                    go_left = x_std[active, feat[act_nodes]] <= thresh[act_nodes]
                    nodes[active] = np.where(go_left, left[act_nodes], right[act_nodes])
                raw[:, k] += self.learning_rate * val[nodes]
        if len(self.classes) == 2 and self._n_cols_raw == 1:
            return np.column_stack([np.zeros(n, dtype=np.float64), raw[:, 0]])
        return raw

    def score(self, x: Any, mask: Any) -> tuple[list[str], Any]:
        x_std = self._scaler.transform(x, mask)
        probs = _softmax(self._raw_logits(x_std))
        return list(self.classes), _check_finite_array("probabilities", probs)

    def embed(self, x: Any, mask: Any) -> Any:
        np = _require_numpy()
        x_std = self._scaler.transform(x, mask)
        logits = self._raw_logits(x_std)
        return _check_finite_array("embedding", np.hstack([x_std, logits]))

    def save(self, directory: Path) -> None:
        np = _require_numpy()
        directory.mkdir(parents=True, exist_ok=True)
        arrays: dict[str, Any] = self._scaler.to_arrays()
        arrays["init_raw"] = self._init_raw
        for i, tree in enumerate(self._trees):
            for key, arr in tree.items():
                arrays[f"t{i}_{key}"] = arr
        np.savez(directory / "weights.npz", **arrays)
        meta = {
            "format": PLUGIN_FORMAT,
            "plugin_kind": self.plugin_kind,
            "name": self.name,
            "classes": self.classes,
            "n_estimators": self.n_estimators,
            "max_depth": self.max_depth,
            "learning_rate": self.learning_rate,
            "min_samples_leaf": self.min_samples_leaf,
            "subsample": self.subsample,
            "residualize_runners": self.residualize_runners,
            "n_stages": self._n_stages,
            "n_cols_raw": self._n_cols_raw,
            "n_trees": len(self._trees),
        }
        (directory / "meta.json").write_text(json.dumps(meta, indent=2, sort_keys=True), "utf-8")

    @classmethod
    def load(cls, directory: Path) -> GradientBoostedPlugin:
        np = _require_numpy()
        meta = json.loads((directory / "meta.json").read_text("utf-8"))
        if meta.get("plugin_kind") != cls.plugin_kind:
            raise HalbrandError(f"Expected {cls.plugin_kind}, got {meta.get('plugin_kind')}")
        plugin = cls(
            name=meta["name"],
            n_estimators=meta["n_estimators"],
            max_depth=meta["max_depth"],
            learning_rate=meta["learning_rate"],
            min_samples_leaf=meta["min_samples_leaf"],
            subsample=meta["subsample"],
            residualize_runners=bool(meta.get("residualize_runners", False)),
        )
        plugin.classes = list(meta["classes"])
        plugin._n_stages = int(meta["n_stages"])
        plugin._n_cols_raw = int(meta["n_cols_raw"])
        with np.load(directory / "weights.npz", allow_pickle=False) as arrays:
            plugin._scaler.load_arrays(arrays)
            plugin._init_raw = _check_finite_array("init_raw", arrays["init_raw"])
            plugin._trees = []
            for i in range(int(meta["n_trees"])):
                plugin._trees.append(
                    {
                        "children_left": np.asarray(arrays[f"t{i}_children_left"], dtype=np.int32),
                        "children_right": np.asarray(
                            arrays[f"t{i}_children_right"], dtype=np.int32
                        ),
                        "feature": np.asarray(arrays[f"t{i}_feature"], dtype=np.int32),
                        "threshold": _check_finite_array(
                            f"t{i}_threshold", arrays[f"t{i}_threshold"]
                        ),
                        "value": _check_finite_array(f"t{i}_value", arrays[f"t{i}_value"]),
                    }
                )
        return plugin


class MlpPlugin:
    """Two-layer ReLU MLP with penultimate-layer embeddings, serialized strictly as `.npz`."""

    plugin_kind: str = "mlp"

    def __init__(
        self,
        name: str = "mlp",
        *,
        hidden_layers: tuple[int, ...] = (64, 32),
        alpha: float = 0.05,
        max_iter: int = 400,
        residualize_runners: bool = False,
    ) -> None:
        self.name = name
        self.hidden_layers = hidden_layers
        self.alpha = alpha
        self.max_iter = max_iter
        self.residualize_runners = residualize_runners
        self.classes: list[str] = []
        self._scaler = _StandardImputer()
        self._coefs: list[Any] = []
        self._intercepts: list[Any] = []

    def fit(
        self,
        train_x: Any,
        train_mask: Any,
        labels: Sequence[str],
        *,
        runners: Sequence[str | None] | None = None,
        seed: int = 0,
    ) -> None:
        np, _ = _require_sklearn()
        from sklearn.neural_network import MLPClassifier  # type: ignore[import-untyped]

        x_std = self._scaler.fit_transform(train_x, train_mask)
        if self.residualize_runners and runners is not None:
            x_std = _residualize_matrix(x_std, runners)
        classes = sorted(set(labels))
        if len(classes) < 2:
            raise HalbrandError("MlpPlugin requires at least two known classes")
        class_to_idx = {c: i for i, c in enumerate(classes)}
        y = np.array([class_to_idx[lbl] for lbl in labels], dtype=np.int64)

        clf = MLPClassifier(
            hidden_layer_sizes=self.hidden_layers,
            activation="relu",
            alpha=self.alpha,
            max_iter=self.max_iter,
            random_state=seed,
        )
        clf.fit(x_std, y)
        self.classes = classes
        self._coefs = [np.asarray(w, dtype=np.float64) for w in clf.coefs_]
        self._intercepts = [np.asarray(b, dtype=np.float64) for b in clf.intercepts_]

    def _forward(self, x_std: Any) -> tuple[Any, Any]:
        np = _require_numpy()
        h = x_std
        for w, b in zip(self._coefs[:-1], self._intercepts[:-1], strict=True):
            h = np.maximum(0.0, h @ w + b[None, :])
        penultimate = h
        logits = h @ self._coefs[-1] + self._intercepts[-1][None, :]
        if len(self.classes) == 2 and logits.shape[1] == 1:
            logits = np.column_stack([np.zeros(logits.shape[0], dtype=np.float64), logits[:, 0]])
        return penultimate, logits

    def score(self, x: Any, mask: Any) -> tuple[list[str], Any]:
        x_std = self._scaler.transform(x, mask)
        _, logits = self._forward(x_std)
        return list(self.classes), _check_finite_array("probabilities", _softmax(logits))

    def embed(self, x: Any, mask: Any) -> Any:
        x_std = self._scaler.transform(x, mask)
        penultimate, _ = self._forward(x_std)
        return _check_finite_array("embedding", penultimate)

    def save(self, directory: Path) -> None:
        np = _require_numpy()
        directory.mkdir(parents=True, exist_ok=True)
        arrays: dict[str, Any] = self._scaler.to_arrays()
        for i, (w, b) in enumerate(zip(self._coefs, self._intercepts, strict=True)):
            arrays[f"w_{i}"] = w
            arrays[f"b_{i}"] = b
        np.savez(directory / "weights.npz", **arrays)
        meta = {
            "format": PLUGIN_FORMAT,
            "plugin_kind": self.plugin_kind,
            "name": self.name,
            "classes": self.classes,
            "hidden_layers": list(self.hidden_layers),
            "alpha": self.alpha,
            "max_iter": self.max_iter,
            "residualize_runners": self.residualize_runners,
            "n_layers": len(self._coefs),
        }
        (directory / "meta.json").write_text(json.dumps(meta, indent=2, sort_keys=True), "utf-8")

    @classmethod
    def load(cls, directory: Path) -> MlpPlugin:
        np = _require_numpy()
        meta = json.loads((directory / "meta.json").read_text("utf-8"))
        if meta.get("plugin_kind") != cls.plugin_kind:
            raise HalbrandError(f"Expected {cls.plugin_kind}, got {meta.get('plugin_kind')}")
        plugin = cls(
            name=meta["name"],
            hidden_layers=tuple(int(v) for v in meta["hidden_layers"]),
            alpha=float(meta["alpha"]),
            max_iter=int(meta["max_iter"]),
            residualize_runners=bool(meta.get("residualize_runners", False)),
        )
        plugin.classes = list(meta["classes"])
        with np.load(directory / "weights.npz", allow_pickle=False) as arrays:
            plugin._scaler.load_arrays(arrays)
            n_layers = int(meta["n_layers"])
            plugin._coefs = [
                _check_finite_array(f"w_{i}", arrays[f"w_{i}"]) for i in range(n_layers)
            ]
            plugin._intercepts = [
                _check_finite_array(f"b_{i}", arrays[f"b_{i}"]) for i in range(n_layers)
            ]
        return plugin


class ContrastiveMetricPlugin:
    """Supervised cross-harness contrastive metric learner (pure NumPy + SciPy, zero pickle).

    Learns a linear projection `z = normalize(W @ x + b)` explicitly minimizing a cross-harness
    supervised contrastive loss:
    - Pulls together pairs of runs from the SAME agent across DIFFERENT harnesses (2x weight).
    - Pushes apart pairs of runs from DIFFERENT agents within the SAME harness (2x weight).
    Scores candidates by temperature-scaled cosine similarity to class prototypes in the learned
    harness-invariant embedding space.
    """

    plugin_kind: str = "contrastive_metric"

    def __init__(
        self,
        name: str = "contrastive_metric",
        *,
        embed_dim: int = 16,
        temperature: float = 0.25,
        l2_reg: float = 0.05,
        max_iter: int = 120,
    ) -> None:
        self.name = name
        self.embed_dim = embed_dim
        self.temperature = temperature
        self.l2_reg = l2_reg
        self.max_iter = max_iter
        self.classes: list[str] = []
        self._scaler = _StandardImputer()
        self._proj: Any = None  # shape (D_in, embed_dim)
        self._bias: Any = None  # shape (embed_dim,)
        self._prototypes: Any = None  # shape (C, embed_dim)

    def fit(
        self,
        train_x: Any,
        train_mask: Any,
        labels: Sequence[str],
        *,
        runners: Sequence[str | None] | None = None,
        seed: int = 0,
    ) -> None:
        np = _require_numpy()
        optimize = _require_scipy_optimize()

        x_std = self._scaler.fit_transform(train_x, train_mask)
        classes = sorted(set(labels))
        if len(classes) < 2:
            raise HalbrandError("ContrastiveMetricPlugin requires at least two known classes")
        class_to_idx = {c: i for i, c in enumerate(classes)}
        y = np.array([class_to_idx[lbl] for lbl in labels], dtype=np.int64)
        n, d_in = x_std.shape
        d_out = min(self.embed_dim, max(4, d_in))

        # Subsample pairs deterministically if training set is large so L-BFGS stays fast.
        rng = np.random.default_rng(seed)
        if n > 400:
            keep = rng.choice(n, size=400, replace=False)
            x_opt = x_std[keep]
            y_opt = y[keep]
            r_opt = [runners[i] for i in keep] if runners is not None else None
        else:
            x_opt = x_std
            y_opt = y
            r_opt = list(runners) if runners is not None else None

        m = x_opt.shape[0]
        same_y = y_opt[:, None] == y_opt[None, :]
        eye = np.eye(m, dtype=bool)
        pos_mask = same_y & (~eye)
        neg_mask = ~same_y

        # Cross-harness up-weighting: same agent across different runners = 2x pull;
        # different agents in the same runner = 2x push (neutralizes harness shortcuts!).
        pos_weights = pos_mask.astype(np.float64)
        neg_weights = neg_mask.astype(np.float64)
        if r_opt is not None:
            r_arr = np.array(["" if r is None else str(r) for r in r_opt])
            same_r = r_arr[:, None] == r_arr[None, :]
            diff_r = (r_arr[:, None] != "") & (r_arr[None, :] != "") & (~same_r)
            pos_weights = np.where(pos_mask & diff_r, 2.0, pos_weights)
            neg_weights = np.where(neg_mask & same_r, 2.0, neg_weights)

        pos_sum = max(float(np.sum(pos_weights)), 1.0)
        neg_sum = max(float(np.sum(neg_weights)), 1.0)
        margin = 0.35

        # Initialize projection near PCA/identity + small deterministic perturbation.
        w0 = rng.normal(0.0, 1.0 / math.sqrt(max(1, d_in)), size=(d_in, d_out))
        b0 = np.zeros(d_out, dtype=np.float64)
        theta0 = np.concatenate([w0.ravel(), b0])

        def _loss_and_grad(theta: Any) -> tuple[float, Any]:
            w = theta[: d_in * d_out].reshape(d_in, d_out)
            b = theta[d_in * d_out :]
            raw = x_opt @ w + b[None, :]
            norms = np.sqrt(np.sum(raw * raw, axis=1, keepdims=True) + 1e-8)
            z = raw / norms
            sim = z @ z.T  # cosine similarity matrix in [-1, 1]

            # Smooth contrastive margin loss:
            # Pull positives toward sim = 1; push negatives below sim = margin.
            pos_err = 1.0 - sim
            pos_loss = float(np.sum(pos_weights * pos_err * pos_err)) / pos_sum
            neg_hinge = np.maximum(0.0, sim - margin)
            neg_loss = float(np.sum(neg_weights * neg_hinge * neg_hinge)) / neg_sum
            reg_loss = 0.5 * self.l2_reg * float(np.sum(w * w))
            total_loss = pos_loss + neg_loss + reg_loss

            # Analytic gradient wrt sim -> z -> raw -> (w, b)
            d_sim = (-2.0 / pos_sum) * pos_weights * pos_err + (
                2.0 / neg_sum
            ) * neg_weights * neg_hinge
            d_z = (d_sim + d_sim.T) @ z
            proj_dot = np.sum(d_z * z, axis=1, keepdims=True)
            d_raw = (d_z - proj_dot * z) / norms
            d_w = x_opt.T @ d_raw + self.l2_reg * w
            d_b = np.sum(d_raw, axis=0)
            return total_loss, np.concatenate([d_w.ravel(), d_b])

        res = optimize.minimize(
            _loss_and_grad,
            theta0,
            jac=True,
            method="L-BFGS-B",
            options={"maxiter": self.max_iter},
        )
        w_opt = res.x[: d_in * d_out].reshape(d_in, d_out)
        b_opt = res.x[d_in * d_out :]

        self.classes = classes
        self._proj = np.asarray(w_opt, dtype=np.float64)
        self._bias = np.asarray(b_opt, dtype=np.float64)

        # Compute unit-normalized class prototypes on full training embeddings
        z_all = self._project(x_std)
        protos = np.zeros((len(classes), d_out), dtype=np.float64)
        for c in range(len(classes)):
            proto = np.mean(z_all[y == c], axis=0)
            nrm = float(np.linalg.norm(proto))
            protos[c] = proto / nrm if nrm > 1e-8 else proto
        self._prototypes = protos

    def _project(self, x_std: Any) -> Any:
        np = _require_numpy()
        raw = x_std @ self._proj + self._bias[None, :]
        norms = np.sqrt(np.sum(raw * raw, axis=1, keepdims=True) + 1e-8)
        return raw / norms

    def embed(self, x: Any, mask: Any) -> Any:
        x_std = self._scaler.transform(x, mask)
        return _check_finite_array("embedding", self._project(x_std))

    def score(self, x: Any, mask: Any) -> tuple[list[str], Any]:
        z = self.embed(x, mask)
        logits = (z @ self._prototypes.T) / max(self.temperature, 1e-3)
        return list(self.classes), _check_finite_array("probabilities", _softmax(logits))

    def save(self, directory: Path) -> None:
        np = _require_numpy()
        directory.mkdir(parents=True, exist_ok=True)
        arrays = self._scaler.to_arrays()
        arrays["proj"] = self._proj
        arrays["bias"] = self._bias
        arrays["prototypes"] = self._prototypes
        np.savez(directory / "weights.npz", **arrays)
        meta = {
            "format": PLUGIN_FORMAT,
            "plugin_kind": self.plugin_kind,
            "name": self.name,
            "classes": self.classes,
            "embed_dim": self.embed_dim,
            "temperature": self.temperature,
            "l2_reg": self.l2_reg,
            "max_iter": self.max_iter,
        }
        (directory / "meta.json").write_text(json.dumps(meta, indent=2, sort_keys=True), "utf-8")

    @classmethod
    def load(cls, directory: Path) -> ContrastiveMetricPlugin:
        np = _require_numpy()
        meta = json.loads((directory / "meta.json").read_text("utf-8"))
        if meta.get("plugin_kind") != cls.plugin_kind:
            raise HalbrandError(f"Expected {cls.plugin_kind}, got {meta.get('plugin_kind')}")
        plugin = cls(
            name=meta["name"],
            embed_dim=int(meta["embed_dim"]),
            temperature=float(meta["temperature"]),
            l2_reg=float(meta["l2_reg"]),
            max_iter=int(meta["max_iter"]),
        )
        plugin.classes = list(meta["classes"])
        with np.load(directory / "weights.npz", allow_pickle=False) as arrays:
            plugin._scaler.load_arrays(arrays)
            plugin._proj = _check_finite_array("proj", arrays["proj"])
            plugin._bias = _check_finite_array("bias", arrays["bias"])
            plugin._prototypes = _check_finite_array("prototypes", arrays["prototypes"])
        return plugin


_PLUGIN_REGISTRY: dict[str, type[Any]] = {
    GradientBoostedPlugin.plugin_kind: GradientBoostedPlugin,
    MlpPlugin.plugin_kind: MlpPlugin,
    ContrastiveMetricPlugin.plugin_kind: ContrastiveMetricPlugin,
}


def load_plugin(directory: Path) -> EstimatorPlugin:
    """Loads a saved plug-in by its `meta.json` `plugin_kind`, strictly without pickle."""
    meta = json.loads((directory / "meta.json").read_text("utf-8"))
    kind = str(meta.get("plugin_kind", ""))
    cls = _PLUGIN_REGISTRY.get(kind)
    if cls is None:
        raise HalbrandError(f"Unknown plugin_kind {kind!r}")
    loaded: EstimatorPlugin = cls.load(directory)
    return loaded


def _residualize_matrix(x_std: Any, runners: Sequence[str | None]) -> Any:
    np = _require_numpy()
    groups: dict[str, list[int]] = {}
    for idx, runner in enumerate(runners):
        if runner:
            groups.setdefault(runner, []).append(idx)
    valid_groups = {r: idxs for r, idxs in groups.items() if len(idxs) >= 2}
    if len(valid_groups) < 2:
        return x_std
    out = x_std.copy()
    for idxs in valid_groups.values():
        out[idxs] -= np.mean(out[idxs], axis=0, keepdims=True)
    return out


@dataclass
class PluginGate:
    """Frozen open-set gate calibrated strictly on `calibration` + `outsider_calibration`."""

    ood_method: OodMethod
    status: str
    min_top_score: float
    min_margin_gap: float
    max_ood_distance: float
    conformal_q_hat: float | None
    calibration_correct: int
    calibration_wrong: int
    calibration_outsiders_named: int
    calibration_known_total: int
    calibration_outsider_total: int

    def check(self, probs: Any, ood_dist: float) -> tuple[bool, int, str]:
        """Decides whether to name a trial (`(issued, best_class_idx, reason)`)."""
        np = _require_numpy()
        if self.status != "open":
            return False, -1, f"gate_closed:{self.status}"
        order = np.argsort(probs)[::-1]
        best = int(order[0])
        top = float(probs[best])
        runner_up = float(probs[order[1]]) if probs.size > 1 else 0.0
        if self.ood_method == "conformal":
            nc = (1.0 - top) + 0.1 * ood_dist
            if self.conformal_q_hat is not None and nc < self.conformal_q_hat:
                return True, best, "passed_conformal_gate"
            return False, best, "conformal_nonconformity_exceeded"
        if ood_dist > self.max_ood_distance:
            return False, best, "out_of_distribution_distance"
        if top >= self.min_top_score and (top - runner_up) >= self.min_margin_gap:
            return True, best, "passed_frozen_gate"
        return False, best, "candidate_ambiguity"

    def to_dict(self) -> dict[str, Any]:
        return {
            "ood_method": self.ood_method,
            "status": self.status,
            "min_top_score": self.min_top_score,
            "min_margin_gap": self.min_margin_gap,
            "max_ood_distance": self.max_ood_distance,
            "conformal_q_hat": self.conformal_q_hat,
            "calibration_correct": self.calibration_correct,
            "calibration_wrong": self.calibration_wrong,
            "calibration_outsiders_named": self.calibration_outsiders_named,
            "calibration_known_total": self.calibration_known_total,
            "calibration_outsider_total": self.calibration_outsider_total,
        }

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> PluginGate:
        return cls(
            ood_method=data["ood_method"],
            status=str(data["status"]),
            min_top_score=float(data["min_top_score"]),
            min_margin_gap=float(data["min_margin_gap"]),
            max_ood_distance=float(data["max_ood_distance"]),
            conformal_q_hat=(
                None if data.get("conformal_q_hat") is None else float(data["conformal_q_hat"])
            ),
            calibration_correct=int(data["calibration_correct"]),
            calibration_wrong=int(data["calibration_wrong"]),
            calibration_outsiders_named=int(data["calibration_outsiders_named"]),
            calibration_known_total=int(data["calibration_known_total"]),
            calibration_outsider_total=int(data["calibration_outsider_total"]),
        )


def _compute_ood_distances(
    ood_method: OodMethod,
    fit_emb: Any,
    fit_y: Any,
    n_classes: int,
    query_emb: Any,
    query_probs: Any,
    *,
    k_neighbors: int = 5,
) -> Any:
    """Computes per-sample OOD scores/distances (smaller = more in-distribution)."""
    np = _require_numpy()
    if query_emb.shape[0] == 0:
        return np.zeros(0, dtype=np.float64)

    if ood_method == "energy":
        # Negative log-sum-exp of clipped log-probabilities / scaled probabilities
        clipped = np.clip(query_probs, 1e-6, 1.0)
        # Higher max prob -> lower entropy; return Shannon entropy as non-negative OOD score.
        return -np.sum(clipped * np.log(clipped), axis=1)

    if ood_method == "knn":
        # Euclidean distance to k-th nearest fit embedding (standardized by fit median scale)
        dists = np.sqrt(
            np.maximum(
                0.0,
                np.sum(query_emb**2, axis=1, keepdims=True)
                + np.sum(fit_emb**2, axis=1)[None, :]
                - 2.0 * (query_emb @ fit_emb.T),
            )
        )
        k = min(k_neighbors, fit_emb.shape[0])
        kth = np.partition(dists, k - 1, axis=1)[:, k - 1]
        return kth / max(math.sqrt(fit_emb.shape[1]), 1.0)

    # Default & conformal base: regularized class-conditional Mahalanobis distance
    global_var = np.var(fit_emb, axis=0)
    global_var = np.where(global_var > 1e-12, global_var, 1.0)
    class_dists = []
    for c in range(n_classes):
        rows = fit_emb[fit_y == c]
        if rows.shape[0] < 2:
            continue
        mu_c = np.mean(rows, axis=0)
        var_c = 0.75 * np.var(rows, axis=0) + 0.25 * global_var
        std_c = np.sqrt(np.where(var_c > 1e-12, var_c, 1.0))
        z = (query_emb - mu_c[None, :]) / std_c[None, :]
        class_dists.append(np.sqrt(np.mean(z * z, axis=1)))
    if not class_dists:
        mu_g = np.mean(fit_emb, axis=0)
        std_g = np.sqrt(global_var)
        z = (query_emb - mu_g[None, :]) / std_g[None, :]
        return np.sqrt(np.mean(z * z, axis=1))
    return np.min(np.vstack(class_dists), axis=0)


def calibrate_plugin_gate(
    *,
    ood_method: OodMethod,
    cal_probs: Any,
    cal_dists: Any,
    cal_truth: Any,
    out_probs: Any,
    out_dists: Any,
    max_outsider_naming_rate: float = 0.10,
) -> PluginGate:
    """Calibrates a frozen open-set gate on calibration known and outsider runs."""
    np = _require_numpy()
    n_known = int(cal_probs.shape[0])
    n_out = int(out_probs.shape[0])
    if n_known == 0:
        return PluginGate(
            ood_method, "no_calibration_trials", 0.55, 0.10, 4.5, None, 0, 0, 0, 0, n_out
        )
    if n_out == 0:
        return PluginGate(
            ood_method, "no_calibration_outsiders", 0.55, 0.10, 4.5, None, 0, 0, 0, n_known, 0
        )

    most_outsiders = max_outsider_naming_rate * n_out
    cal_best = np.argmax(cal_probs, axis=1)
    cal_sorted = np.sort(cal_probs, axis=1)
    cal_top = cal_sorted[:, -1]
    cal_margin = cal_sorted[:, -1] - (cal_sorted[:, -2] if cal_probs.shape[1] > 1 else 0.0)

    out_sorted = np.sort(out_probs, axis=1)
    out_top = out_sorted[:, -1]
    out_margin = out_sorted[:, -1] - (out_sorted[:, -2] if out_probs.shape[1] > 1 else 0.0)

    if ood_method == "conformal":
        out_nc = np.sort((1.0 - out_top) + 0.1 * out_dists)
        allowed = max(0, min(n_out, math.floor(max_outsider_naming_rate * (n_out + 1)) - 1))
        if allowed == 0:
            q_hat = float(out_nc[0]) - 1e-12
        elif allowed >= n_out:
            q_hat = float(out_nc[-1]) + 1e-12
        else:
            q_hat = float(out_nc[allowed])
        cal_nc = (1.0 - cal_top) + 0.1 * cal_dists
        cal_pass = cal_nc < q_hat
        out_pass = ((1.0 - out_top) + 0.1 * out_dists) < q_hat
        correct = int(np.sum(cal_pass & (cal_best == cal_truth)))
        wrong = int(np.sum(cal_pass & (cal_best != cal_truth)))
        out_named = int(np.sum(out_pass))
        worth = correct - 2 * wrong
        if out_named > most_outsiders:
            status = "no_threshold_met_outsider_limit"
        elif worth <= 0:
            status = "no_threshold_beats_silence"
        else:
            status = "open"
        return PluginGate(
            ood_method,
            status,
            0.0,
            0.0,
            float("inf"),
            q_hat,
            correct,
            wrong,
            out_named,
            n_known,
            n_out,
        )

    top_grid = sorted(
        set(
            [0.50, 0.55, 0.60, 0.65, 0.70, 0.75, 0.80, 0.85, 0.90, 0.925, 0.95, 0.975, 0.99]
            + [float(np.quantile(cal_top, q)) for q in (0.2, 0.4, 0.6, 0.75, 0.85, 0.92)]
        )
    )
    margin_grid = [0.05, 0.10, 0.20, 0.35]
    dist_grid = sorted(
        set(
            [
                float(np.quantile(cal_dists, q))
                for q in (0.40, 0.55, 0.70, 0.80, 0.90, 0.95, 0.99, 1.0)
            ]
            + [4.5]
        )
    )

    best_key: tuple[int, int, int, float, float] | None = None
    best_gate: PluginGate | None = None
    for min_top in top_grid:
        for min_margin in margin_grid:
            for max_dist in dist_grid:
                out_named = int(
                    np.sum(
                        (out_dists <= max_dist) & (out_top >= min_top) & (out_margin >= min_margin)
                    )
                )
                if out_named > most_outsiders:
                    continue
                cal_pass = (
                    (cal_dists <= max_dist) & (cal_top >= min_top) & (cal_margin >= min_margin)
                )
                correct = int(np.sum(cal_pass & (cal_best == cal_truth)))
                wrong = int(np.sum(cal_pass & (cal_best != cal_truth)))
                worth = correct - 2 * wrong
                key = (worth, -out_named, correct, min_top, -max_dist)
                if best_key is None or key > best_key:
                    best_key = key
                    status = "open" if worth > 0 else "no_threshold_beats_silence"
                    best_gate = PluginGate(
                        ood_method=ood_method,
                        status=status,
                        min_top_score=min_top,
                        min_margin_gap=min_margin,
                        max_ood_distance=max_dist,
                        conformal_q_hat=None,
                        calibration_correct=correct,
                        calibration_wrong=wrong,
                        calibration_outsiders_named=out_named,
                        calibration_known_total=n_known,
                        calibration_outsider_total=n_out,
                    )

    if best_gate is None:
        return PluginGate(
            ood_method,
            "no_threshold_met_outsider_limit",
            0.55,
            0.10,
            4.5,
            None,
            0,
            0,
            n_out,
            n_known,
            n_out,
        )
    return best_gate


def _extract_study_matrix(
    study: Study,
    views: Sequence[str],
    cutoff: int,
    trial_ids: Sequence[str],
) -> tuple[list[str], list[str], Any, Any, list[bool]]:
    """Extracts and horizontally stacks one or more Rust views for `trial_ids`."""
    np = _require_numpy()
    cfg = study.bundle.read_study_config()
    extract_cfg = cfg.get("extract") or {}
    obs_by_trial: dict[str, list[dict[str, Any]]] = {tid: [] for tid in trial_ids}
    for row in study.bundle.read_observations():
        tid = row["trial_id"]
        if tid in obs_by_trial:
            obs_by_trial[tid].append(row)

    trials_payload = [{"trial_id": tid, "observations": obs_by_trial[tid]} for tid in trial_ids]
    tables = extract_features(
        trials_payload,
        views=list(views),
        cutoffs_ms=[cutoff],
        options=extract_cfg if extract_cfg else None,
    )

    feature_names: list[str] = []
    view_revisions: list[str] = []
    value_blocks: list[Any] = []
    mask_blocks: list[Any] = []
    issued = [True] * len(trial_ids)

    for table in tables:
        vname = str(table["view_name"])
        view_revisions.append(f"{vname}:{table['view_revision']}")
        for fname in table["feature_names"]:
            feature_names.append(f"{vname}::{fname}")
        rows = table["rows"]
        vals = np.array([r["values"] for r in rows], dtype=np.float64)
        masks = np.array([r["validity_mask"] for r in rows], dtype=bool)
        value_blocks.append(vals)
        mask_blocks.append(masks)
        for i, r in enumerate(rows):
            if r["state"] != "issued":
                issued[i] = False

    x = np.hstack(value_blocks) if value_blocks else np.zeros((len(trial_ids), 0), dtype=np.float64)
    mask = np.hstack(mask_blocks) if mask_blocks else np.zeros((len(trial_ids), 0), dtype=bool)
    return feature_names, view_revisions, x, mask, issued


def _primary_views_and_cutoff(
    study: Study, views: Sequence[str] | None, cutoff: int | None
) -> tuple[list[str], int]:
    cfg = study.bundle.read_study_config()
    primary = str(cfg.get("primary", ""))
    if "@" in primary:
        p_view, p_cut_s = primary.rsplit("@", 1)
        p_cut = int(p_cut_s)
    else:
        p_view = (cfg.get("views") or ["counts_v1"])[0]
        cutoffs = cfg.get("cutoffs_ms") or cfg.get("cutoffs_steps") or [1000]
        p_cut = int(cutoffs[0])
    chosen_views = list(views) if views is not None else [p_view]
    chosen_cutoff = int(cutoff) if cutoff is not None else p_cut
    return chosen_views, chosen_cutoff


def train_study_plugin(
    study: Study,
    plugin: EstimatorPlugin,
    *,
    views: Sequence[str] | None = None,
    cutoff: int | None = None,
    ood_method: OodMethod = "class_mahalanobis",
    max_outsider_naming_rate: float | None = None,
    seed: int = 0,
) -> dict[str, Any]:
    """Trains and calibrates a Python `EstimatorPlugin` without touching test trials."""
    np = _require_numpy()
    if not study.bundle.splits_path.exists():
        study.plan()

    cfg = study.bundle.read_study_config()
    rate = (
        float(max_outsider_naming_rate)
        if max_outsider_naming_rate is not None
        else float((cfg.get("gate") or {}).get("max_outsider_naming_rate", 0.10))
    )
    chosen_views, chosen_cutoff = _primary_views_and_cutoff(study, views, cutoff)

    withdrawn = study.bundle.withdrawn_trials()
    splits = {r["trial_id"]: r["role"] for r in study.bundle.read_splits()}
    assignments = {r["trial_id"]: r for r in study.bundle.read_assignments()}
    labels_map = {r["trial_id"]: r["target"] for r in study.bundle.read_labels()}
    context_map = {r["trial_id"]: r for r in study.bundle.read_context()}

    dev_roles = {"fit", "selection", "calibration", "outsider_dev", "outsider_calibration"}
    dev_ids = [
        tid
        for tid, role in splits.items()
        if role in dev_roles
        and tid not in withdrawn
        and tid in assignments
        and assignments[tid].get("terminal_status") == "completed"
        and int(assignments[tid].get("dropped_events", 0)) == 0
    ]
    if not dev_ids:
        raise HalbrandError("No usable development trials found in study")

    feature_names, view_revisions, x_all, mask_all, issued = _extract_study_matrix(
        study, chosen_views, chosen_cutoff, dev_ids
    )

    def _indices(role: str, require_label: bool = True) -> list[int]:
        return [
            i
            for i, tid in enumerate(dev_ids)
            if splits[tid] == role and issued[i] and (not require_label or tid in labels_map)
        ]

    fit_idx = _indices("fit", require_label=True)
    cal_idx = _indices("calibration", require_label=True)
    sel_idx = _indices("selection", require_label=True)
    out_cal_idx = _indices("outsider_calibration", require_label=False)
    out_dev_idx = _indices("outsider_dev", require_label=False)

    if not fit_idx:
        raise HalbrandError("No usable fit trials for plugin training")

    fit_labels = [labels_map[dev_ids[i]] for i in fit_idx]
    fit_runners = [context_map.get(dev_ids[i], {}).get("runner") for i in fit_idx]
    plugin.fit(x_all[fit_idx], mask_all[fit_idx], fit_labels, runners=fit_runners, seed=seed)

    classes, _ = plugin.score(x_all[fit_idx[:1]], mask_all[fit_idx[:1]])
    class_to_idx = {c: i for i, c in enumerate(classes)}
    fit_y = np.array([class_to_idx[lbl] for lbl in fit_labels], dtype=np.int64)
    fit_emb = plugin.embed(x_all[fit_idx], mask_all[fit_idx])

    def _score_and_ood(idxs: list[int]) -> tuple[Any, Any]:
        if not idxs:
            return np.zeros((0, len(classes)), dtype=np.float64), np.zeros(0, dtype=np.float64)
        _, probs = plugin.score(x_all[idxs], mask_all[idxs])
        emb = plugin.embed(x_all[idxs], mask_all[idxs])
        dists = _compute_ood_distances(ood_method, fit_emb, fit_y, len(classes), emb, probs)
        return probs, dists

    cal_probs, cal_dists = _score_and_ood(cal_idx)
    cal_truth = np.array(
        [class_to_idx.get(labels_map[dev_ids[i]], -1) for i in cal_idx], dtype=np.int64
    )
    out_cal_probs, out_cal_dists = _score_and_ood(out_cal_idx)

    gate = calibrate_plugin_gate(
        ood_method=ood_method,
        cal_probs=cal_probs,
        cal_dists=cal_dists,
        cal_truth=cal_truth,
        out_probs=out_cal_probs,
        out_dists=out_cal_dists,
        max_outsider_naming_rate=rate,
    )

    # Compute development selection metrics (never touches sealed test!)
    sel_probs, sel_dists = _score_and_ood(sel_idx)
    out_dev_probs, out_dev_dists = _score_and_ood(out_dev_idx)
    sel_correct = sel_wrong = sel_abstain = 0
    for j, i in enumerate(sel_idx):
        issued_flag, pred_idx, _ = gate.check(sel_probs[j], float(sel_dists[j]))
        if not issued_flag:
            sel_abstain += 1
        elif classes[pred_idx] == labels_map[dev_ids[i]]:
            sel_correct += 1
        else:
            sel_wrong += 1
    out_dev_named = sum(
        1
        for j in range(len(out_dev_idx))
        if gate.check(out_dev_probs[j], float(out_dev_dists[j]))[0]
    )

    # Save weights + fit reference embeddings strictly without pickle inside bundle
    plugin_dir = study.bundle.root / "plugins" / plugin.name
    plugin.save(plugin_dir)
    ref_path = plugin_dir / "ood_reference.npz"
    np.savez(ref_path, fit_emb=fit_emb, fit_y=fit_y)

    weights_sha = _sha256_file(plugin_dir / "weights.npz")
    meta_sha = _sha256_file(plugin_dir / "meta.json")
    ref_sha = _sha256_file(ref_path)

    sources = [dev_ids[i] for i in (*fit_idx, *cal_idx, *out_cal_idx)]
    manifest_payload = {
        "format": PLUGIN_FORMAT,
        "plugin_name": plugin.name,
        "plugin_kind": plugin.plugin_kind,
        "views": chosen_views,
        "cutoff": chosen_cutoff,
        "feature_names": feature_names,
        "view_revisions": view_revisions,
        "classes": classes,
        "ood_method": ood_method,
        "gate": gate.to_dict(),
        "artifact_dir": f"plugins/{plugin.name}",
        "checksums": {
            "meta.json": meta_sha,
            "weights.npz": weights_sha,
            "ood_reference.npz": ref_sha,
        },
        "selection": {
            "known_total": len(sel_idx),
            "correct": sel_correct,
            "wrong": sel_wrong,
            "abstain": sel_abstain,
            "outsider_total": len(out_dev_idx),
            "outsiders_named": out_dev_named,
        },
    }
    study.bundle.write_model(f"plugin_{plugin.name}", manifest_payload, sources=sources)
    return manifest_payload


def evaluate_study_plugin(
    study: Study,
    plugin_name: str,
    *,
    feature_names_override: Sequence[str] | None = None,
) -> dict[str, Any]:
    """Evaluates a trained Python plug-in on sealed test trials with lineage & checksum checks."""
    np = _require_numpy()
    # Reading via Rust bundle enforces manifest checksum AND withdrawal lineage!
    manifest = study.bundle.read_model(f"plugin_{plugin_name}")
    if manifest.get("format") != PLUGIN_FORMAT:
        raise HalbrandError(f"Unsupported plugin manifest format: {manifest.get('format')!r}")

    plugin_dir = study.bundle.root / str(manifest["artifact_dir"])
    for fname, expected_sha in manifest["checksums"].items():
        path = plugin_dir / fname
        if not path.exists():
            raise HalbrandError(f"Missing plugin artifact file: {path}")
        actual_sha = _sha256_file(path)
        if actual_sha != expected_sha:
            raise HalbrandError(
                f"Checksum mismatch for plugin artifact {fname!r} (modified after training)"
            )

    plugin = load_plugin(plugin_dir)
    with np.load(plugin_dir / "ood_reference.npz", allow_pickle=False) as ref:
        fit_emb = _check_finite_array("fit_emb", ref["fit_emb"])
        fit_y = np.asarray(ref["fit_y"], dtype=np.int64)

    views: list[str] = list(manifest["views"])
    cutoff = int(manifest["cutoff"])
    expected_features: list[str] = list(manifest["feature_names"])
    expected_revisions: list[str] = list(manifest["view_revisions"])
    classes: list[str] = list(manifest["classes"])
    ood_method: OodMethod = manifest["ood_method"]
    gate = PluginGate.from_dict(manifest["gate"])

    withdrawn = study.bundle.withdrawn_trials()
    splits = {r["trial_id"]: r["role"] for r in study.bundle.read_splits()}
    assignments = {r["trial_id"]: r for r in study.bundle.read_assignments()}
    labels_map = {r["trial_id"]: r["target"] for r in study.bundle.read_labels()}
    context_map = {r["trial_id"]: r for r in study.bundle.read_context()}

    test_ids = [
        tid
        for tid, role in splits.items()
        if role in {"test", "outsider_test"}
        and tid not in withdrawn
        and tid in assignments
        and assignments[tid].get("terminal_status") == "completed"
        and int(assignments[tid].get("dropped_events", 0)) == 0
    ]
    feature_names, view_revisions, x_test, mask_test, issued = _extract_study_matrix(
        study, views, cutoff, test_ids
    )
    actual_features = (
        list(feature_names_override) if feature_names_override is not None else feature_names
    )
    if actual_features != expected_features:
        raise HalbrandError(
            "Feature column order mismatch between trained plugin and evaluation data"
        )
    if view_revisions != expected_revisions:
        raise HalbrandError(
            f"View revision mismatch: expected {expected_revisions}, got {view_revisions}"
        )

    test_use = study.bundle.record_test_opening([f"plugin_{plugin_name}"])

    known_idx = [
        i
        for i, tid in enumerate(test_ids)
        if splits[tid] == "test" and issued[i] and tid in labels_map
    ]
    out_idx = [i for i, tid in enumerate(test_ids) if splits[tid] == "outsider_test" and issued[i]]

    def _eval_indices(idxs: list[int]) -> tuple[Any, Any]:
        if not idxs:
            return np.zeros((0, len(classes)), dtype=np.float64), np.zeros(0, dtype=np.float64)
        _, probs = plugin.score(x_test[idxs], mask_test[idxs])
        emb = plugin.embed(x_test[idxs], mask_test[idxs])
        dists = _compute_ood_distances(ood_method, fit_emb, fit_y, len(classes), emb, probs)
        return probs, dists

    known_probs, known_dists = _eval_indices(known_idx)
    out_probs, out_dists = _eval_indices(out_idx)

    correct = wrong = abstain = 0
    by_runner: dict[str, dict[str, int]] = {}
    for j, i in enumerate(known_idx):
        tid = test_ids[i]
        runner = str(context_map.get(tid, {}).get("runner", "unknown"))
        bucket = by_runner.setdefault(runner, {"correct": 0, "wrong": 0, "abstain": 0})
        issued_flag, pred_idx, _ = gate.check(known_probs[j], float(known_dists[j]))
        if not issued_flag:
            abstain += 1
            bucket["abstain"] += 1
        elif classes[pred_idx] == labels_map[tid]:
            correct += 1
            bucket["correct"] += 1
        else:
            wrong += 1
            bucket["wrong"] += 1

    outsiders_named = sum(
        1 for j in range(len(out_idx)) if gate.check(out_probs[j], float(out_dists[j]))[0]
    )
    n_known = len(known_idx)
    n_out = len(out_idx)
    named_known = correct + wrong
    return {
        "plugin_name": plugin_name,
        "plugin_kind": manifest["plugin_kind"],
        "views": views,
        "cutoff": cutoff,
        "ood_method": ood_method,
        "gate_status": gate.status,
        "test_use": test_use,
        "known": {
            "eligible": n_known,
            "issued": named_known,
            "correct": correct,
            "wrong": wrong,
            "abstain": abstain,
            "coverage": (named_known / n_known) if n_known > 0 else 0.0,
            "selective_error": (wrong / named_known) if named_known > 0 else 0.0,
        },
        "outsider": {
            "eligible": n_out,
            "named_wrongly": outsiders_named,
            "naming_rate": (outsiders_named / n_out) if n_out > 0 else 0.0,
        },
        "by_runner": by_runner,
    }
