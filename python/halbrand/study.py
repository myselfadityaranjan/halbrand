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
from collections import Counter, defaultdict
from pathlib import Path
from typing import Any, Literal

from halbrand import _core
from halbrand._audit import (
    DevelopmentTable,
    recommend,
    uses_vocabulary,
    vocabulary_coverage,
    why_unusable,
)
from halbrand._bridge import (
    analyze_coverage,
    check_trials,
    descriptor_for_view,
    extract_features,
)
from halbrand._design import (
    check_factors,
    check_groups_are_not_split,
    check_labels_match_candidates,
    factor_warnings,
    group_trials,
    label_warnings,
    retention_warnings,
)
from halbrand._splits import outsider_warnings, split_by_task_and_outsider
from halbrand.hollin.models import (
    EstimatorName,
    SealedTest,
    as_conditions,
    check_estimator,
    fit_models,
    recording_digests,
    setup_shortcut,
)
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
    options: dict[str, Any],
    context: dict[str, dict[str, Any]],
) -> dict[str, dict[str, Any]]:
    """One view of every trial at one cutoff, keyed by trial."""
    maps = _extract_feature_maps(
        trial_ids, obs_by_trial, [cutoff_ms], [view_name], options, context
    )
    return maps[view_name, cutoff_ms]


def _extract_feature_maps(
    trial_ids: list[str],
    obs_by_trial: dict[str, list[dict[str, Any]]],
    cutoffs: list[int],
    view_names: list[str],
    options: dict[str, Any],
    context: dict[str, dict[str, Any]],
) -> dict[tuple[str, int], dict[str, dict[str, Any]]]:
    """Every view of every trial at every cutoff, keyed by view and cutoff, then by trial.

    Sends the events of each trial to the Rust core once.
    """
    by_source: dict[str, list[str]] = defaultdict(list)
    for tid in trial_ids:
        by_source[_granularity(context, tid)].append(tid)
    wanted = [(view, cutoff) for view in view_names for cutoff in cutoffs]
    maps: dict[tuple[str, int], dict[str, dict[str, Any]]] = {key: {} for key in wanted}
    for granularity, ids in by_source.items():
        tables = extract_features(
            [{"trial_id": tid, "observations": obs_by_trial.get(tid, [])} for tid in ids],
            view_names,
            cutoffs,
            options=options,
            source_granularity=granularity,
        )
        for key, table in zip(wanted, tables, strict=True):
            shared = {field: value for field, value in table.items() if field != "rows"}
            maps[key].update(
                (row["trial_id"], {"trial_id": row["trial_id"], "view": {**shared, **row}})
                for row in table["rows"]
            )
    return maps


# Changing any of these after training would score a model under settings it was not made for.
_MODEL_SETTINGS = (
    "candidates",
    "extract",
    "gate",
    "group_by",
    "outside_candidate_test",
    "primary",
    "seed",
)
_REPORTS = ("plan", "check", "audit", "fit", "evaluation")


def _cutoff_unit(cfg: dict[str, Any]) -> str:
    """What the cutoffs count. In step studies, report fields named `_ms` hold step numbers."""
    return "steps" if cfg["cutoffs_steps"] else "ms"


def _active_roles(splits: list[dict[str, Any]]) -> dict[str, str]:
    return {s["trial_id"]: s["role"] for s in splits if s["excluded_reason"] is None}


def _granularity(context: dict[str, dict[str, Any]], trial_id: str) -> str:
    return context.get(trial_id, {}).get("source_granularity") or "event_stream"


def _is_development(assignment: dict[str, Any], role: str | None, labels: dict[str, str]) -> bool:
    """Whether training may use a trial, to fit, choose or calibrate models."""
    if assignment["planned_role"] == "known":
        return role in ("fit", "selection", "calibration") and assignment["trial_id"] in labels
    return role in ("outsider_dev", "outsider_calibration")


class Study:
    """Researcher-facing handle for a Halbrand `.hb` study bundle."""

    def __init__(self, path: str | Path) -> None:
        self.bundle = RunBundle(path)
        self.root = self.bundle.root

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
        """Checks crossed-factor coverage and materializes splits by task and outsider agent.

        This is also the step that accepts changes to study.toml.
        """
        with self.bundle.accepting_study_toml():
            return self._plan()

    def _plan(self) -> dict[str, Any]:
        cfg = self.bundle.read_study_config()
        incomplete = self.bundle.check_trials()
        withdrawn = self.bundle.withdrawn_trials()
        assignments = [a for a in self.bundle.read_assignments() if a["trial_id"] not in withdrawn]
        context = {c["trial_id"]: c for c in self.bundle.read_context()}
        labels = {lbl["trial_id"]: lbl["target"] for lbl in self.bundle.read_labels()}

        check_labels_match_candidates(assignments, labels, cfg["candidates"])

        groups = group_trials(assignments, context, cfg["group_by"])
        split_settings = {"seed": cfg["seed"], "group_by": cfg["group_by"]}
        if not self.bundle.read_splits() and assignments:
            self.bundle.write_splits(
                split_by_task_and_outsider(
                    [(a, groups[a["trial_id"]]) for a in assignments], labels, seed=cfg["seed"]
                ),
                made_with=split_settings,
            )
        made_with = self.bundle.read_manifest()["splits_made_with"]
        if made_with not in (None, split_settings):
            raise ValueError(
                f"the splits were made with {made_with}, but study.toml now says "
                f"{split_settings}; make a new study to split the trials differently"
            )
        roles = _active_roles(self.bundle.read_splits())
        check_groups_are_not_split(assignments, roles, groups)

        # Never inspect sealed test partitions when auditing training/development coverage.
        dev = [
            a
            for a in assignments
            if a["planned_role"] == "known"
            and roles.get(a["trial_id"]) in ("fit", "selection")
            and a["trial_id"] in context
            and a["trial_id"] in labels
        ]
        slots = [
            {
                "block_id": a["block_id"],
                "candidate": labels[a["trial_id"]],
                "runner": context[a["trial_id"]]["runner"],
                "condition": context[a["trial_id"]].get("condition", "default"),
                "completed": a["terminal_status"] == "completed",
            }
            for a in dev
        ]
        coverage = analyze_coverage(
            slots,
            candidates=cfg["candidates"],
            runners=sorted({s["runner"] for s in slots}) or ["default"],
            conditions=sorted({s["condition"] for s in slots}) or ["default"],
        )

        # How well agents can be told apart from the recording setup alone, on unseen tasks.
        dev_labels = [labels[a["trial_id"]] for a in dev]
        shortcut = setup_shortcut(
            [context[a["trial_id"]] for a in dev],
            dev_labels,
            [groups[a["trial_id"]] for a in dev],
        )

        factors = check_factors(
            cfg["vary"],
            [
                {**context[a["trial_id"]], "candidate": labels[a["trial_id"]]}
                for a in dev
                if a["terminal_status"] == "completed"
            ],
        )
        outsiders = [a for a in assignments if a["planned_role"] == "outsider"]
        outsider_agents = {labels[a["trial_id"]] for a in outsiders if a["trial_id"] in labels}
        report = {
            "scope": "study_plan",
            "status": coverage["status"],
            "assigned_trials": len(assignments),
            "withdrawn_trials": len(withdrawn),
            "coverage": coverage,
            "context_shortcut_accuracy": shortcut,
            "context_shortcut_chance": max(Counter(dev_labels).values()) / len(dev_labels),
            "outsiders": {
                "trials": len(outsiders),
                "agents": len(outsider_agents),
                "excluded_trials": sum(a["trial_id"] not in roles for a in outsiders),
            },
            "factors": factors,
            "warnings": [
                *factor_warnings(factors),
                *outsider_warnings(
                    outsiders, labels, roles, expected=cfg["outside_candidate_test"]
                ),
                *incomplete,
                *label_warnings(self.bundle.read_labels()),
                *retention_warnings(self.bundle.read_manifest()),
                *self._seen_by_check(),
            ],
            "splits_materialized": True,
        }
        self.bundle.write_report("plan.json", report, sources=[a["trial_id"] for a in assignments])
        return report

    def _seen_by_check(self) -> list[str]:
        """A check before the split has already looked at the tasks that are now kept for a test."""
        if not self.bundle.read_manifest().get("checked_before_split"):
            return []
        return [
            "`check` ran before the tasks were split, so its answers already used the test tasks; "
            "for a test nobody has looked at, plan first and check afterwards"
        ]

    def check(self) -> dict[str, Any]:
        """Asks whether a comparison between the candidates could be about their harness.

        For every two agents in every two harnesses, a classifier learns from some tasks which run
        belongs to which agent, and is tested on other tasks in the same harness and in the other
        one. If it only works where it learned, what sets the agents apart depends on the harness.

        A study without splits is checked on all of its tasks. One that keeps tasks for a sealed
        test is checked on the others.
        """
        return self._check()[0]

    def _check(self) -> tuple[dict[str, Any], str]:
        """Does the work of `check`, and also returns its report as text."""
        cfg = self.bundle.read_study_config()
        self.bundle.check_trials()
        withdrawn = self.bundle.withdrawn_trials()
        labels = {lbl["trial_id"]: lbl["target"] for lbl in self.bundle.read_labels()}
        context = {c["trial_id"]: c for c in self.bundle.read_context()}
        trials = [
            a
            for a in self.bundle.read_assignments()
            if a["planned_role"] == "known"
            and a["trial_id"] not in withdrawn
            and a["trial_id"] in labels
            and a["trial_id"] in context
        ]
        check_labels_match_candidates(trials, labels, cfg["candidates"])
        groups = group_trials(trials, context, cfg["group_by"])
        splits = self.bundle.read_splits()
        roles = _active_roles(splits)
        used = [t for t in trials if not splits or roles.get(t["trial_id"]) in ("fit", "selection")]
        if not used:
            raise ValueError("no development trial has both a label and a context record")
        held_back = {groups[t["trial_id"]] for t in trials if t["trial_id"] in roles} - {
            groups[t["trial_id"]] for t in used
        }
        found, text = check_trials(
            {
                "agents": cfg["candidates"],
                "views": cfg["views"],
                "cutoffs": cfg["cutoffs_ms"] or cfg["cutoffs_steps"],
                "unit": _cutoff_unit(cfg),
                "extract": cfg["extract"],
                "seed": cfg["seed"],
                "tasks_held_back": len(held_back),
                "trials": self._recorded(used, labels, context, groups),
            }
        )
        report = {"scope": "development_tasks" if splits else "all_tasks", **found}
        if not splits:
            # The report can be replaced or withdrawn, but the tasks stay seen.
            manifest = self.bundle.read_manifest()
            self.bundle.write_manifest({**manifest, "checked_before_split": True})
        self.bundle.write_report("check.json", report, sources=[t["trial_id"] for t in used])
        return report, text

    def _recorded(
        self,
        trials: list[dict[str, Any]],
        labels: dict[str, str],
        context: dict[str, dict[str, Any]],
        groups: dict[str, str],
    ) -> list[dict[str, Any]]:
        """The trials with their events, in the form that the check reads."""
        observations = _group_observations_by_trial(self.bundle.read_observations())
        return [
            {
                "trial_id": (tid := t["trial_id"]),
                "agent": labels[tid],
                "harness": context[tid]["runner"],
                "harness_version": context[tid].get("harness_version"),
                "task": json.dumps([t["block_id"], context[tid].get("condition") or "default"]),
                "group": groups[tid],
                "completed": t["terminal_status"] == "completed" and not t["dropped_events"],
                "source_granularity": _granularity(context, tid),
                "observations": observations.get(tid, []),
            }
            for t in trials
        ]

    def audit(
        self,
        *,
        target: int | None = None,
        budget: int | None = None,
        max_known_errors: int | None = None,
    ) -> dict[str, Any]:
        """Finds the fewest outsiders any model must name to complete `target` blocks.

        The model may give at most `max_known_errors` known trials a wrong name.

        Uses development trials only. Each view is solved twice: for models that read the feature
        vector, and for models that read the exact key.
        """
        cfg = self.bundle.read_study_config()
        self.bundle.check_trials()
        if not self.bundle.read_splits():
            self._plan()

        # A withdrawn trial still leaves its block incomplete, so it stays in the table with
        # nothing but its place in the design.
        withdrawn = self.bundle.withdrawn_trials()
        assignments = [
            {**a, "terminal_status": "withdrawn"} if a["trial_id"] in withdrawn else a
            for a in self.bundle.read_assignments()
        ]
        obs_by_trial = _group_observations_by_trial(
            [o for o in self.bundle.read_observations() if o["trial_id"] not in withdrawn]
        )
        labels = {lbl["trial_id"]: lbl["target"] for lbl in self.bundle.read_labels()}
        splits = _active_roles(self.bundle.read_splits())
        context = {c["trial_id"]: c for c in self.bundle.read_context()}

        # Strictly use development splits (never touch the sealed test or calibration trials).
        table = DevelopmentTable(
            known=[
                a
                for a in assignments
                if a["planned_role"] == "known"
                and splits.get(a["trial_id"]) in ("fit", "selection")
            ],
            outsiders=[
                a
                for a in assignments
                if a["planned_role"] == "outsider"
                and splits.get(a["trial_id"]) in ("outsider_dev", "selection", "fit")
            ],
            labels=labels,
            context=context,
            candidates=cfg["candidates"],
        )
        dev_ids = [a["trial_id"] for a in table.known + table.outsiders]
        summary_only = [t for t in dev_ids if _granularity(context, t) == "summary_only"]
        options = cfg["extract"]
        audit_cfg = cfg["audit"]
        request = {
            "target": audit_cfg["min_complete_blocks"] if target is None else target,
            "budget": audit_cfg["max_outside_names"] if budget is None else budget,
            "max_known_errors": (
                audit_cfg["max_known_errors"] if max_known_errors is None else max_known_errors
            ),
        }

        vocabulary = None
        if any(uses_vocabulary(view) for view in cfg["views"]):
            vocabulary = vocabulary_coverage(
                (o for tid in dev_ids for o in obs_by_trial.get(tid, [])), options
            )

        cutoffs = cfg["cutoffs_ms"] or cfg["cutoffs_steps"]
        needs_order = {
            view: descriptor_for_view(view, options)["requires_adjacency"] for view in cfg["views"]
        }
        possible = [v for v in cfg["views"] if not (needs_order[v] and summary_only)]
        maps = _extract_feature_maps(dev_ids, obs_by_trial, cutoffs, possible, options, context)
        views: dict[str, Any] = {}
        for view_name in cfg["views"]:
            for cutoff in cutoffs:
                if view_name not in possible:
                    views[f"{view_name}@{cutoff}"] = {
                        "status": "unsupported",
                        "reason": f"{len(summary_only)} trials are summary_only (no event order)",
                    }
                    continue
                result = table.assess(
                    maps[view_name, cutoff],
                    target=request["target"],
                    max_known_errors=request["max_known_errors"],
                    width_cap=audit_cfg["solver_width_cap"],
                    time_limit_s=audit_cfg["solver_time_limit_s"],
                )
                if uses_vocabulary(view_name):
                    result["evidence"]["vocabulary"] = vocabulary
                views[f"{view_name}@{cutoff}"] = result

        report = {
            "scope": "development_table_only",
            "primary": cfg["primary"],
            "cutoff_unit": _cutoff_unit(cfg),
            "dev_known_trials": len(table.known),
            "dev_outsider_trials": len(table.outsiders),
            "request": request,
            "views": views,
            "recommendation": recommend(views, **request, has_outsiders=bool(table.outsiders)),
            "warnings": self.bundle.check_trials(among=dev_ids),
        }
        used = [t for t in dev_ids if t not in withdrawn]
        self.bundle.write_report("audit.json", report, sources=used)
        return report

    def _trials(
        self,
        rows: list[dict[str, Any]],
        roles: dict[str, str],
        groups: dict[str, str],
        observations: dict[str, list[dict[str, Any]]],
        labels: dict[str, str],
        context: dict[str, dict[str, Any]],
    ) -> list[dict[str, Any]]:
        """Everything recorded about each trial, as the models see it."""
        digests = recording_digests(
            {a["trial_id"]: observations.get(a["trial_id"], []) for a in rows}
        )
        return [
            {
                "trial_id": a["trial_id"],
                "block_id": a["block_id"],
                "group_id": groups[a["trial_id"]],
                "role": roles[a["trial_id"]],
                "label": labels.get(a["trial_id"]),
                "terminal_status": a["terminal_status"],
                "dropped_events": a["dropped_events"] or 0,
                "context": as_conditions(context.get(a["trial_id"], {})),
                "recording_sha256": digests[a["trial_id"]],
            }
            for a in rows
        ]

    def train(
        self,
        *,
        estimator: EstimatorName = "logistic",
        challenger: EstimatorName | None = "white_tree",
        allow_negative_control: bool = False,
    ) -> dict[str, Any]:
        """Trains, calibrates and selects models without looking at any test trial."""
        check_estimator(estimator)
        if challenger:
            check_estimator(challenger)
        cfg = self.bundle.read_study_config()
        plan_report = self._plan()
        # Missing trials weaken a study. Agents that share no runner make it unanswerable.
        confounded = plan_report["status"] == "confounded_no_overlap"
        if confounded and not allow_negative_control:
            raise ValueError(
                "refusing unqualified attribution training: some agents share no runner with the "
                "others, so a model could learn the runner instead. Collect the missing trials, or "
                "pass allow_negative_control=True to train a model labelled as a negative control"
            )

        view, cutoff = self._primary_view_cutoff()
        withdrawn = self.bundle.withdrawn_trials()
        assignments = [a for a in self.bundle.read_assignments() if a["trial_id"] not in withdrawn]
        observations = _group_observations_by_trial(self.bundle.read_observations())
        labels = {lbl["trial_id"]: lbl["target"] for lbl in self.bundle.read_labels()}
        roles = _active_roles(self.bundle.read_splits())
        context = {c["trial_id"]: c for c in self.bundle.read_context()}

        rows = [a for a in assignments if _is_development(a, roles.get(a["trial_id"]), labels)]
        ids = [a["trial_id"] for a in rows]
        options = cfg["extract"]
        if rows and uses_vocabulary(view):
            vocabulary_coverage((o for t in ids for o in observations.get(t, [])), options)
        features = _extract_feature_map(ids, observations, cutoff, view, options, context)
        groups = group_trials(assignments, context, cfg["group_by"])
        records = self._trials(rows, roles, groups, observations, labels, context)
        report, models = fit_models(
            {
                "estimator": estimator,
                "challenger": challenger,
                "settings": {key: cfg[key] for key in _MODEL_SETTINGS},
                "view": view,
                "cutoff_ms": cutoff,
                "cutoff_unit": _cutoff_unit(cfg),
                "negative_control": confounded,
                "missing_trials": plan_report["coverage"]["missing_count"],
                "trials": [{"record": r, "view": features[r["trial_id"]]["view"]} for r in records],
            }
        )

        made_from = [
            a["trial_id"]
            for a in rows
            if roles[a["trial_id"]] in ("fit", "calibration", "outsider_calibration")
            and why_unusable(a, features[a["trial_id"]]["view"]) is None
        ]
        for name, model in models.items():
            path = self.bundle.write_model(name, model)
            self.bundle.register_lineage(f"model/{name}", "model", made_from)
            report["models"][name]["sha256"] = self._checksum(path)
        self.bundle.write_report("fit.json", report, sources=ids)
        return report

    def _checksum(self, path: str) -> str:
        sha256: str = self.bundle.read_manifest()["artifact_checksums"][path]
        return sha256

    def evaluate(self, *, model_name: EstimatorName | None = None) -> dict[str, Any]:
        """Scores the trained models on the sealed test trials."""
        if model_name:
            check_estimator(model_name)
        cfg = self.bundle.read_study_config()
        self.bundle.check_trials()
        fit = self.bundle.read_report("fit.json")
        names = [n for n in fit["models"] if model_name in (None, n)]
        models = {
            name: {
                "file": self.bundle.read_model(name),
                "sha256": self._checksum(f"model/{name}.json"),
            }
            for name in names
        }

        withdrawn = self.bundle.withdrawn_trials()
        planned = self.bundle.read_assignments()
        assignments = [a for a in planned if a["trial_id"] not in withdrawn]
        observations = _group_observations_by_trial(self.bundle.read_observations())
        labels = {lbl["trial_id"]: lbl["target"] for lbl in self.bundle.read_labels()}
        roles = _active_roles(self.bundle.read_splits())
        context = {c["trial_id"]: c for c in self.bundle.read_context()}
        groups = group_trials(assignments, context, cfg["group_by"])

        sealed = {"known": "test", "outsider": "outsider_test"}
        test = [a for a in planned if roles.get(a["trial_id"]) == sealed[a["planned_role"]]]
        rows = [a for a in test if a["trial_id"] not in withdrawn]
        ids = [a["trial_id"] for a in rows]
        development = [
            a for a in assignments if _is_development(a, roles.get(a["trial_id"]), labels)
        ]
        features = _extract_feature_map(
            ids, observations, int(fit["cutoff_ms"]), fit["view"], cfg["extract"], context
        )
        records = self._trials(rows, roles, groups, observations, labels, context)
        nodes = self.bundle.read_ledger()["graph"]["nodes"]
        sealed_test = SealedTest(
            {
                "fit": fit,
                "settings": {key: cfg[key] for key in _MODEL_SETTINGS},
                "models": models,
                "chosen": model_name,
                "claim": cfg["claim"],
                "trials": [{"record": r, "view": features[r["trial_id"]]["view"]} for r in records],
                "withdrawn": [
                    {"block_id": a["block_id"], "outsider": a["planned_role"] == "outsider"}
                    for a in test
                    if a["trial_id"] in withdrawn
                ],
                "development": self._trials(
                    development, roles, groups, observations, labels, context
                ),
                "made_from": sorted({t for n in names for t in nodes[f"model/{n}"]["parents"]}),
            }
        )
        # Splits can be replaced after planning, so they are checked again.
        check_groups_are_not_split(assignments, roles, groups)
        report = sealed_test.run(self.bundle.record_test_opening(names))
        self.bundle.write_report(
            "evaluation.json", report, sources=[f"model/{name}" for name in names] + ids
        )
        return report

    def report(self, *, as_markdown: bool = False) -> dict[str, Any] | str:
        """Assembles the unified study report across manifest, plan, audit, fit, and evaluation."""
        manifest = self.bundle.read_manifest()
        nodes = self.bundle.read_ledger()["graph"]["nodes"]
        written = [step for step in _REPORTS if self.bundle.has_report(f"{step}.json")]
        withheld = [s for s in written if nodes[f"report/{s}.json"]["revoked"]]
        summary: dict[str, Any] = {
            "manifest": manifest,
            **dict.fromkeys(_REPORTS),
            **{s: self.bundle.read_report(f"{s}.json") for s in written if s not in withheld},
            "withheld": [
                f"report/{s}.json was made from withdrawn records; run that step again"
                for s in withheld
            ],
        }
        if summary["evaluation"]:
            stale = _core.why_evaluation_is_stale(
                json.dumps(summary["fit"]), json.dumps(summary["evaluation"])
            )
            if stale:
                summary["evaluation"] = None
                summary["withheld"].append(stale)
        if not as_markdown:
            return summary

        lines = [
            f"# Halbrand Study Report (`{self.root.name}`)",
            f"- Scope: `{manifest['scope']}` | Seed: `{manifest['seed']}`",
            f"- Input Snapshot SHA-256: `{manifest['input_snapshot_sha256'][:16]}...`",
        ]
        lines += [f"- Withheld: {w}" for w in summary["withheld"]]
        if summary["plan"]:
            lines.append(
                f"- Coverage Status: `{summary['plan']['status']}` "
                f"(missing slots: `{summary['plan']['coverage']['missing_count']}`)"
            )
            lines += [f"- Warning: {w}" for w in summary["plan"]["warnings"]]
        if summary["check"]:
            lines += [
                f"- Harness check, {' vs '.join(row['agents'])}: {row['finding']}"
                for row in summary["check"]["comparisons"]
            ]
        if summary["audit"]:
            rec = summary["audit"]["recommendation"]
            lines.append(f"- Feasibility Recommendation: `{json.dumps(rec)}`")
            found = [f"- Warning: {w}" for w in summary["audit"].get("warnings", [])]
            lines += [line for line in found if line not in lines]
        if summary["fit"] and summary["fit"]["negative_control"]:
            lines.append(
                "- This is a negative control: agents share no runner, so a good score may come "
                "from the runner alone"
            )
        if summary["fit"]:
            lines += [f"- Warning: {w}" for w in summary["fit"]["warnings"]]
        if summary["evaluation"]:
            lines.append(
                f"- Test set opened: {summary['evaluation']['test_set']['times_opened']} time(s)"
            )
            lines += [f"- Warning: {w}" for w in summary["evaluation"]["warnings"]]
            lines.append(f"- Claim tested: `{summary['evaluation']['claim']}`")
            lines += _core.evaluation_markdown(json.dumps(summary["evaluation"]))
        return "\n".join(lines)

    def withdraw(self, record_id: str, reason: str) -> dict[str, Any]:
        """Stops any use of a trial or participant, and of models and reports made from it.

        Later steps leave the withdrawn trials out, so training again gives a usable model. The
        data stays on disk until `delete_withdrawn` is called.
        """
        return self.bundle.revoke_record(record_id, reason)

    def delete_withdrawn(self) -> dict[str, Any]:
        """Permanently deletes withdrawn trials' data and everything made from it."""
        return self.bundle.delete_withdrawn()


def compare_runs(run_a: str | Path, run_b: str | Path) -> dict[str, Any]:
    """Compares the selected models of two tested runs on the trials that they share."""
    report, _ = compare_with_text(run_a, run_b)
    return report


def compare_with_text(run_a: str | Path, run_b: str | Path) -> tuple[dict[str, Any], str]:
    """The comparison as data and as text for a reader."""
    a, b = (json.dumps(RunBundle(run).read_report("evaluation.json")) for run in (run_a, run_b))
    found = json.loads(_core.compare_runs_json(str(run_a), a, str(run_b), b))
    return found["report"], found["text"]
