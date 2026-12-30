"""Studies in their `.hb` folders. All work is done in Rust, by the crate `halbrand-bundle`.

`docs/data-contract.md` describes every file, table and column.
"""

from __future__ import annotations

import json
from collections.abc import Iterable, Iterator, Mapping
from contextlib import contextmanager
from pathlib import Path
from typing import Any

from halbrand import _core
from halbrand.errors import HalbrandError, UnreadableStudyError
from halbrand.reports import Deletion, TestUse, Withdrawal

# One row of a table: the values by the name of their column.
Record = Mapping[str, Any]


def _json(value: Any) -> str:
    return json.dumps(value, indent=2, sort_keys=True) + "\n"


def _plain_json(name: str, value: Any) -> str:
    try:
        return json.dumps(value, allow_nan=False)
    except ValueError as error:
        problem = "must hold plain JSON values: no NaN, no infinity and nothing that holds itself"
        raise HalbrandError(f"{name} {problem}") from error


def _object(name: str, text: str) -> dict[str, Any]:
    value = json.loads(text)
    if not isinstance(value, dict):
        raise UnreadableStudyError(f"{name} does not hold a JSON object")
    return value


class RunBundle:
    """Reads and writes a `.hb` study directory.

    Every file is recorded with its checksum in `manifest.json` and checked when it is read. That
    catches accidents and stale files. It does not stop someone who also edits the manifest.

    A method that writes does all of its work or none of it, even if the program stops halfway.
    Programs that write at the same time wait for each other. If another program keeps an old file
    from being replaced, the change is stored, and an `OSError` names the file.

    >>> import halbrand as hb
    >>> bundle = hb.Study.synthetic("demo.hb").bundle
    >>> labels = bundle.read_labels()
    >>> labels[0]["trial_id"], labels[0]["target"]
    ('fit-00000/A/X', 'A')
    >>> bundle.write_labels(labels)
    440
    """

    def __init__(self, path: str | Path) -> None:
        self.root = Path(path)
        self._core = _core.Bundle(self.root)

    @property
    def manifest_path(self) -> Path:
        return self.root / "manifest.json"

    @property
    def study_toml_path(self) -> Path:
        return self.root / "study.toml"

    @property
    def assignments_path(self) -> Path:
        return self.root / "assignments.parquet"

    @property
    def observations_path(self) -> Path:
        return self.root / "observations.parquet"

    @property
    def context_path(self) -> Path:
        return self.root / "context.parquet"

    @property
    def labels_path(self) -> Path:
        return self.root / "labels.parquet"

    @property
    def splits_path(self) -> Path:
        return self.root / "splits.parquet"

    @property
    def outcomes_path(self) -> Path:
        return self.root / "outcomes.parquet"

    @property
    def ledger_path(self) -> Path:
        return self.root / "withdrawal_ledger.json"

    @property
    def model_dir(self) -> Path:
        return self.root / "model"

    @property
    def report_dir(self) -> Path:
        return self.root / "report"

    @staticmethod
    def check_is_free(path: Path) -> None:
        """Refuses a place that holds anything, so that a new study never replaces a file."""
        _core.Bundle.check_is_free(path)

    @classmethod
    def init(
        cls,
        path: str | Path,
        study_toml_text: str,
        *,
        study_revision: str = "rev-01",
        owner: str = "local-researcher",
        scope: str = "research_only",
    ) -> RunBundle:
        """Creates a study without any records, after checking its `study.toml`."""
        _core.Bundle.create(Path(path), study_toml_text, study_revision, owner, scope)
        return cls(path)

    def read_study_config(self) -> dict[str, Any]:
        """The settings in study.toml, if the last plan accepted the file as it is now."""
        return _object("study.toml", self._core.study_json())

    @contextmanager
    def accepting_study_toml(self) -> Iterator[None]:
        """Accepts the current study.toml for later steps, unless the work inside fails."""
        accepted = self._core.accept_study()
        try:
            yield
        except BaseException:
            self._core.take_back(accepted)
            raise

    def read_manifest(self) -> dict[str, Any]:
        return _object("manifest.json", self._core.manifest_json())

    def write_manifest(self, manifest: Record) -> None:
        """Stores a manifest that was read before and then changed.

        Fails if the study was changed in the meantime, if looks at the test set are missing, or if
        `artifact_checksums` is not the stored one.
        """
        self._core.write_manifest_json(_plain_json("manifest", manifest))

    def read_ledger(self) -> dict[str, Any]:
        return _object("withdrawal_ledger.json", self._core.ledger_json())

    def write_ledger(self, ledger: Record) -> None:
        """Stores a ledger that was read before and then got more entries.

        Fails if a stored entry is missing or different. To replace an entry, call
        `register_lineage`. Withdrawals cannot be undone.
        """
        self._core.write_ledger_json(_plain_json("ledger", ledger))

    def register_lineage(
        self, artifact_id: str, kind: str, parents: Iterable[str] | None = None
    ) -> None:
        """Records what an artifact was made from, replacing any earlier record of it."""
        self._core.register(artifact_id, kind, set(parents or ()))

    def revoke_record(self, record_id: str, reason: str) -> Withdrawal:
        """Withdraws a trial or participant, along with everything made from it."""
        impact: Withdrawal = json.loads(self._core.revoke_json(record_id, reason))
        return impact

    def ensure_permitted(self, record_or_artifact_id: str) -> bool:
        self._core.ensure_permitted(record_or_artifact_id)
        return True

    def withdrawn_trials(self) -> set[str]:
        """Trials that were withdrawn themselves or belong to a withdrawn participant."""
        return self._core.withdrawn_trials()

    def delete_withdrawn(self) -> Deletion:
        """Deletes withdrawn trials' data, and the models and reports made from them.

        The assignment and split tables keep a row for each trial, so that its block still counts
        as incomplete, and the ledger keeps every withdrawn ID, so that nobody adds the data again.
        Nothing says any more whose trial it was, unless only one person withdrew. `kept` in the
        result says the same for this study. This cannot be undone.

        Fails if a file cannot be deleted or replaced, for example because another program uses it.
        Data can still be on the disk then. Close that program and call this again.
        """
        trials, artifacts, kept = self._core.delete_withdrawn()
        return {"trials": trials, "artifacts": artifacts, "kept": kept}

    def write_model(self, name: str, payload: Record, *, sources: Iterable[str]) -> str:
        """Stores a model as JSON with the trials it was made from.

        If one of these trials is withdrawn later, nobody can read the model any more. Returns the
        path of the file inside the bundle.
        """
        return self._core.write_model(name, _json(payload), set(sources))

    def read_model(self, name: str) -> dict[str, Any]:
        return _object(f"model/{name}.json", self._core.read_model(name))

    def record_test_opening(self, model_names: Iterable[str]) -> TestUse:
        """Logs one look at the test set, and compares it with the looks before."""
        times, others, left_out, added = self._core.record_test_opening(set(model_names))
        return {
            "times_opened": times,
            "other_models_tested_before": others,
            "left_out": left_out,
            "added": added,
        }

    def check_trials(self, among: Iterable[str] | None = None) -> list[str]:
        """Compares the tables with each other.

        Fails if one has rows of trials that nobody assigned. Returns a warning for each way in
        which the events of completed trials look incomplete, for all trials or those in `among`.
        """
        return self._core.check_trials(None if among is None else set(among))

    def write_assignments(self, records: Iterable[Record]) -> int:
        """Stores one row per planned trial, and returns how many there were."""
        return self._core.write_assignments(records)

    def read_assignments(self) -> list[dict[str, Any]]:
        return self._core.read_assignments()

    def write_observations(self, records: Iterable[Record]) -> int:
        """Stores one row per event, and returns how many there were."""
        return self._core.write_observations(records)

    def read_observations(self) -> list[dict[str, Any]]:
        return self._core.read_observations()

    def write_context(self, records: Iterable[Record]) -> int:
        """Stores the conditions of each trial, and returns how many rows there were.

        A row can have fields of its own, with a short text, a number or true/false each.
        """
        return self._core.write_context(records)

    def read_context(self) -> list[dict[str, Any]]:
        return self._core.read_context()

    def write_labels(
        self,
        records: Iterable[Record],
        *,
        allow_inferred: bool = False,
        allow_self_declared: bool = False,
    ) -> int:
        """Stores which agent made each trial, and returns how many rows there were.

        Labels nobody verified need an explicit opt-in.
        """
        return self._core.write_labels(records, allow_inferred, allow_self_declared)

    def read_labels(self) -> list[dict[str, Any]]:
        return self._core.read_labels()

    def write_splits(
        self, records: Iterable[Record], *, made_with: dict[str, Any] | None = None
    ) -> int:
        """Stores the splits, and returns how many rows there were.

        `made_with` holds the settings that produced them, if any did.
        """
        made_with_json = None if made_with is None else _plain_json("made_with", made_with)
        return self._core.write_splits(records, made_with_json)

    def read_splits(self) -> list[dict[str, Any]]:
        return self._core.read_splits()

    def write_outcomes(self, records: Iterable[Record]) -> int:
        """Stores what each trial achieved and cost, and returns how many rows there were."""
        return self._core.write_outcomes(records)

    def read_outcomes(self) -> list[dict[str, Any]]:
        """What each trial achieved and cost, or nothing if the study does not say."""
        return self._core.read_outcomes()

    def write_report(self, name: str, payload: Record, *, sources: Iterable[str] = ()) -> Path:
        """Stores a report along with the trials and models it was made from."""
        self._core.write_report(name, _json(payload), set(sources))
        return self.report_dir / name

    def read_report(self, name: str) -> dict[str, Any]:
        return _object(f"report/{name}", self._core.read_report(name))

    def has_report(self, name: str) -> bool:
        return self._core.has_report(name)
