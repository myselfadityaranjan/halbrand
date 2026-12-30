"""A study of agents, with every step that can be taken with it."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any, Literal

from halbrand import _core
from halbrand.hollin.models import EstimatorName
from halbrand.storage import RunBundle

Step = Literal["import", "plan", "check", "audit", "fit", "test", "compare"]


class Study:
    """Researcher-facing handle for a Halbrand `.hb` study bundle."""

    def __init__(self, path: str | Path) -> None:
        self.bundle = RunBundle(path)
        self.root = self.bundle.root
        self._core = _core.Study(self.root)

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

    def plan(self) -> dict[str, Any]:
        """Splits the trials by task and outsider agent, and says what the design cannot show.

        Trials that were added since the last plan join the part of their task. This is also the
        step that accepts changes to study.toml.
        """
        return _report(self._core.plan())

    def check(self) -> dict[str, Any]:
        """Asks whether a comparison between the candidates could be about their harness.

        For every two agents in every two harnesses, a classifier learns from some tasks which run
        belongs to which agent, and is tested on other tasks in the same harness and in the other
        one. If it only works where it learned, what sets the agents apart depends on the harness.

        A study without splits is checked on all of its tasks. One that keeps tasks for a sealed
        test is checked on the others.
        """
        return _report(self._core.check())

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
        return _report(self._core.audit(target, budget, max_known_errors))

    def train(
        self,
        *,
        estimator: EstimatorName = "logistic",
        challenger: EstimatorName | None = "white_tree",
        allow_negative_control: bool = False,
    ) -> dict[str, Any]:
        """Trains, calibrates and selects models without looking at any test trial."""
        return _report(self._core.fit(estimator, challenger or None, allow_negative_control))

    def evaluate(self, *, model_name: EstimatorName | None = None) -> dict[str, Any]:
        """Scores the trained models on the sealed test trials."""
        return _report(self._core.test(model_name or None))

    def report(self, *, as_markdown: bool = False) -> dict[str, Any] | str:
        """Assembles the unified study report across manifest, plan, audit, fit, and evaluation."""
        if as_markdown:
            return self._core.report_markdown()
        return _report(self._core.report())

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
    return _report(_core.compare_studies(run_a, run_b))


def report_text(step: Step, report: dict[str, Any]) -> str:
    """The report of a step on one screen, as the command line prints it."""
    return _core.report_text(step, json.dumps(report))


def _report(text: str) -> dict[str, Any]:
    report: dict[str, Any] = json.loads(text)
    return report
