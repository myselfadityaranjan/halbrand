"""Pre-registered SWE-bench Verified open-set fingerprinting hillclimb on `boat.dev`.

Usage:
    # 1. Strip raw trajectories locally to a compact content-free JSONL file
    python studies/swe_bench_hillclimb/run.py export-actions \
        --traces ~/halbrand-data/swe-bench --out /tmp/swebench_actions.json

    # 2. Run Stage 1 (development ablation sweep) across parallel boat.dev VMs
    python studies/swe_bench_hillclimb/run.py dev \
        --actions /tmp/swebench_actions.json \
        --out studies/swe_bench_hillclimb/dev_results.json \
        --backend boat

    # 3. Run Stage 2 (single sealed test evaluation on frozen dev winners) on boat.dev
    python studies/swe_bench_hillclimb/run.py sealed \
        --actions /tmp/swebench_actions.json \
        --dev-results studies/swe_bench_hillclimb/dev_results.json \
        --out studies/swe_bench_hillclimb/results.json \
        --backend boat
"""

from __future__ import annotations

import argparse
import hashlib
import itertools
import json
import math
import os
import sys
import tempfile
import time
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
from typing import Any

os.environ.setdefault("OMP_NUM_THREADS", "1")
os.environ.setdefault("OPENBLAS_NUM_THREADS", "1")

ROOT = Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(ROOT / "scripts"))
sys.path.insert(0, str(ROOT / "studies" / "swe_bench_harness"))

import halbrand as hb  # noqa: E402
from halbrand.adapters import SHARED_ACTIONS, read_trace, to_observations  # noqa: E402
from halbrand.plugins import (  # noqa: E402
    ContrastiveMetricPlugin,
    GradientBoostedPlugin,
    MlpPlugin,
    OodMethod,
    _compute_ood_distances,
    calibrate_plugin_gate,
)
from halbrand.storage import RunBundle  # noqa: E402

MODELS = ("sonnet-4", "gpt-5", "kimi-k2", "qwen3-coder")
HARNESSES = ("openhands", "mini")
PAIRS = list(itertools.combinations(MODELS, 2))
SEED = 111
DEV_CUTOFFS = (10, 20, 40)
ALL_CUTOFFS = (5, 10, 20, 40)

VIEW_SETS: dict[str, tuple[str, ...]] = {
    "counts_v1": ("counts_v1",),
    "order_v1": ("order_v1",),
    "rhythm_v1": ("rhythm_v1",),
    "ngrams_v1": ("ngrams_v1",),
    "trajectory_v1": ("trajectory_v1",),
    "stacked_core": ("counts_v1", "order_v1", "rhythm_v1", "trajectory_v1"),
    "stacked_all": ("counts_v1", "order_v1", "rhythm_v1", "ngrams_v1", "trajectory_v1"),
}

PLUGIN_MODELS = ("gbdt", "gbdt_resid", "mlp", "mlp_resid", "contrastive")
OOD_METHODS: tuple[OodMethod, ...] = ("class_mahalanobis", "knn", "energy", "conformal")
RUST_MODELS = ("logistic", "residual_logistic", "white_tree")


def is_pilot(task: str) -> bool:
    return int(hashlib.sha256(f"pilot:{task}".encode()).hexdigest(), 16) % 8 == 0


def _read_one(path: Path) -> tuple[str, str, str, list[list[Any]]]:
    actions = read_trace(path.read_text(encoding="utf-8"))
    if actions is None:
        raise ValueError(f"Unreadable trace: {path}")
    return (
        path.stem,
        path.parts[-2],
        path.parts[-3],
        [[step, kind] for step, kind in actions.shared],
    )


def export_content_free_actions(traces_root: Path, out_path: Path, workers: int = 8) -> None:
    paths = [
        p
        for harness in HARNESSES
        for model in MODELS
        for p in sorted((traces_root / harness / model).glob("*__*-*.json"))
        if not p.stem.startswith("swe-bench_") and not is_pilot(p.stem)
    ]
    with ProcessPoolExecutor(max_workers=workers) as ex:
        rows = list(ex.map(_read_one, paths, chunksize=32))
    payload = {
        "models": list(MODELS),
        "harnesses": list(HARNESSES),
        "vocabulary": list(SHARED_ACTIONS),
        "n_traces": len(rows),
        "n_tasks": len({r[0] for r in rows}),
        "traces": [
            {"task": t, "model": m, "harness": h, "actions": acts} for t, m, h, acts in rows
        ],
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(payload), encoding="utf-8")
    print(f"Exported {len(rows)} content-free traces ({payload['n_tasks']} tasks) -> {out_path}")


def load_actions(path: Path) -> dict[tuple[str, str, str], list[tuple[int, str]]]:
    raw = json.loads(path.read_text(encoding="utf-8"))
    return {
        (row["task"], row["model"], row["harness"]): [(int(s), str(k)) for s, k in row["actions"]]
        for row in raw["traces"]
    }


def _study_toml(pair: tuple[str, str], view: str, cutoff: int) -> str:
    return f"""version = 1
recipe = "agent"
claim = "model_family"
candidates = {json.dumps(list(pair))}
vary = ["runner"]
views = ["{view}"]
cutoffs_steps = [{cutoff}]
primary = "{view}@{cutoff}"
seed = {SEED}

[extract]
vocabulary = {json.dumps(list(SHARED_ACTIONS))}
bit_target_kind = "read"
"""


def _build_planned_study(
    folder: Path,
    traces: dict[tuple[str, str, str], list[tuple[int, str]]],
    pair: tuple[str, str],
    view: str,
    cutoff: int,
) -> hb.Study:
    tasks = sorted({task for task, _, _ in traces})
    trials = [(t, m, h, f"{t}/{h}/{m}") for t in tasks for m in MODELS for h in HARNESSES]
    bundle = RunBundle.init(folder, _study_toml(pair, view, cutoff))
    bundle.write_assignments(
        [
            {
                "trial_id": tid,
                "block_id": task,
                "planned_role": "known" if model in pair else "outsider",
                "terminal_status": "completed" if (task, model, harness) in traces else "failed",
            }
            for task, model, harness, tid in trials
        ]
    )
    bundle.write_observations(
        [
            ev
            for task, model, harness, tid in trials
            if (task, model, harness) in traces
            for ev in to_observations(tid, traces[task, model, harness])
            if ev["available_ms"] <= cutoff
        ]
    )
    bundle.write_context(
        [{"trial_id": tid, "task_lineage": t, "runner": h} for t, _, h, tid in trials]
    )
    bundle.write_labels(
        [{"trial_id": tid, "target": m, "source": "self_declared"} for _, m, _, tid in trials],
        allow_self_declared=True,
    )
    study = hb.Study(folder)
    study.plan()
    return study


def _make_plugin(model_key: str) -> Any:
    if model_key == "gbdt":
        return GradientBoostedPlugin(
            name="gbdt", n_estimators=60, max_depth=3, learning_rate=0.07, residualize_runners=False
        )
    if model_key == "gbdt_resid":
        return GradientBoostedPlugin(
            name="gbdt_resid",
            n_estimators=60,
            max_depth=3,
            learning_rate=0.07,
            residualize_runners=True,
        )
    if model_key == "mlp":
        return MlpPlugin(
            name="mlp", hidden_layers=(64, 32), alpha=0.1, max_iter=350, residualize_runners=False
        )
    if model_key == "mlp_resid":
        return MlpPlugin(
            name="mlp_resid",
            hidden_layers=(64, 32),
            alpha=0.1,
            max_iter=350,
            residualize_runners=True,
        )
    if model_key == "contrastive":
        return ContrastiveMetricPlugin(
            name="contrastive", embed_dim=16, temperature=0.25, l2_reg=0.05, max_iter=120
        )
    raise ValueError(f"Unknown plugin model: {model_key}")


def _extract_views_for_ids(
    study: hb.Study,
    trial_ids: list[str],
    views: tuple[str, ...],
    cutoff: int,
) -> dict[str, tuple[Any, Any, list[bool]]]:
    import numpy as np

    obs_by_trial: dict[str, list[dict[str, Any]]] = {tid: [] for tid in trial_ids}
    for row in study.bundle.read_observations():
        tid = row["trial_id"]
        if tid in obs_by_trial:
            obs_by_trial[tid].append(row)
    payload = [{"trial_id": tid, "observations": obs_by_trial[tid]} for tid in trial_ids]

    tables = hb.extract_features(
        payload,
        views=list(views),
        cutoffs_ms=[cutoff],
        options={"vocabulary": list(SHARED_ACTIONS), "bit_target_kind": "read"},
    )
    out: dict[str, tuple[Any, Any, list[bool]]] = {}
    for table in tables:
        vname = str(table["view_name"])
        rows = table["rows"]
        vals = np.array([r["values"] for r in rows], dtype=np.float64)
        masks = np.array([r["validity_mask"] for r in rows], dtype=bool)
        issued = [r["state"] == "issued" for r in rows]
        out[vname] = (vals, masks, issued)
    return out


def _eval_pair_dev(
    pair_idx: int, traces: dict[tuple[str, str, str], list[tuple[int, str]]]
) -> dict[str, Any]:
    """Runs the ENTIRE Stage 1 development sweep for one model pair — NEVER reads test splits."""
    import numpy as np

    pair = PAIRS[pair_idx]
    pair_name = f"{pair[0]}_vs_{pair[1]}"
    records: list[dict[str, Any]] = []
    all_views = ("counts_v1", "order_v1", "rhythm_v1", "ngrams_v1", "trajectory_v1")

    for cutoff in DEV_CUTOFFS:
        # Build one planned study per cutoff solely to obtain exact deterministic Halbrand splits.
        with tempfile.TemporaryDirectory() as tmp:
            study = _build_planned_study(Path(tmp) / "s.hb", traces, pair, "rhythm_v1", cutoff)
            splits = {r["trial_id"]: r["role"] for r in study.bundle.read_splits()}
            assignments = {r["trial_id"]: r for r in study.bundle.read_assignments()}
            labels_map = {r["trial_id"]: r["target"] for r in study.bundle.read_labels()}
            context_map = {r["trial_id"]: r for r in study.bundle.read_context()}

            # Strictly development splits ONLY — test & outsider_test are EXCLUDED here!
            dev_roles = {"fit", "selection", "calibration", "outsider_dev", "outsider_calibration"}
            dev_ids = [
                tid
                for tid, role in splits.items()
                if role in dev_roles
                and assignments[tid]["terminal_status"] == "completed"
                and int(assignments[tid].get("dropped_events", 0)) == 0
            ]

            # 1) Rust estimators on single views (dev selection only via study.train())
            for vname in all_views:
                with tempfile.TemporaryDirectory() as vtmp:
                    vstudy = _build_planned_study(Path(vtmp) / "v.hb", traces, pair, vname, cutoff)
                    for rust_model in RUST_MODELS:
                        fit_rep = vstudy.train(estimator=rust_model, challenger=None)  # type: ignore[arg-type]
                        sel = fit_rep["selection"][rust_model]
                        gate = fit_rep["models"][rust_model]["gate"]
                        sel_known = sel["known_trials"]
                        sel_named = sel["correct"] + sel["wrong"]
                        out_total = sel["outsider_trials"]
                        records.append(
                            {
                                "pair": pair_name,
                                "cutoff": cutoff,
                                "view_set": vname,
                                "model": f"rust:{rust_model}",
                                "ood_method": (
                                    "class_mahalanobis"
                                    if rust_model == "residual_logistic"
                                    else "pooled"
                                ),
                                "gate_status": gate["status"],
                                "sel_known": sel_known,
                                "sel_correct": sel["correct"],
                                "sel_wrong": sel["wrong"],
                                "sel_coverage": sel_named / sel_known if sel_known else 0.0,
                                "sel_error": sel["wrong"] / sel_named if sel_named else 0.0,
                                "out_dev_named": sel["outsiders_named"],
                                "out_dev_total": out_total,
                                "out_dev_rate": (
                                    sel["outsiders_named"] / out_total if out_total else 0.0
                                ),
                                "dev_worth": sel["correct"] - 2 * sel["wrong"],
                            }
                        )

            # 2) Python ML plug-ins across ALL view sets (single + multi-view) × 4 OOD gates!
            per_view = _extract_views_for_ids(study, dev_ids, all_views, cutoff)
            for vs_name, vtuple in VIEW_SETS.items():
                x_all = np.hstack([per_view[v][0] for v in vtuple])
                m_all = np.hstack([per_view[v][1] for v in vtuple])
                issued = [all(per_view[v][2][i] for v in vtuple) for i in range(len(dev_ids))]

                fit_idx = [i for i, t in enumerate(dev_ids) if splits[t] == "fit" and issued[i]]
                cal_idx = [
                    i for i, t in enumerate(dev_ids) if splits[t] == "calibration" and issued[i]
                ]
                sel_idx = [
                    i for i, t in enumerate(dev_ids) if splits[t] == "selection" and issued[i]
                ]
                out_cal_idx = [
                    i
                    for i, t in enumerate(dev_ids)
                    if splits[t] == "outsider_calibration" and issued[i]
                ]
                out_dev_idx = [
                    i for i, t in enumerate(dev_ids) if splits[t] == "outsider_dev" and issued[i]
                ]
                if not fit_idx or not cal_idx or not sel_idx or not out_cal_idx:
                    continue

                fit_labels = [labels_map[dev_ids[i]] for i in fit_idx]
                fit_runners = [context_map[dev_ids[i]].get("runner") for i in fit_idx]

                for model_key in PLUGIN_MODELS:
                    plugin = _make_plugin(model_key)
                    plugin.fit(
                        x_all[fit_idx], m_all[fit_idx], fit_labels, runners=fit_runners, seed=SEED
                    )
                    classes, _ = plugin.score(x_all[fit_idx[:1]], m_all[fit_idx[:1]])
                    c2i = {c: idx for idx, c in enumerate(classes)}
                    fit_y = np.array([c2i[lbl] for lbl in fit_labels], dtype=np.int64)
                    fit_emb = plugin.embed(x_all[fit_idx], m_all[fit_idx])

                    _, cal_probs = plugin.score(x_all[cal_idx], m_all[cal_idx])
                    cal_emb = plugin.embed(x_all[cal_idx], m_all[cal_idx])
                    cal_truth = np.array(
                        [c2i[labels_map[dev_ids[i]]] for i in cal_idx], dtype=np.int64
                    )

                    _, out_cal_probs = plugin.score(x_all[out_cal_idx], m_all[out_cal_idx])
                    out_cal_emb = plugin.embed(x_all[out_cal_idx], m_all[out_cal_idx])

                    _, sel_probs = plugin.score(x_all[sel_idx], m_all[sel_idx])
                    sel_emb = plugin.embed(x_all[sel_idx], m_all[sel_idx])

                    _, out_dev_probs = plugin.score(x_all[out_dev_idx], m_all[out_dev_idx])
                    out_dev_emb = plugin.embed(x_all[out_dev_idx], m_all[out_dev_idx])

                    for ood in OOD_METHODS:
                        cal_d = _compute_ood_distances(
                            ood, fit_emb, fit_y, len(classes), cal_emb, cal_probs
                        )
                        out_cal_d = _compute_ood_distances(
                            ood, fit_emb, fit_y, len(classes), out_cal_emb, out_cal_probs
                        )
                        gate = calibrate_plugin_gate(
                            ood_method=ood,
                            cal_probs=cal_probs,
                            cal_dists=cal_d,
                            cal_truth=cal_truth,
                            out_probs=out_cal_probs,
                            out_dists=out_cal_d,
                            max_outsider_naming_rate=0.10,
                        )
                        sel_d = _compute_ood_distances(
                            ood, fit_emb, fit_y, len(classes), sel_emb, sel_probs
                        )
                        out_dev_d = _compute_ood_distances(
                            ood, fit_emb, fit_y, len(classes), out_dev_emb, out_dev_probs
                        )
                        sel_c = sel_w = sel_a = 0
                        for j, i in enumerate(sel_idx):
                            ok, pred, _ = gate.check(sel_probs[j], float(sel_d[j]))
                            if not ok:
                                sel_a += 1
                            elif classes[pred] == labels_map[dev_ids[i]]:
                                sel_c += 1
                            else:
                                sel_w += 1
                        out_n = sum(
                            1
                            for j in range(len(out_dev_idx))
                            if gate.check(out_dev_probs[j], float(out_dev_d[j]))[0]
                        )
                        sel_named = sel_c + sel_w
                        records.append(
                            {
                                "pair": pair_name,
                                "cutoff": cutoff,
                                "view_set": vs_name,
                                "model": f"plugin:{model_key}",
                                "ood_method": ood,
                                "gate_status": gate.status,
                                "sel_known": len(sel_idx),
                                "sel_correct": sel_c,
                                "sel_wrong": sel_w,
                                "sel_coverage": sel_named / len(sel_idx) if sel_idx else 0.0,
                                "sel_error": sel_w / sel_named if sel_named else 0.0,
                                "out_dev_named": out_n,
                                "out_dev_total": len(out_dev_idx),
                                "out_dev_rate": out_n / len(out_dev_idx) if out_dev_idx else 0.0,
                                "dev_worth": sel_c - 2 * sel_w,
                            }
                        )

    return {"pair": pair_name, "records": records}


def _passes(cov: float, err: float, out_rate: float) -> bool:
    return cov >= 0.20 and err <= 0.10 and out_rate <= 0.10


def _eval_pair_sealed(
    pair_idx: int,
    traces: dict[tuple[str, str, str], list[tuple[int, str]]],
    frozen_global: dict[str, str],
    per_cell_winners: dict[str, dict[str, str]],
) -> dict[str, Any]:
    """Single sealed evaluation for one model pair on the frozen configurations + Rule 3 audit."""
    pair = PAIRS[pair_idx]
    pair_name = f"{pair[0]}_vs_{pair[1]}"
    sealed_rows: list[dict[str, Any]] = []

    def _run_config(
        study: hb.Study,
        cutoff: int,
        view_set: str,
        model_spec: str,
        ood_method: OodMethod,
    ) -> dict[str, Any]:
        if model_spec.startswith("rust:"):
            est = model_spec.split(":", 1)[1]
            study.train(estimator=est, challenger=None)  # type: ignore[arg-type]
            ev = study.evaluate(model_name=est)["models"][est]  # type: ignore[arg-type]
            known = ev["scorecard"]["known"]
            out = ev["scorecard"]["outsider"]
            cov = float(known["coverage"])
            err = float(known["selective_error"]) if known["selective_error"] is not None else 0.0
            out_rate = (
                float(out["naming_rate_eligible"])
                if out["naming_rate_eligible"] is not None
                else 0.0
            )
            return {
                "gate_status": ev["gate"]["status"],
                "known_eligible": known["issued"] + known["abstain"],
                "known_correct": known["correct"],
                "known_wrong": known["wrong"],
                "coverage": cov,
                "selective_error": err,
                "outsider_eligible": out["eligible"],
                "outsider_named": out["named_wrongly"],
                "outsider_rate": out_rate,
                "passed": _passes(cov, err, out_rate),
            }
        model_key = model_spec.split(":", 1)[1]
        plugin = _make_plugin(model_key)
        study.train_plugin(
            plugin,
            views=list(VIEW_SETS[view_set]),
            cutoff=cutoff,
            ood_method=ood_method,
            seed=SEED,
        )
        ev = study.evaluate_plugin(plugin.name)
        known = ev["known"]
        out = ev["outsider"]
        return {
            "gate_status": ev["gate_status"],
            "known_eligible": known["eligible"],
            "known_correct": known["correct"],
            "known_wrong": known["wrong"],
            "coverage": known["coverage"],
            "selective_error": known["selective_error"],
            "outsider_eligible": out["eligible"],
            "outsider_named": out["named_wrongly"],
            "outsider_rate": out["naming_rate"],
            "passed": _passes(known["coverage"], known["selective_error"], out["naming_rate"]),
        }

    # Evaluate:
    # A) Rust residual_logistic across new views (rhythm_v1, ngrams_v1, trajectory_v1) x 4 cutoffs
    #    (72 cells = 6 pairs x 3 new views x 4 cutoffs) + exact audit check for Rule 3!
    rust_new_views = ("rhythm_v1", "ngrams_v1", "trajectory_v1")
    for vname in rust_new_views:
        for cutoff in ALL_CUTOFFS:
            with tempfile.TemporaryDirectory() as tmp:
                study = _build_planned_study(Path(tmp) / "s.hb", traces, pair, vname, cutoff)
                # Compute exact pre-training audit on dev split (Rule 3)
                labels = {r["trial_id"]: r["target"] for r in study.bundle.read_labels()}
                dev_ids = [
                    s["trial_id"]
                    for s in study.bundle.read_splits()
                    if s["role"] in ("fit", "selection", "outsider_dev")
                    and s["excluded_reason"] is None
                ]
                known_dev = [t for t in dev_ids if labels[t] in pair]
                dev_tasks = len({t.split("/")[0] for t in known_dev})
                target = math.ceil(0.10 * dev_tasks)
                budget = math.floor(0.10 * (len(dev_ids) - len(known_dev)))
                tolerance = math.floor(0.05 * len(known_dev))
                audit = study.audit(target=target, budget=budget, max_known_errors=tolerance)
                rec = audit.get("recommendation") or {}
                audit_answer = str(rec.get("status", "unknown"))

                res = _run_config(
                    study, cutoff, vname, "rust:residual_logistic", "class_mahalanobis"
                )
                sealed_rows.append(
                    {
                        "track": "rust_residual_new_views",
                        "pair": pair_name,
                        "cutoff": cutoff,
                        "view_set": vname,
                        "model": "rust:residual_logistic",
                        "ood_method": "class_mahalanobis",
                        "audit_answer": audit_answer,
                        **res,
                    }
                )

    # B) Global frozen winner across all 6 pairs x 3 dev cutoffs (18 cells)
    for cutoff in DEV_CUTOFFS:
        with tempfile.TemporaryDirectory() as tmp:
            study = _build_planned_study(Path(tmp) / "g.hb", traces, pair, "rhythm_v1", cutoff)
            res = _run_config(
                study,
                cutoff,
                frozen_global["view_set"],
                frozen_global["model"],
                frozen_global["ood_method"],  # type: ignore[arg-type]
            )
            sealed_rows.append(
                {
                    "track": "global_dev_winner",
                    "pair": pair_name,
                    "cutoff": cutoff,
                    **frozen_global,
                    **res,
                }
            )

        # C) Per-cell development-selected winner across all 6 pairs x 3 dev cutoffs (18 cells)
        cell_key = f"{pair_name}@{cutoff}"
        w = per_cell_winners[cell_key]
        with tempfile.TemporaryDirectory() as tmp:
            study = _build_planned_study(Path(tmp) / "c.hb", traces, pair, "rhythm_v1", cutoff)
            res = _run_config(
                study,
                cutoff,
                w["view_set"],
                w["model"],
                w["ood_method"],  # type: ignore[arg-type]
            )
            sealed_rows.append(
                {
                    "track": "per_cell_dev_winner",
                    "pair": pair_name,
                    "cutoff": cutoff,
                    **w,
                    **res,
                }
            )

    return {"pair": pair_name, "sealed_rows": sealed_rows}


def select_frozen_winners(
    dev_records: list[dict[str, Any]],
) -> tuple[dict[str, str], dict[str, dict[str, str]]]:
    """Selects frozen global and per-cell winners strictly from Stage 1 development metrics."""
    # Aggregate by (view_set, model, ood_method) across all 18 (pair, cutoff) cells
    by_cfg: dict[tuple[str, str, str], list[dict[str, Any]]] = {}
    for rec in dev_records:
        key = (rec["view_set"], rec["model"], rec["ood_method"])
        by_cfg.setdefault(key, []).append(rec)

    def _cfg_score(items: list[dict[str, Any]]) -> tuple[int, int, float]:
        # Count dev cells passing (cov >= 0.20, err <= 0.10, out_dev_rate <= 0.10), then total worth
        dev_pass = sum(
            1
            for r in items
            if r["gate_status"] == "open"
            and _passes(r["sel_coverage"], r["sel_error"], r["out_dev_rate"])
        )
        safe_worth = sum(
            r["dev_worth"]
            for r in items
            if r["gate_status"] == "open" and r["out_dev_rate"] <= 0.10
        )
        mean_cov = sum(r["sel_coverage"] for r in items) / max(len(items), 1)
        return (dev_pass, safe_worth, mean_cov)

    best_cfg_key = max(by_cfg.keys(), key=lambda k: _cfg_score(by_cfg[k]))
    frozen_global = {
        "view_set": best_cfg_key[0],
        "model": best_cfg_key[1],
        "ood_method": best_cfg_key[2],
    }

    per_cell: dict[str, dict[str, str]] = {}
    for pair in PAIRS:
        pair_name = f"{pair[0]}_vs_{pair[1]}"
        for cutoff in DEV_CUTOFFS:
            cell_key = f"{pair_name}@{cutoff}"
            cands = [r for r in dev_records if r["pair"] == pair_name and r["cutoff"] == cutoff]
            best = max(
                cands,
                key=lambda r: (
                    1
                    if (
                        r["gate_status"] == "open"
                        and _passes(r["sel_coverage"], r["sel_error"], r["out_dev_rate"])
                    )
                    else 0,
                    1 if (r["gate_status"] == "open" and r["out_dev_rate"] <= 0.10) else 0,
                    r["dev_worth"] if r["out_dev_rate"] <= 0.10 else -9999,
                    -r["out_dev_rate"],
                    r["sel_coverage"],
                ),
            )
            per_cell[cell_key] = {
                "view_set": best["view_set"],
                "model": best["model"],
                "ood_method": best["ood_method"],
            }
    return frozen_global, per_cell


def _boat_setup_cmd() -> str:
    return (
        "set -euo pipefail\n"
        'export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"\n'
        "if ! command -v cargo >/dev/null 2>&1; then "
        "curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal; "
        'export PATH="$HOME/.cargo/bin:$PATH"; fi\n'
        "cd /home/user/halbrand\n"
        "python3 -m venv .venv && source .venv/bin/activate\n"
        "pip install -q --upgrade pip maturin numpy scikit-learn scipy\n"
        "maturin develop --release --manifest-path crates/halbrand-py/Cargo.toml\n"
    )


def run_dev_stage(actions_path: Path, out_path: Path, backend: str) -> None:
    t0 = time.monotonic()
    if backend == "local":
        traces = load_actions(actions_path)
        all_records: list[dict[str, Any]] = []
        for idx in range(len(PAIRS)):
            res = _eval_pair_dev(idx, traces)
            all_records.extend(res["records"])
            print(f"[local dev] finished pair {idx + 1}/{len(PAIRS)} ({res['pair']})")
    else:
        import boat_pool

        pool = boat_pool.BoatPool(ttl_s=3600, label="study=swebench-hillclimb-dev")
        with tempfile.TemporaryDirectory() as tmpdir:
            jobs = []
            for idx, _pair in enumerate(PAIRS):
                local_out = str(Path(tmpdir) / f"dev_pair_{idx}.json")
                remote_out = f"/tmp/dev_pair_{idx}.json"
                jobs.append(
                    boat_pool.ShardedJob(
                        job_id=f"dev-pair-{idx}",
                        upload_files={str(actions_path): "/tmp/swebench_actions.json"},
                        command=(
                            "source /home/user/halbrand/.venv/bin/activate && "
                            f"python /home/user/halbrand/studies/swe_bench_hillclimb/run.py "
                            f"worker-dev --actions /tmp/swebench_actions.json "
                            f"--pair-idx {idx} --out {remote_out}"
                        ),
                        collect_files={remote_out: local_out},
                        timeout_s=1200,
                    )
                )
            results = pool.run_sharded_jobs(
                jobs,
                push_dir=ROOT,
                remote_dir="/home/user/halbrand",
                setup_command=_boat_setup_cmd(),
                setup_timeout_s=900,
                name_prefix="hb-swebench-dev",
                on_job_done=lambda r: print(
                    f"[boat dev] {r.job_id} on {r.sandbox_id}: exit={r.exit_code} ({r.elapsed_s}s)"
                ),
            )
            failed = [r for r in results if not r.ok]
            if failed:
                raise RuntimeError(
                    f"Boat dev jobs failed: {[(r.job_id, r.stderr[-500:]) for r in failed]}"
                )
            all_records = []
            for idx in range(len(PAIRS)):
                shard = json.loads((Path(tmpdir) / f"dev_pair_{idx}.json").read_text("utf-8"))
                all_records.extend(shard["records"])

    frozen_global, per_cell = select_frozen_winners(all_records)
    summary = {
        "stage": "dev",
        "backend": backend,
        "elapsed_s": round(time.monotonic() - t0, 2),
        "n_records": len(all_records),
        "frozen_global_winner": frozen_global,
        "per_cell_winners": per_cell,
        "records": all_records,
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(f"Stage 1 dev complete in {summary['elapsed_s']}s. Global winner: {frozen_global}")


def run_sealed_stage(
    actions_path: Path, dev_results_path: Path, out_path: Path, backend: str
) -> None:
    t0 = time.monotonic()
    dev = json.loads(dev_results_path.read_text("utf-8"))
    frozen_global = dev["frozen_global_winner"]
    per_cell = dev["per_cell_winners"]

    if backend == "local":
        traces = load_actions(actions_path)
        all_rows: list[dict[str, Any]] = []
        for idx in range(len(PAIRS)):
            res = _eval_pair_sealed(idx, traces, frozen_global, per_cell)
            all_rows.extend(res["sealed_rows"])
            print(f"[local sealed] finished pair {idx + 1}/{len(PAIRS)} ({res['pair']})")
    else:
        import boat_pool

        pool = boat_pool.BoatPool(ttl_s=3600, label="study=swebench-hillclimb-sealed")
        with tempfile.TemporaryDirectory() as tmpdir:
            frozen_file = Path(tmpdir) / "frozen.json"
            frozen_file.write_text(
                json.dumps({"frozen_global": frozen_global, "per_cell": per_cell}), "utf-8"
            )
            jobs = []
            for idx in range(len(PAIRS)):
                local_out = str(Path(tmpdir) / f"sealed_pair_{idx}.json")
                remote_out = f"/tmp/sealed_pair_{idx}.json"
                jobs.append(
                    boat_pool.ShardedJob(
                        job_id=f"sealed-pair-{idx}",
                        upload_files={
                            str(actions_path): "/tmp/swebench_actions.json",
                            str(frozen_file): "/tmp/frozen.json",
                        },
                        command=(
                            "source /home/user/halbrand/.venv/bin/activate && "
                            f"python /home/user/halbrand/studies/swe_bench_hillclimb/run.py "
                            f"worker-sealed --actions /tmp/swebench_actions.json "
                            f"--frozen /tmp/frozen.json --pair-idx {idx} --out {remote_out}"
                        ),
                        collect_files={remote_out: local_out},
                        timeout_s=1200,
                    )
                )
            results = pool.run_sharded_jobs(
                jobs,
                push_dir=ROOT,
                remote_dir="/home/user/halbrand",
                setup_command=_boat_setup_cmd(),
                setup_timeout_s=900,
                name_prefix="hb-swebench-sealed",
                on_job_done=lambda r: print(
                    f"[boat sealed] {r.job_id} ({r.sandbox_id}): exit={r.exit_code} {r.elapsed_s}s"
                ),
            )
            failed = [r for r in results if not r.ok]
            if failed:
                raise RuntimeError(
                    f"Boat sealed jobs failed: {[(r.job_id, r.stderr[-500:]) for r in failed]}"
                )
            all_rows = []
            for idx in range(len(PAIRS)):
                shard = json.loads((Path(tmpdir) / f"sealed_pair_{idx}.json").read_text("utf-8"))
                all_rows.extend(shard["sealed_rows"])

    # Compute summary counts per track & Blueprint Rule 3 audit lift
    tracks: dict[str, dict[str, Any]] = {}
    for row in all_rows:
        t = tracks.setdefault(row["track"], {"total": 0, "open": 0, "passed": 0})
        t["total"] += 1
        if row["gate_status"] == "open":
            t["open"] += 1
        if row["passed"]:
            t["passed"] += 1

    audit_rows = [r for r in all_rows if r["track"] == "rust_residual_new_views"]
    audit_yes = [
        r
        for r in audit_rows
        if r.get("audit_answer") in ("test_on_fresh_data", "recommended", "pass")
    ]
    audit_no = [r for r in audit_rows if r.get("audit_answer") != "test_on_fresh_data"]
    rule3 = {
        "audit_recommended_total": len(audit_yes),
        "audit_recommended_passed": sum(1 for r in audit_yes if r["passed"]),
        "audit_not_recommended_total": len(audit_no),
        "audit_not_recommended_passed": sum(1 for r in audit_no if r["passed"]),
    }

    payload = {
        "stage": "sealed",
        "backend": backend,
        "elapsed_s": round(time.monotonic() - t0, 2),
        "frozen_global_winner": frozen_global,
        "per_cell_winners": per_cell,
        "track_summary": tracks,
        "rule3_audit_lift": rule3,
        "sealed_rows": all_rows,
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(payload, indent=2), encoding="utf-8")
    print(json.dumps({"track_summary": tracks, "rule3_audit_lift": rule3}, indent=2))


def main() -> int:
    p = argparse.ArgumentParser(description="SWE-bench Verified Open-Set Hillclimb Runner")
    sub = p.add_subparsers(dest="cmd", required=True)

    exp = sub.add_parser("export-actions")
    exp.add_argument("--traces", type=Path, required=True)
    exp.add_argument("--out", type=Path, required=True)

    dev = sub.add_parser("dev")
    dev.add_argument("--actions", type=Path, required=True)
    dev.add_argument("--out", type=Path, required=True)
    dev.add_argument("--backend", choices=("boat", "local"), default="boat")

    wdev = sub.add_parser("worker-dev")
    wdev.add_argument("--actions", type=Path, required=True)
    wdev.add_argument("--pair-idx", type=int, required=True)
    wdev.add_argument("--out", type=Path, required=True)

    sealed = sub.add_parser("sealed")
    sealed.add_argument("--actions", type=Path, required=True)
    sealed.add_argument("--dev-results", type=Path, required=True)
    sealed.add_argument("--out", type=Path, required=True)
    sealed.add_argument("--backend", choices=("boat", "local"), default="boat")

    wsealed = sub.add_parser("worker-sealed")
    wsealed.add_argument("--actions", type=Path, required=True)
    wsealed.add_argument("--frozen", type=Path, required=True)
    wsealed.add_argument("--pair-idx", type=int, required=True)
    wsealed.add_argument("--out", type=Path, required=True)

    args = p.parse_args()
    if args.cmd == "export-actions":
        export_content_free_actions(args.traces, args.out)
    elif args.cmd == "dev":
        run_dev_stage(args.actions, args.out, args.backend)
    elif args.cmd == "worker-dev":
        traces = load_actions(args.actions)
        res = _eval_pair_dev(args.pair_idx, traces)
        args.out.write_text(json.dumps(res), encoding="utf-8")
    elif args.cmd == "sealed":
        run_sealed_stage(args.actions, args.dev_results, args.out, args.backend)
    elif args.cmd == "worker-sealed":
        traces = load_actions(args.actions)
        frozen = json.loads(args.frozen.read_text("utf-8"))
        res = _eval_pair_sealed(args.pair_idx, traces, frozen["frozen_global"], frozen["per_cell"])
        args.out.write_text(json.dumps(res), encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
