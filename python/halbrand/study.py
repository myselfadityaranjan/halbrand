"""High-level `hb.Study` researcher API and `compare_runs` cross-run analyzer.

Enables the canonical 5-line workflow:
    import halbrand as hb
    study = hb.Study("agents.hb")
    study.audit()
    study.train()
    study.evaluate()
    study.report()
"""

from __future__ import annotations

import json
import pickle
from collections import defaultdict
from pathlib import Path
from typing import Any, Literal

import numpy as np

from halbrand._bridge import (
    analyze_coverage,
    assign_grouped_splits,
    compute_frontier,
    empirical_ceiling,
    replay_and_extract_batch,
    zero_budget_intersection,
)
from halbrand.hollin import (
    CellPurityBaseline,
    ContextShortcutDiagnostic,
    ScoringBatch,
    TrainingBatch,
    build_estimator,
    compute_agent_scorecard,
)
from halbrand.hollin.open_set import fit_and_calibrate_estimator
from halbrand.niniel import companion_agent_cohort, nine_agent_benchmark
from halbrand.storage import RunBundle


def _group_observations_by_trial(
    observations: list[dict[str, Any]],
) -> dict[str, list[dict[str, Any]]]:
    grouped: dict[str, list[dict[str, Any]]] = defaultdict(list)
    for obs in observations:
        grouped[obs["trial_id"]].append(obs)
    return grouped


def _extract_feature_map(
    trial_ids: list[str],
    obs_by_trial: dict[str, list[dict[str, Any]]],
    cutoff_ms: int,
    view_name: str,
    options: dict[str, Any] | None = None,
    source_granularity: str = "event_stream",
) -> dict[str, dict[str, Any]]:
    payload = [
        {"trial_id": tid, "observations": obs_by_trial.get(tid, [])} for tid in trial_ids
    ]
    extracted = replay_and_extract_batch(
        payload,
        cutoff_ms,
        view_name,
        options=options,
        source_granularity=source_granularity,
    )
    return {item["trial_id"]: item for item in extracted}


def _to_scoring_batch(
    trial_ids: list[str],
    feat_map: dict[str, dict[str, Any]],
    *,
    view_name: str,
    cutoff_ms: int,
    candidate_set_version: str = "v1",
) -> ScoringBatch:
    first_view = feat_map[trial_ids[0]]["view"]
    values = np.array([feat_map[t]["view"]["values"] for t in trial_ids], dtype=np.float64)
    masks = np.array([feat_map[t]["view"]["validity_mask"] for t in trial_ids], dtype=bool)
    keys = [feat_map[t]["view"]["exact_key"] for t in trial_ids]
    states = [feat_map[t]["view"]["state"] for t in trial_ids]
    return ScoringBatch(
        values=values,
        validity_mask=masks,
        feature_names=list(first_view["feature_names"]),
        units=list(first_view["units"]),
        exact_keys=keys,
        states=states,
        view_name=view_name,
        view_revision=first_view["view_revision"],
        cutoff_ms=cutoff_ms,
        candidate_set_version=candidate_set_version,
    )


class Study:
    """Researcher-facing handle for a Halbrand `.hb` study bundle."""

    def __init__(self, path: str | Path) -> None:
        self.bundle = RunBundle(path)
        self.root = self.bundle.root
        self._last_plan: dict[str, Any] | None = None
        self._last_audit: dict[str, Any] | None = None
        self._last_fit: dict[str, Any] | None = None
        self._last_eval: dict[str, Any] | None = None

    @classmethod
    def from_toml(
        cls,
        toml_path: str | Path,
        out_dir: str | Path,
        *,
        study_revision: str = "rev-01",
        owner: str = "local-researcher",
    ) -> Study:
        toml_text = Path(toml_path).read_text(encoding="utf-8")
        RunBundle.init(out_dir, toml_text, study_revision=study_revision, owner=owner)
        return cls(out_dir)

    @classmethod
    def synthetic(
        cls,
        out_dir: str | Path,
        *,
        preset: Literal["companion", "nine_agents"] = "companion",
        seed: int = 111,
    ) -> Study:
        """Bootstraps a complete synthetic `.hb` study bundle ready for audit/train/evaluate."""
        if preset == "companion":
            data = companion_agent_cohort()
            bundle = RunBundle.init(out_dir, data["study_toml"], study_revision="companion-v1")
            bundle.write_assignments(data["assignments"])
            bundle.write_observations(data["observations"])
            bundle.write_context(data["context"])
            bundle.write_labels(data["labels"])
            bundle.write_splits(data["splits"])
        elif preset == "nine_agents":
            data = nine_agent_benchmark(seed=seed)
            bundle = RunBundle.init(out_dir, data["study_toml"], study_revision="niniel-9agent-v1")
            bundle.write_assignments(data["assignments"])
            bundle.write_observations(data["observations"])
            bundle.write_context(data["context"])
            bundle.write_labels(data["labels"])
        else:
            raise ValueError(f"unknown synthetic preset '{preset}'")
        return cls(out_dir)

    def _primary_view_cutoff(self) -> tuple[str, int]:
        cfg = self.bundle.read_study_config()
        view, ms_str = cfg["primary"].split("@")
        return view, int(ms_str)

    def plan(self) -> dict[str, Any]:
        """Checks crossed-factor coverage via Rust `westfold` and materializes lineage splits."""
        cfg = self.bundle.read_study_config()
        assignments = self.bundle.read_assignments()
        context = {c["trial_id"]: c for c in self.bundle.read_context()}
        labels = {lbl["trial_id"]: lbl for lbl in self.bundle.read_labels()}

        known_slots: list[dict[str, Any]] = []
        runners_seen: set[str] = set()
        conds_seen: set[str] = set()
        lineage_pairs: list[tuple[str, str]] = []
        outsider_ids: list[tuple[str, str]] = []

        existing_splits = (
            {s["trial_id"]: s["role"] for s in self.bundle.read_splits()}
            if self.bundle.splits_path.exists()
            else {}
        )
        for a in assignments:
            tid = a["trial_id"]
            ctx = context.get(tid, {})
            lbl = labels.get(tid)
            lineage = ctx.get("task_lineage", a["block_id"])
            if a["planned_role"] == "outsider":
                outsider_ids.append((tid, lineage))
                continue
            lineage_pairs.append((tid, lineage))
            # Never inspect sealed test partitions when auditing training/development coverage.
            if existing_splits and existing_splits.get(tid) not in ("fit", "selection"):
                continue
            if lbl is not None and ctx:
                known_slots.append(
                    {
                        "block_id": a["block_id"],
                        "candidate": lbl["target"],
                        "runner": ctx["runner"],
                        "condition": ctx.get("condition", "default"),
                    }
                )
                runners_seen.add(ctx["runner"])
                conds_seen.add(ctx.get("condition", "default"))

        coverage = analyze_coverage(
            known_slots,
            candidates=cfg["candidates"],
            runners=sorted(runners_seen) or ["default"],
            conditions=sorted(conds_seen) or ["default"],
        )

        # Generate immutable lineage splits if not already present
        if not self.bundle.splits_path.exists() and lineage_pairs:
            split_rows = assign_grouped_splits(lineage_pairs, seed=cfg["seed"])
            # Assign outsiders to match their block's split or outsider_test/outsider_dev
            block_role = {r["group_id"]: r["role"] for r in split_rows}
            for tid, lineage in outsider_ids:
                parent_role = block_role.get(lineage, "test")
                if parent_role == "test":
                    out_role = "outsider_test"
                elif parent_role == "calibration":
                    out_role = "outsider_calibration"
                else:
                    out_role = "outsider_dev"
                split_rows.append(
                    {
                        "trial_id": tid,
                        "group_id": f"{lineage}::outsider",
                        "role": out_role,
                        "excluded_reason": None,
                    }
                )
            self.bundle.write_splits(split_rows)

        # Context-only shortcut diagnostic on development rows
        splits = {s["trial_id"]: s["role"] for s in self.bundle.read_splits()}
        dev_ctx = [
            context[a["trial_id"]]
            for a in assignments
            if a["planned_role"] == "known"
            and splits.get(a["trial_id"], "fit") in ("fit", "selection")
            and a["trial_id"] in context
            and a["trial_id"] in labels
        ]
        dev_lbl = [
            labels[a["trial_id"]]["target"]
            for a in assignments
            if a["planned_role"] == "known"
            and splits.get(a["trial_id"], "fit") in ("fit", "selection")
            and a["trial_id"] in context
            and a["trial_id"] in labels
        ]
        ctx_acc = None
        if len(set(dev_lbl)) >= 2:
            diag = ContextShortcutDiagnostic().fit(dev_ctx, dev_lbl, seed=cfg["seed"])
            ctx_acc = diag.accuracy(dev_ctx, dev_lbl)

        report = {
            "scope": "study_plan",
            "status": coverage["status"],
            "assigned_trials": len(assignments),
            "coverage": coverage,
            "context_shortcut_accuracy": ctx_acc,
            "splits_materialized": self.bundle.splits_path.exists(),
        }
        self.bundle.write_report("plan.json", report)
        self._last_plan = report
        return report

    def audit(
        self,
        *,
        target: int | None = None,
        budget: int | None = None,
        extract_options: dict[str, Any] | None = None,
    ) -> dict[str, Any]:
        """Runs pre-training exact feasibility audit on development splits via Rust `estel`."""
        cfg = self.bundle.read_study_config()
        if not self.bundle.splits_path.exists():
            self.plan()

        assignments = self.bundle.read_assignments()
        observations = self.bundle.read_observations()
        obs_by_trial = _group_observations_by_trial(observations)
        labels = {lbl["trial_id"]: lbl["target"] for lbl in self.bundle.read_labels()}
        splits = {s["trial_id"]: s["role"] for s in self.bundle.read_splits()}
        context = {c["trial_id"]: c for c in self.bundle.read_context()}

        # Strictly use development splits (never touch sealed test!)
        dev_known = [
            a
            for a in assignments
            if a["planned_role"] == "known"
            and splits.get(a["trial_id"]) in ("fit", "selection")
            and a["trial_id"] in labels
        ]
        dev_outsiders = [
            a
            for a in assignments
            if a["planned_role"] == "outsider"
            and splits.get(a["trial_id"]) in ("outsider_dev", "selection", "fit")
        ]
        # Fall back to all non-test outsiders only if no dedicated outsider_dev split exists
        if not dev_outsiders:
            dev_outsiders = [
                a
                for a in assignments
                if a["planned_role"] == "outsider"
                and splits.get(a["trial_id"]) != "outsider_test"
            ]

        dev_ids = [a["trial_id"] for a in dev_known + dev_outsiders]
        audit_cfg = cfg["audit"]
        req_target = target if target is not None else audit_cfg["min_complete_blocks"]
        req_budget = budget if budget is not None else audit_cfg["max_outside_names"]
        width_cap = audit_cfg["solver_width_cap"]

        views_report: dict[str, Any] = {}
        recommendation: dict[str, Any] = {"status": "no_listed_view_passes"}

        for view_name in cfg["views"]:
            for cutoff in cfg["cutoffs_ms"]:
                key_name = f"{view_name}@{cutoff}"
                feat_map = _extract_feature_map(
                    dev_ids, obs_by_trial, cutoff, view_name, options=extract_options
                )

                ceiling_rows: list[tuple[str, str]] = []
                groups: dict[str, list[tuple[str, str]]] = defaultdict(list)
                for a in dev_known:
                    tid = a["trial_id"]
                    ek = feat_map[tid]["view"]["exact_key"]
                    if ek is not None:
                        lbl = labels[tid]
                        ceiling_rows.append((ek, lbl))
                        groups[a["block_id"]].append((ek, lbl))

                outsider_keys: dict[str, str] = {}
                for a in dev_outsiders:
                    tid = a["trial_id"]
                    ek = feat_map[tid]["view"]["exact_key"]
                    if ek is not None:
                        outsider_keys[tid] = ek

                ceil_res = empirical_ceiling(ceiling_rows) if ceiling_rows else None
                frontier_res = None
                zero_res = None
                if groups and outsider_keys:
                    frontier_res = compute_frontier(
                        dict(groups),
                        outsider_keys,
                        enum_width_limit=width_cap,
                        allow_branch_and_bound=True,
                    )
                    zero_res = zero_budget_intersection(dict(groups), outsider_keys)
                elif groups:
                    zero_res = zero_budget_intersection(dict(groups), {})

                # Per-runner safe block inspection on zero budget
                safe_by_runner: dict[str, list[str]] = {}
                if zero_res is not None:
                    safe_set = set(zero_res["safe_keys"])
                    runners = sorted(
                        {
                            context[a["trial_id"]]["runner"]
                            for a in dev_known
                            if a["trial_id"] in context
                        }
                    )
                    blocks = sorted(groups)
                    for r in runners:
                        ok_blocks = []
                        for b in blocks:
                            b_rows = [
                                a
                                for a in dev_known
                                if a["block_id"] == b
                                and context.get(a["trial_id"], {}).get("runner") == r
                            ]
                            if b_rows and all(
                                feat_map[a["trial_id"]]["view"]["exact_key"] in safe_set
                                for a in b_rows
                            ):
                                ok_blocks.append(b)
                        safe_by_runner[r] = ok_blocks

                views_report[key_name] = {
                    "ceiling": ceil_res,
                    "frontier": frontier_res,
                    "zero_budget_intersection": zero_res,
                    "safe_by_runner": safe_by_runner,
                }

                if recommendation["status"] == "no_listed_view_passes":
                    if (
                        frontier_res is not None
                        and frontier_res["status"] == "exact"
                        and req_target < len(frontier_res["curve"])
                    ):
                        pt = frontier_res["curve"][req_target]
                        if pt["status"] == "exact" and pt["minimum"] <= req_budget:
                            recommendation = {
                                "status": "test_on_fresh_data",
                                "view": key_name,
                                "minimum": pt["minimum"],
                                "target": req_target,
                                "budget": req_budget,
                            }
                    elif (
                        frontier_res is None
                        and zero_res is not None
                        and len(zero_res["safe_groups"]) >= req_target
                    ):
                        recommendation = {
                            "status": "test_on_fresh_data",
                            "view": key_name,
                            "minimum": 0,
                            "target": req_target,
                            "budget": req_budget,
                        }

        report = {
            "scope": "development_table_only",
            "primary": cfg["primary"],
            "dev_known_trials": len(dev_known),
            "dev_outsider_trials": len(dev_outsiders),
            "request": {"target": req_target, "budget": req_budget},
            "views": views_report,
            "recommendation": recommendation,
        }
        self.bundle.write_report("audit.json", report)
        self._last_audit = report
        return report

    def train(
        self,
        *,
        estimator: str = "logistic",
        challenger: str | None = "white_tree",
        allow_negative_control: bool = False,
        extract_options: dict[str, Any] | None = None,
    ) -> dict[str, Any]:
        """Fits frozen baseline + challenger inside `hollin` on the training partition only."""
        cfg = self.bundle.read_study_config()
        plan_report = self._last_plan or self.plan()
        if plan_report["status"] != "crossed" and not allow_negative_control:
            raise ValueError(
                f"refusing unqualified attribution training on status='{plan_report['status']}'; "
                "collect missing crossed slots or explicitly pass allow_negative_control=True"
            )

        view_name, cutoff_ms = self._primary_view_cutoff()
        assignments = self.bundle.read_assignments()
        observations = self.bundle.read_observations()
        obs_by_trial = _group_observations_by_trial(observations)
        labels = {lbl["trial_id"]: lbl["target"] for lbl in self.bundle.read_labels()}
        splits = {s["trial_id"]: s["role"] for s in self.bundle.read_splits()}

        # Respect consent withdrawals before training ingestion
        for a in assignments:
            self.bundle.ensure_permitted(a["trial_id"])
            if a.get("participant_id"):
                self.bundle.ensure_permitted(a["participant_id"])

        fit_rows = [
            a
            for a in assignments
            if a["planned_role"] == "known"
            and splits.get(a["trial_id"]) == "fit"
            and a["trial_id"] in labels
        ]
        cal_rows = [
            a
            for a in assignments
            if a["planned_role"] == "known"
            and splits.get(a["trial_id"]) in ("calibration", "selection")
            and a["trial_id"] in labels
        ]
        cal_out_rows = [
            a
            for a in assignments
            if a["planned_role"] == "outsider"
            and splits.get(a["trial_id"]) in ("outsider_calibration", "outsider_dev")
        ]

        if not fit_rows:
            raise ValueError("no fit-partition known trials available for training")

        all_ids = [a["trial_id"] for a in fit_rows + cal_rows + cal_out_rows]
        feat_map = _extract_feature_map(
            all_ids, obs_by_trial, cutoff_ms, view_name, options=extract_options
        )

        fit_ids = [a["trial_id"] for a in fit_rows]
        fit_scoring = _to_scoring_batch(
            fit_ids, feat_map, view_name=view_name, cutoff_ms=cutoff_ms
        )
        train_batch = TrainingBatch(
            values=fit_scoring.values,
            validity_mask=fit_scoring.validity_mask,
            labels=[labels[t] for t in fit_ids],
            feature_names=fit_scoring.feature_names,
            units=fit_scoring.units,
            exact_keys=fit_scoring.exact_keys,
            view_name=view_name,
            view_revision=fit_scoring.view_revision,
            cutoff_ms=cutoff_ms,
        )

        cal_batch = (
            _to_scoring_batch(
                [a["trial_id"] for a in cal_rows],
                feat_map,
                view_name=view_name,
                cutoff_ms=cutoff_ms,
            )
            if cal_rows
            else None
        )
        cal_labels = [labels[a["trial_id"]] for a in cal_rows] if cal_rows else None
        cal_out_batch = (
            _to_scoring_batch(
                [a["trial_id"] for a in cal_out_rows],
                feat_map,
                view_name=view_name,
                cutoff_ms=cutoff_ms,
            )
            if cal_out_rows
            else None
        )

        trained_models: dict[str, dict[str, Any]] = {}
        model_names = [estimator] + ([challenger] if challenger and challenger != estimator else [])
        for name in model_names:
            est = build_estimator(name)
            fitted_est, gate = fit_and_calibrate_estimator(
                est,
                train_batch,
                cal_batch,
                cal_labels,
                outsider_cal_batch=cal_out_batch,
                seed=cfg["seed"],
            )
            artifact_path = self.bundle.model_dir / f"{name}.pkl"
            with artifact_path.open("wb") as f:
                pickle.dump({"estimator": fitted_est, "gate": gate}, f)
            self.bundle.register_lineage(f"model/{name}", "model", fit_ids[:32])
            trained_models[name] = {
                "artifact": f"model/{name}.pkl",
                "view": view_name,
                "cutoff_ms": cutoff_ms,
                "fit_trials": len(fit_ids),
                "calibration_trials": len(cal_rows),
                "gate": {
                    "min_top_score": gate.min_top_score,
                    "min_margin_gap": gate.min_margin_gap,
                    "max_ood_z_distance": gate.max_ood_z_distance,
                },
            }

        fit_report = {
            "scope": "research_only",
            "primary_model": estimator,
            "challenger_model": challenger,
            "view": view_name,
            "cutoff_ms": cutoff_ms,
            "models": trained_models,
        }
        self.bundle.write_report("fit.json", fit_report)
        self._last_fit = fit_report
        return fit_report

    def evaluate(
        self,
        *,
        model_name: str | None = None,
        extract_options: dict[str, Any] | None = None,
    ) -> dict[str, Any]:
        """Evaluates frozen trained model(s) on the sealed test and outsider partitions."""
        cfg = self.bundle.read_study_config()
        fit_report = self._last_fit or self.bundle.read_report("fit.json")
        view_name = fit_report["view"]
        cutoff_ms = int(fit_report["cutoff_ms"])

        assignments = self.bundle.read_assignments()
        observations = self.bundle.read_observations()
        obs_by_trial = _group_observations_by_trial(observations)
        labels = {lbl["trial_id"]: lbl["target"] for lbl in self.bundle.read_labels()}
        splits = {s["trial_id"]: s["role"] for s in self.bundle.read_splits()}
        context = {c["trial_id"]: c for c in self.bundle.read_context()}

        test_known = [
            a
            for a in assignments
            if a["planned_role"] == "known" and splits.get(a["trial_id"]) == "test"
        ]
        test_outsiders = [
            a
            for a in assignments
            if a["planned_role"] == "outsider" and splits.get(a["trial_id"]) == "outsider_test"
        ]
        if not test_known:
            raise ValueError("no sealed test-partition trials found")

        all_eval_ids = [a["trial_id"] for a in test_known + test_outsiders]
        feat_map = _extract_feature_map(
            all_eval_ids, obs_by_trial, cutoff_ms, view_name, options=extract_options
        )

        target_models = [model_name] if model_name else list(fit_report["models"].keys())
        per_model_results: dict[str, Any] = {}

        for name in target_models:
            self.bundle.ensure_permitted(f"model/{name}")
            with (self.bundle.model_dir / f"{name}.pkl").open("rb") as f:
                saved = pickle.load(f)
            est = saved["estimator"]
            gate = saved["gate"]

            def score_subset(
                rows: list[dict[str, Any]],
                *,
                est_obj: Any = est,
                gate_obj: Any = gate,
                m_name: str = name,
            ) -> list[dict[str, Any]]:
                if not rows:
                    return []
                tids = [r["trial_id"] for r in rows]
                batch = _to_scoring_batch(tids, feat_map, view_name=view_name, cutoff_ms=cutoff_ms)
                if isinstance(est_obj, CellPurityBaseline):
                    preds = est_obj.predict_stateful(batch)
                    margins = est_obj.score(batch)
                    out = []
                    for i, r in enumerate(rows):
                        st, pred_lbl, reason = preds[i]
                        if r["terminal_status"] != "completed":
                            st, pred_lbl, reason = "insufficient", None, r["terminal_status"]
                        out.append(
                            {
                                "trial_id": r["trial_id"],
                                "block_id": r["block_id"],
                                "true_label": labels.get(r["trial_id"], "OUTSIDER"),
                                "runner": context.get(r["trial_id"], {}).get("runner", "unknown"),
                                "state": st,
                                "pred_label": pred_lbl,
                                "reason": reason,
                                "raw_score": float(np.max(margins.scores[i])),
                            }
                        )
                    return out

                margins = est_obj.score(batch)
                tx = est_obj.preprocessor.transform(batch)
                decisions = gate_obj.decide(
                    batch, margins, tx, question=cfg["claim"], model_name=m_name
                )
                out = []
                for r, dec in zip(rows, decisions, strict=True):
                    st = dec["state"]
                    pred_lbl = dec["label"]
                    reason = dec["reason"]
                    if r["terminal_status"] != "completed":
                        st, pred_lbl, reason = "insufficient", None, r["terminal_status"]
                    out.append(
                        {
                            "trial_id": r["trial_id"],
                            "block_id": r["block_id"],
                            "true_label": labels.get(r["trial_id"], "OUTSIDER"),
                            "runner": context.get(r["trial_id"], {}).get("runner", "unknown"),
                            "state": st,
                            "pred_label": pred_lbl,
                            "reason": reason,
                            "raw_score": dec["raw_score"],
                        }
                    )
                return out

            known_scored = score_subset(test_known)
            outsider_scored = score_subset(test_outsiders)
            scorecard = compute_agent_scorecard(known_scored, outsider_scored, seed=cfg["seed"])
            per_model_results[name] = {
                "scorecard": scorecard,
                "known_predictions": known_scored,
                "outsider_predictions": outsider_scored,
            }

        eval_report = {
            "scope": "sealed_evaluation_research_only",
            "view": view_name,
            "cutoff_ms": cutoff_ms,
            "candidates": cfg["candidates"],
            "models": per_model_results,
        }
        self.bundle.write_report("evaluation.json", eval_report)
        self._last_eval = eval_report
        return eval_report

    def report(self, *, as_markdown: bool = False) -> dict[str, Any] | str:
        """Assembles the unified study report across manifest, plan, audit, fit, and evaluation."""
        manifest = self.bundle.read_manifest()
        summary: dict[str, Any] = {
            "manifest": manifest,
            "plan": self._load_if_present("plan.json", self._last_plan),
            "audit": self._load_if_present("audit.json", self._last_audit),
            "fit": self._load_if_present("fit.json", self._last_fit),
            "evaluation": self._load_if_present("evaluation.json", self._last_eval),
        }
        if not as_markdown:
            return summary

        lines = [
            f"# Halbrand Study Report (`{self.root.name}`)",
            f"- Scope: `{manifest['scope']}` | Seed: `{manifest['seed']}`",
            f"- Input Snapshot SHA-256: `{manifest['input_snapshot_sha256'][:16]}...`",
        ]
        if summary["plan"]:
            lines.append(
                f"- Coverage Status: `{summary['plan']['status']}` "
                f"(missing slots: `{summary['plan']['coverage']['missing_count']}`)"
            )
        if summary["audit"]:
            rec = summary["audit"]["recommendation"]
            lines.append(f"- Feasibility Recommendation: `{json.dumps(rec)}`")
        if summary["evaluation"]:
            for m_name, m_data in summary["evaluation"]["models"].items():
                k = m_data["scorecard"]["known"]
                o = m_data["scorecard"]["outsider"]
                lines.append(
                    f"- Model `{m_name}`: coverage={k['coverage']:.3f}, "
                    f"correct={k['correct']}/{k['assigned']}, "
                    f"selective_error={k['selective_error']}, "
                    f"outsiders_named={o['named_wrongly']}/{o['assigned']}"
                )
        return "\n".join(lines)

    def _load_if_present(
        self, filename: str, cached: dict[str, Any] | None
    ) -> dict[str, Any] | None:
        if cached is not None:
            return cached
        path = self.bundle.report_dir / filename
        if path.exists():
            return json.loads(path.read_text(encoding="utf-8"))
        return None


def compare_runs(run_a: str | Path, run_b: str | Path) -> dict[str, Any]:
    """Matched cross-run comparison on common eligible attempts (Blueprint p. 11)."""
    ba = RunBundle(run_a)
    bb = RunBundle(run_b)
    eval_a = ba.read_report("evaluation.json")
    eval_b = bb.read_report("evaluation.json")
    cfg_a = ba.read_study_config()
    cfg_b = bb.read_study_config()

    primary_a = next(iter(eval_a["models"]))
    primary_b = next(iter(eval_b["models"]))
    preds_a = {r["trial_id"]: r for r in eval_a["models"][primary_a]["known_predictions"]}
    preds_b = {r["trial_id"]: r for r in eval_b["models"][primary_b]["known_predictions"]}

    common_ids = sorted(set(preds_a) & set(preds_b))
    common_eligible = [
        tid
        for tid in common_ids
        if preds_a[tid]["state"] != "insufficient" and preds_b[tid]["state"] != "insufficient"
    ]
    a_correct_common = sum(
        1
        for tid in common_eligible
        if preds_a[tid]["state"] == "issued"
        and preds_a[tid]["pred_label"] == preds_a[tid]["true_label"]
    )
    b_correct_common = sum(
        1
        for tid in common_eligible
        if preds_b[tid]["state"] == "issued"
        and preds_b[tid]["pred_label"] == preds_b[tid]["true_label"]
    )
    disagreements = [
        tid
        for tid in common_eligible
        if (preds_a[tid]["state"], preds_a[tid]["pred_label"])
        != (preds_b[tid]["state"], preds_b[tid]["pred_label"])
    ]

    return {
        "run_a": str(run_a),
        "run_b": str(run_b),
        "model_a": primary_a,
        "model_b": primary_b,
        "changed_settings": {
            "view_changed": eval_a["view"] != eval_b["view"],
            "cutoff_changed": eval_a["cutoff_ms"] != eval_b["cutoff_ms"],
            "candidates_changed": cfg_a["candidates"] != cfg_b["candidates"],
            "view_a": eval_a["view"],
            "view_b": eval_b["view"],
            "cutoff_a": eval_a["cutoff_ms"],
            "cutoff_b": eval_b["cutoff_ms"],
        },
        "common_assigned_trials": len(common_ids),
        "common_eligible_trials": len(common_eligible),
        "run_a_correct_on_common_eligible": a_correct_common,
        "run_b_correct_on_common_eligible": b_correct_common,
        "disagreement_count": len(disagreements),
        "disagreement_trials": disagreements[:25],
    }
