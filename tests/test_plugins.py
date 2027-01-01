"""Tests for safe non-pickle Python ML plug-ins (`halbrand.plugins`)."""

from __future__ import annotations

from pathlib import Path

import numpy as np
import pytest

import halbrand as hb
from halbrand.errors import HalbrandError, WithdrawnError
from halbrand.plugins import (
    ContrastiveMetricPlugin,
    GradientBoostedPlugin,
    MlpPlugin,
    OodMethod,
    evaluate_study_plugin,
    load_plugin,
)


@pytest.mark.parametrize(
    "plugin",
    [
        GradientBoostedPlugin(name="gbdt_test", n_estimators=20, max_depth=2),
        MlpPlugin(name="mlp_test", hidden_layers=(16, 8), max_iter=350),
        ContrastiveMetricPlugin(name="contrastive_test", embed_dim=8, max_iter=60),
    ],
)
def test_plugins_save_load_without_pickle_and_reproduce_scores(
    tmp_path: Path, plugin: GradientBoostedPlugin | MlpPlugin | ContrastiveMetricPlugin
) -> None:
    rng = np.random.default_rng(42)
    x_a = rng.normal(loc=[-2.0, 2.0, 0.5, -0.5], scale=0.35, size=(40, 4))
    x_b = rng.normal(loc=[2.0, -2.0, -0.5, 0.5], scale=0.35, size=(40, 4))
    x = np.vstack([x_a, x_b])
    mask = np.ones_like(x, dtype=bool)
    mask[0, 1] = False  # verify fit-only median imputation handles masked cells
    labels = ["agent_a"] * 40 + ["agent_b"] * 40
    runners = ["r1" if i % 2 == 0 else "r2" for i in range(80)]

    plugin.fit(x, mask, labels, runners=runners, seed=7)
    classes1, probs1 = plugin.score(x, mask)
    emb1 = plugin.embed(x, mask)
    assert classes1 == ["agent_a", "agent_b"]
    assert probs1.shape == (80, 2)
    assert np.all(np.isfinite(probs1))
    assert np.all(np.isfinite(emb1))
    assert np.mean(np.argmax(probs1, axis=1) == np.array([0] * 40 + [1] * 40)) >= 0.95

    out_dir = tmp_path / plugin.name
    plugin.save(out_dir)
    # Confirm strictly non-pickle serialization (allow_pickle=False works, no .pkl/.pickle files)
    assert not list(out_dir.glob("*.pkl"))
    assert not list(out_dir.glob("*.pickle"))
    with np.load(out_dir / "weights.npz", allow_pickle=False) as loaded_npz:
        assert len(loaded_npz.files) > 0

    reloaded = load_plugin(out_dir)
    classes2, probs2 = reloaded.score(x, mask)
    emb2 = reloaded.embed(x, mask)
    assert classes2 == classes1
    np.testing.assert_allclose(probs2, probs1, atol=1e-12)
    np.testing.assert_allclose(emb2, emb1, atol=1e-12)


@pytest.mark.parametrize("ood_method", ["class_mahalanobis", "knn", "energy", "conformal"])
def test_study_train_and_evaluate_plugin_across_ood_methods(
    tmp_path: Path, ood_method: OodMethod
) -> None:
    study = hb.Study.synthetic(tmp_path / f"study_{ood_method}.hb", preset="nine_agents")
    plugin = GradientBoostedPlugin(name=f"gb_{ood_method}", n_estimators=25, max_depth=3)
    trained = study.train_plugin(
        plugin,
        views=["order_v1", "rhythm_v1"],
        cutoff=800,
        ood_method=ood_method,
        seed=11,
    )
    assert trained["views"] == ["order_v1", "rhythm_v1"]
    assert trained["ood_method"] == ood_method
    # Training must NOT open the sealed test set!
    assert study.bundle.read_manifest().get("test_openings", []) == []

    evaluated = study.evaluate_plugin(plugin.name)
    assert evaluated["test_use"]["times_opened"] == 1
    assert evaluated["known"]["eligible"] > 0
    assert evaluated["outsider"]["eligible"] > 0
    assert evaluated["outsider"]["naming_rate"] <= 0.25


def test_plugin_rejects_column_swap_tampered_weights_and_withdrawn_trials(tmp_path: Path) -> None:
    study = hb.Study.synthetic(tmp_path / "guard.hb", preset="nine_agents")
    plugin = ContrastiveMetricPlugin(name="contrastive_guard", embed_dim=8, max_iter=50)
    trained = study.train_plugin(plugin, views=["order_v1"], cutoff=800, seed=5)

    # 1. Swapped feature column order must be rejected before opening test
    swapped = list(reversed(trained["feature_names"]))
    with pytest.raises(HalbrandError, match="Feature column order mismatch"):
        evaluate_study_plugin(study, plugin.name, feature_names_override=swapped)

    # 2. Tampering with weights.npz must trigger SHA-256 checksum rejection
    weights_path = study.bundle.root / "plugins" / plugin.name / "weights.npz"
    original_bytes = weights_path.read_bytes()
    weights_path.write_bytes(original_bytes + b"\x00")
    with pytest.raises(HalbrandError, match="Checksum mismatch"):
        study.evaluate_plugin(plugin.name)
    weights_path.write_bytes(original_bytes)

    # 3. Withdrawing a training trial must block evaluation via Rust lineage!
    fit_trial = next(r["trial_id"] for r in study.bundle.read_splits() if r["role"] == "fit")
    study.withdraw(fit_trial, reason="participant requested removal")
    with pytest.raises(WithdrawnError):
        study.evaluate_plugin(plugin.name)
