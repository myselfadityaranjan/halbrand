"""A study of agents, with every step that can be taken with it."""

from __future__ import annotations

import json
from collections.abc import Iterable, Mapping, Sequence
from pathlib import Path
from typing import Any, Literal, overload

from halbrand import _core
from halbrand.adapters.folder import CUTOFFS, LAYOUT, import_traces
from halbrand.reports import (
    AuditReport,
    CheckReport,
    ComparisonReport,
    Deletion,
    EstimatorName,
    EvaluationReport,
    FitReport,
    PlanReport,
    StudyReport,
    Withdrawal,
)
from halbrand.storage import RunBundle

Step = Literal["import", "plan", "check", "audit", "fit", "test", "compare"]


class Study:
    """The recorded runs of some agents on shared tasks, in a `.hb` folder.

    Each step stores its report in the folder and returns it. Ctrl-C stops a step, and the study
    then stays as it was.

    >>> import halbrand as hb
    >>> study = hb.Study.synthetic("demo.hb")
    >>> study.plan()["status"]
    'crossed'
    >>> study.audit()["recommendation"]["status"]
    'no_listed_view_passes'
    >>> study.train()["selected_model"]
    'logistic'
    >>> study.evaluate()["test_set"]["times_opened"]
    1
    >>> print(study.report(as_markdown=True))  # doctest: +ELLIPSIS
    # Halbrand Study Report (`demo.hb`)
    ...
    """

    def __init__(self, path: str | Path) -> None:
        """The study in a folder. Nothing is read before the first step."""
        self.bundle = RunBundle(path)
        self.root = self.bundle.root
        self._core = _core.Study(self.root)

    def __repr__(self) -> str:
        return f"Study({str(self.root)!r})"

    @classmethod
    def from_traces(
        cls,
        folder: str | Path,
        out_dir: str | Path,
        *,
        layout: str = LAYOUT,
        outsiders: Iterable[str] = (),
        cutoffs: Sequence[int] = CUTOFFS,
        tools: str | Path | None = None,
    ) -> Study:
        """Creates a study from a folder of agent traces, as `import_traces` describes."""
        import_traces(
            folder, out_dir, layout=layout, outsiders=outsiders, cutoffs=cutoffs, tools=tools
        )
        return cls(out_dir)

    @classmethod
    def from_toml(
        cls,
        toml_path: str | Path,
        out_dir: str | Path,
        *,
        study_revision: str = "rev-01",
        owner: str = "local-researcher",
    ) -> Study:
        """Creates a study without any runs from a study.toml. `bundle` can then add them."""
        toml_text = Path(toml_path).read_text(encoding="utf-8")
        RunBundle.init(out_dir, toml_text, study_revision=study_revision, owner=owner)
        return cls(out_dir)

    @classmethod
    def synthetic(
        cls,
        out_dir: str | Path,
        *,
        preset: Literal["harness", "companion", "nine_agents"] = "companion",
        seed: int | None = None,
    ) -> Study:
        """Writes a made-up study whose answers are known into a new or empty folder.

        "harness" has coding agents in two harnesses, for `check`. "companion" and "nine_agents"
        have what a sealed test needs. Another `seed` gives another study, but nothing in
        "companion" is random, so it takes none.
        """
        _core.write_demo(out_dir, preset, seed)
        return cls(out_dir)

    def plan(self) -> PlanReport:
        """Splits the trials by task and outsider agent, and says what the design cannot show.

        Trials that were added since the last plan join the part of their task. This is also the
        step that accepts changes to study.toml.
        """
        report: PlanReport = json.loads(self._core.plan())
        return report

    def check(self) -> CheckReport:
        """Asks whether a comparison between the candidates could be about their harness.

        For every two agents in every two harnesses, a classifier learns from some tasks which run
        belongs to which agent, and is tested on other tasks in the same harness and in the other
        one. If it only works where it learned, what sets the agents apart depends on the harness.

        A study without splits is checked on all of its tasks. One that keeps tasks for a sealed
        test is checked on the others.
        """
        report: CheckReport = json.loads(self._core.check())
        return report

    def audit(
        self,
        *,
        target: int | None = None,
        budget: int | None = None,
        max_known_errors: int | None = None,
    ) -> AuditReport:
        """Says whether some rule could name the known agents of the development trials.

        The rule must complete `target` blocks, which means that it names every known trial in them
        correctly. It may name `budget` outsiders and give `max_known_errors` known trials a wrong
        name. The defaults are in the [audit] section of study.toml.

        Each view is solved twice: for models that read its numbers, and for models that read its
        exact key. A study without splits is planned first.
        """
        report: AuditReport = json.loads(self._core.audit(target, budget, max_known_errors))
        return report

    def train(
        self,
        *,
        estimator: EstimatorName = "logistic",
        challenger: EstimatorName | None = "white_tree",
        allow_negative_control: bool = False,
    ) -> FitReport:
        """Trains, calibrates and selects models without looking at any test trial.

        The study is planned first. `allow_negative_control` trains even if the design cannot tell
        agents from harnesses, and the results then say so.
        """
        text = self._core.fit(estimator, challenger, allow_negative_control)
        report: FitReport = json.loads(text)
        return report

    def evaluate(self, *, model_name: EstimatorName | None = None) -> EvaluationReport:
        """Scores the trained models, or one of them, on the sealed test trials.

        The study counts how often this was done, because every look makes the result weaker.
        """
        report: EvaluationReport = json.loads(self._core.test(model_name))
        return report

    def train_plugin(
        self,
        plugin: Any,
        *,
        views: Sequence[str] | None = None,
        cutoff: int | None = None,
        ood_method: Literal[
            "class_mahalanobis", "knn", "energy", "conformal"
        ] = "class_mahalanobis",
        max_outsider_naming_rate: float | None = None,
        seed: int = 0,
    ) -> dict[str, Any]:
        """Trains and calibrates a safe non-pickle Python ML plug-in without touching test trials.

        Requires optional ML dependencies (`pip install "halbrand[ml]"`).
        """
        from halbrand.plugins import train_study_plugin

        return train_study_plugin(
            self,
            plugin,
            views=views,
            cutoff=cutoff,
            ood_method=ood_method,
            max_outsider_naming_rate=max_outsider_naming_rate,
            seed=seed,
        )

    def evaluate_plugin(self, plugin_name: str) -> dict[str, Any]:
        """Scores a trained Python plug-in on sealed test trials with lineage checks."""
        from halbrand.plugins import evaluate_study_plugin

        return evaluate_study_plugin(self, plugin_name)

    @overload
    def report(self, *, as_markdown: Literal[False] = False) -> StudyReport: ...
    @overload
    def report(self, *, as_markdown: Literal[True]) -> str: ...
    @overload
    def report(self, *, as_markdown: bool) -> StudyReport | str: ...
    def report(self, *, as_markdown: bool = False) -> StudyReport | str:
        """Puts the results of all steps together, as data or as a text for readers."""
        if as_markdown:
            return self._core.report_markdown()
        report: StudyReport = json.loads(self._core.report())
        return report

    def withdraw(self, record_id: str, reason: str) -> Withdrawal:
        """Stops any use of a trial or participant, and of models and reports made from it.

        Later steps leave the withdrawn trials out, so training again gives a usable model. The
        data stays on disk until `delete_withdrawn` is called. A damaged table does not stop this;
        `not_searched` in the result names it.
        """
        return self.bundle.revoke_record(record_id, reason)

    def delete_withdrawn(self) -> Deletion:
        """Permanently deletes withdrawn trials' data and everything made from it.

        `kept` in the result says what the study still holds about these trials.
        """
        return self.bundle.delete_withdrawn()


def compare_runs(run_a: str | Path, run_b: str | Path) -> ComparisonReport:
    """Compares the selected models of two tested runs on the trials that they share.

    >>> import halbrand as hb
    >>> for folder, model in [("a.hb", "logistic"), ("b.hb", "majority")]:
    ...     study = hb.Study.synthetic(folder)
    ...     trained = study.train(estimator=model, challenger=None)
    ...     tested = study.evaluate()
    >>> report = hb.compare_runs("a.hb", "b.hb")
    >>> report["model_a"], report["model_b"], report["compared_trials"]
    ('logistic', 'majority', 80)
    """
    report: ComparisonReport = json.loads(_core.compare_studies(run_a, run_b))
    return report


def report_text(step: Step, report: Mapping[str, object]) -> str:
    """The report of a step on one screen, as the command line prints it.

    >>> import halbrand as hb
    >>> study = hb.Study.from_traces("traces", "study.hb")
    >>> print(hb.report_text("check", study.check()))  # doctest: +ELLIPSIS
    Could the harness explain the differences between these agents?
    <BLANKLINE>
    YES. What sets these agents apart in one harness does not fully carry over to the other.
    ...
    """
    return _core.report_text(step, json.dumps(report))
