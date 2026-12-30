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
from collections import defaultdict
from pathlib import Path
from typing import Any, Literal

from halbrand import _core
from halbrand._audit import (
    audit_answer,
    audit_settings,
    audit_trials,
    planned_trial,
    uses_vocabulary,
    view_shows,
    vocabulary_coverage,
)
from halbrand._bridge import check_trials, descriptor_for_view, extract_features
from halbrand._design import check_splits, check_tables, group_trials, plan_study
from halbrand.hollin.models import (
    EstimatorName,
    SealedTest,
    as_conditions,
    check_estimator,
    fit_models,
    recording_digests,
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


def _that_limit(step: str, problems: list[dict[str, Any]]) -> list[str]:
    """The design problems that the result of `step` depends on."""
    return [problem["text"] for problem in problems if step in problem["limits"]]


def _granularity(context: dict[str, dict[str, Any]], trial_id: str) -> str:
    return context.get(trial_id, {}).get("source_granularity") or "event_stream"


# The splits that training may look at, and the sealed one, for known agents and outsiders.
_DEVELOPMENT = {
    "known": {"fit", "selection", "calibration"},
    "outsider": {"outsider_dev", "outsider_calibration"},
}
_SEALED = {"known": {"test"}, "outsider": {"outsider_test"}}


def _in_splits(
    assignments: list[dict[str, Any]], roles: dict[str, str], wanted: dict[str, set[str]]
) -> list[dict[str, Any]]:
    return [a for a in assignments if roles.get(a["trial_id"]) in wanted[a["planned_role"]]]


class _StudyData:
    """Everything recorded about the trials of a study that were not withdrawn."""

    def __init__(self, bundle: RunBundle, group_by: list[str]) -> None:
        self.withdrawn = bundle.withdrawn_trials()
        self.planned = bundle.read_assignments()
        self.assignments = [a for a in self.planned if a["trial_id"] not in self.withdrawn]
        self.observations = _group_observations_by_trial(bundle.read_observations())
        self.labels = {lbl["trial_id"]: lbl["target"] for lbl in bundle.read_labels()}
        self.roles = _active_roles(bundle.read_splits())
        self.context = {c["trial_id"]: c for c in bundle.read_context()}
        self.groups = group_trials(self.assignments, self.context, group_by)

    def records(self, splits: dict[str, set[str]]) -> list[dict[str, Any]]:
        """The trials of some splits, as the models see them."""
        rows = _in_splits(self.assignments, self.roles, splits)
        digests = recording_digests(
            {a["trial_id"]: self.observations.get(a["trial_id"], []) for a in rows}
        )
        return [
            {
                "trial_id": a["trial_id"],
                "block_id": a["block_id"],
                "group_id": self.groups[a["trial_id"]],
                "role": self.roles[a["trial_id"]],
                "label": self.labels.get(a["trial_id"]),
                "terminal_status": a["terminal_status"],
                "dropped_events": a["dropped_events"] or 0,
                "context": as_conditions(self.context.get(a["trial_id"], {})),
                "recording_sha256": digests[a["trial_id"]],
            }
            for a in rows
        ]

    def trials(
        self, splits: dict[str, set[str]], view: str, cutoff: int, options: dict[str, Any]
    ) -> list[dict[str, Any]]:
        """The same trials with their features at a cutoff."""
        records = self.records(splits)
        ids = [r["trial_id"] for r in records]
        features = _extract_feature_map(ids, self.observations, cutoff, view, options, self.context)
        return [{"record": r, "view": features[r["trial_id"]]["view"]} for r in records]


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
        """Splits the trials by task and outsider agent, and says what the design cannot show.

        Trials that were added since the last plan join the part of their task. This is also the
        step that accepts changes to study.toml.
        """
        with self.bundle.accepting_study_toml():
            return self._plan()

    def _plan(self) -> dict[str, Any]:
        return plan_study(self.bundle)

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
        check_tables(self.bundle)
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
        """Says whether some rule could name the known agents of the development trials.

        The rule must complete `target` blocks, which means that it names every known trial in them
        correctly. It may name `budget` outsiders and give `max_known_errors` known trials a wrong
        name. The defaults are in the [audit] section of study.toml.

        Each view is solved twice: for models that read its numbers, and for models that read its
        exact key.
        """
        cfg = self.bundle.read_study_config()
        settings = audit_settings(
            cfg["audit"], target=target, budget=budget, max_known_errors=max_known_errors
        )
        plan_report = self._plan()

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
        development = {
            "known": ("fit", "selection"),
            "outsider": ("outsider_dev", "selection", "fit"),
        }
        known, outsiders = (
            [
                planned_trial(a, labels, context)
                for a in assignments
                if a["planned_role"] == role and splits.get(a["trial_id"]) in roles
            ]
            for role, roles in development.items()
        )
        dev_ids = [a["trial_id"] for a in known + outsiders]
        summary_only = [t for t in dev_ids if _granularity(context, t) == "summary_only"]
        options = cfg["extract"]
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
        views = []
        for view in cfg["views"]:
            for cutoff in cutoffs:
                if view in possible:
                    counted = vocabulary if uses_vocabulary(view) else None
                    shows = view_shows(maps[view, cutoff], counted)
                else:
                    reason = f"{len(summary_only)} trials are summary_only (no event order)"
                    shows = {"nothing": {"reason": reason}}
                views.append({"name": f"{view}@{cutoff}", "shows": shows})

        report = audit_trials(
            {
                "candidates": cfg["candidates"],
                "known": known,
                "outsiders": outsiders,
                "views": views,
                "primary": cfg["primary"],
                "cutoff_unit": _cutoff_unit(cfg),
                "seed": cfg["seed"],
                "warnings": [
                    *_that_limit("audit", plan_report["design_problems"]),
                    *self.bundle.check_trials(among=dev_ids),
                ],
            },
            settings,
        )
        used = [t for t in dev_ids if t not in withdrawn]
        self.bundle.write_report("audit.json", report, sources=used)
        return report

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
        plan = self._plan()
        view, cutoff = self._primary_view_cutoff()
        data = _StudyData(self.bundle, cfg["group_by"])
        ids = [a["trial_id"] for a in _in_splits(data.assignments, data.roles, _DEVELOPMENT)]
        options = cfg["extract"]
        if ids and uses_vocabulary(view):
            vocabulary_coverage((o for t in ids for o in data.observations.get(t, [])), options)
        fitted = fit_models(
            {
                "estimator": estimator,
                "challenger": challenger,
                "settings": {key: cfg[key] for key in _MODEL_SETTINGS},
                "view": view,
                "cutoff_ms": cutoff,
                "cutoff_unit": _cutoff_unit(cfg),
                "plan": plan,
                "allow_negative_control": allow_negative_control,
                "trials": data.trials(_DEVELOPMENT, view, cutoff, options),
            }
        )

        report: dict[str, Any] = fitted["report"]
        for name, model in fitted["models"].items():
            path = self.bundle.write_model(name, model)
            self.bundle.register_lineage(f"model/{name}", "model", fitted["made_from"])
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
        # Runs may have finished, or been lost, since the last plan.
        plan = check_splits(self.bundle)
        fit = _read_result(self.bundle, "fit")
        names = [n for n in fit["models"] if model_name in (None, n)]
        models = {
            name: {
                "file": self.bundle.read_model(name),
                "sha256": self._checksum(f"model/{name}.json"),
            }
            for name in names
        }

        data = _StudyData(self.bundle, cfg["group_by"])
        test = data.trials(_SEALED, fit["view"], int(fit["cutoff_ms"]), cfg["extract"])
        nodes = self.bundle.read_ledger()["graph"]["nodes"]
        sealed_test = SealedTest(
            {
                "fit": fit,
                "plan": plan["report"],
                "settings": {key: cfg[key] for key in _MODEL_SETTINGS},
                "models": models,
                "chosen": model_name,
                "claim": cfg["claim"],
                "vary": cfg["vary"],
                "trials": test,
                "withdrawn": [
                    {"block_id": a["block_id"], "outsider": a["planned_role"] == "outsider"}
                    for a in _in_splits(data.planned, data.roles, _SEALED)
                    if a["trial_id"] in data.withdrawn
                ],
                "development": data.records(_DEVELOPMENT),
                "made_from": sorted({t for n in names for t in nodes[f"model/{n}"]["parents"]}),
            }
        )
        self.bundle.write_report("plan.json", plan["report"], sources=plan["trials"])
        report = sealed_test.run(self.bundle.record_test_opening(names))
        sources = [f"model/{name}" for name in names] + [t["record"]["trial_id"] for t in test]
        self.bundle.write_report("evaluation.json", report, sources=sources)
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
        if summary["evaluation"] and (stale := _why_stale(self.bundle)):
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

        def warn(step: dict[str, Any]) -> None:
            new = (f"- Warning: {w}" for w in step.get("warnings", []))
            lines.extend(line for line in new if line not in lines)

        if summary["plan"]:
            lines.append(
                f"- Coverage Status: `{summary['plan']['status']}` "
                f"(missing slots: `{summary['plan']['coverage']['missing_count']}`)"
            )
            accuracy = summary["plan"]["context_shortcut_accuracy"]
            if accuracy is not None:
                chance = summary["plan"]["context_shortcut_chance"]
                lines.append(
                    f"- Recording setup alone: names the right agent in {accuracy:.0%} of trials "
                    f"(chance {chance:.0%})"
                )
            warn(summary["plan"])
        if summary["check"]:
            lines += [
                f"- Harness check, {' vs '.join(row['agents'])}: {row['finding']}"
                for row in summary["check"]["comparisons"]
            ]
        if summary["audit"]:
            lines.append(f"- Feasibility audit: {audit_answer(summary['audit'])}")
            warn(summary["audit"])
        if summary["fit"] and summary["fit"]["negative_control"]:
            lines.append(
                "- This is a negative control: agents share no runner, so a good score may come "
                "from the runner alone"
            )
        if summary["fit"]:
            warn(summary["fit"])
        if summary["evaluation"]:
            lines.append(
                f"- Test set opened: {summary['evaluation']['test_set']['times_opened']} time(s)"
            )
            warn(summary["evaluation"])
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


def _read_result(bundle: RunBundle, step: Literal["fit", "test"]) -> dict[str, Any]:
    """The report of an earlier step. Without a usable one, the error says which step to run."""
    name = {"fit": "fit.json", "test": "evaluation.json"}[step]
    if not bundle.has_report(name):
        raise ValueError(f"{bundle.root} has no report/{name} yet; run {step} first")
    if bundle.read_ledger()["graph"]["nodes"][f"report/{name}"]["revoked"]:
        raise ValueError(
            f"report/{name} of {bundle.root} was revoked, because a trial that it used was "
            f"withdrawn; run {step} again"
        )
    return bundle.read_report(name)


def _why_stale(bundle: RunBundle) -> str | None:
    """Why a study's evaluation no longer describes the study, if it does not."""
    trained = bundle.read_ledger()["graph"]["nodes"].get("report/fit.json")
    usable = trained is not None and not trained["revoked"]
    evaluation = bundle.read_report("evaluation.json")
    # Earlier versions stored no settings. Their evaluations are refused for that reason.
    group_by = evaluation.get("settings", {}).get("group_by", [])
    try:
        data = _StudyData(bundle, group_by)
    except ValueError as error:
        return f"report/evaluation.json cannot be checked against the study: {error}"
    stored = {
        "evaluation": evaluation,
        "fit": bundle.read_report("fit.json") if usable else None,
        "checksums": bundle.read_manifest()["artifact_checksums"],
        "development": data.records(_DEVELOPMENT),
        "test": data.records(_SEALED),
    }
    return _core.why_evaluation_is_stale(json.dumps(stored))


def _evaluation(run: str | Path) -> str:
    bundle = RunBundle(run)
    evaluation = _read_result(bundle, "test")
    if stale := _why_stale(bundle):
        raise ValueError(f"cannot compare {run}: {stale}")
    return json.dumps(evaluation)


def compare_runs(run_a: str | Path, run_b: str | Path) -> dict[str, Any]:
    """Compares the selected models of two tested runs on the trials that they share."""
    report, _ = compare_with_text(run_a, run_b)
    return report


def compare_with_text(run_a: str | Path, run_b: str | Path) -> tuple[dict[str, Any], str]:
    """The comparison as data and as text for a reader."""
    found = json.loads(
        _core.compare_runs_json(str(run_a), _evaluation(run_a), str(run_b), _evaluation(run_b))
    )
    return found["report"], found["text"]
