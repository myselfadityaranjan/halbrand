"""The class of each error, which programs use to decide what to do next."""

from __future__ import annotations

import json
import re
import shutil
from collections.abc import Callable
from pathlib import Path
from typing import Any

import pytest

import halbrand as hb
from halbrand import _core
from halbrand.adapters import read_trace
from study_factory import make_study, trial

ROOT = Path(__file__).parent.parent
FIRST_TASKS = [
    trial(f"t{task:02}", agent, runner, ["read"])
    for task in range(20)
    for agent in "AB"
    for runner in "XY"
]


@pytest.fixture(scope="module")
def tested(tmp_path_factory: pytest.TempPathFactory) -> Path:
    study = hb.Study.synthetic(tmp_path_factory.mktemp("errors") / "s.hb")
    study.train()
    study.evaluate()
    return study.root


@pytest.fixture
def study(tested: Path, tmp_path: Path) -> hb.Study:
    """A study of its own for each test, after all steps."""
    return hb.Study(shutil.copytree(tested, tmp_path / "s.hb"))


def edit_manifest(study: hb.Study, change: Callable[[dict[str, Any]], object]) -> None:
    manifest = study.bundle.read_manifest()
    change(manifest)
    study.bundle.manifest_path.write_text(json.dumps(manifest))


def folder_that_is_no_study(study: hb.Study) -> None:
    hb.Study(study.root / "model").check()


def newer_format(study: hb.Study) -> None:
    edit_manifest(study, lambda manifest: manifest.update(schema_version=99))
    study.check()


def file_that_the_manifest_does_not_name(study: hb.Study) -> None:
    edit_manifest(study, lambda manifest: manifest["artifact_checksums"].pop("labels.parquet"))
    study.check()


def missing_file(study: hb.Study) -> None:
    study.bundle.labels_path.unlink()
    study.check()


def damaged_file(study: hb.Study) -> None:
    study.bundle.labels_path.write_bytes(b"damaged")
    study.check()


def broken_manifest(study: hb.Study) -> None:
    study.bundle.manifest_path.write_text("{")
    study.check()


def step_before_training(study: hb.Study) -> None:
    hb.Study.synthetic(study.root.with_name("new.hb")).evaluate()


def model_that_nobody_made(study: hb.Study) -> None:
    study.bundle.read_model("mine")


def model_that_was_not_trained(study: hb.Study) -> None:
    study.evaluate(model_name="majority")


def no_plan_at_all(study: hb.Study) -> None:
    study.bundle.write_splits([])
    study.evaluate()


def tasks_after_the_plan(study: hb.Study) -> None:
    more = [trial("t99", agent, runner, ["read"]) for agent in "AB" for runner in "XY"]
    larger = make_study(study.root.with_name("larger.hb"), FIRST_TASKS + more, write_splits=False)
    planned = make_study(study.root.with_name("planned.hb"), FIRST_TASKS, write_splits=False)
    planned.plan()
    planned.bundle.write_assignments(larger.bundle.read_assignments())
    planned.bundle.write_context(larger.bundle.read_context())
    planned.bundle.write_labels(larger.bundle.read_labels())
    planned.check()


def settings_after_the_plan(study: hb.Study) -> None:
    path = study.bundle.study_toml_path
    path.write_text(path.read_text() + "\n[gate]\nmax_outsider_naming_rate = 0.4\n")
    study.evaluate()


def settings_after_training(study: hb.Study) -> None:
    path = study.bundle.study_toml_path
    path.write_text(path.read_text() + "\n[gate]\nmax_outsider_naming_rate = 0.4\n")
    study.plan()
    study.evaluate()


def change_first_training_group(study: hb.Study, change: dict[str, Any]) -> None:
    splits = study.bundle.read_splits()
    group = next(row["group_id"] for row in splits if row["role"] == "fit")
    study.bundle.write_splits([row | change if row["group_id"] == group else row for row in splits])


def training_data_after_training(study: hb.Study) -> None:
    change_first_training_group(study, {"excluded_reason": "a mistake"})
    study.evaluate()


def training_trials_in_the_test(study: hb.Study) -> None:
    change_first_training_group(study, {"role": "test"})
    study.evaluate()


def another_model(study: hb.Study) -> None:
    sources = study.bundle.read_ledger()["graph"]["nodes"]["model/logistic"]["parents"]
    study.bundle.write_model("logistic", study.bundle.read_model("white_tree"), sources=sources)
    study.evaluate()


def model_of_unknown_origin(study: hb.Study) -> None:
    study.bundle.write_model("logistic", study.bundle.read_model("logistic"), sources=[])
    study.evaluate()


def training_of_another_version(study: hb.Study) -> None:
    study.bundle.write_report("fit.json", {})
    study.evaluate()


def evaluation_of_another_version(study: hb.Study) -> None:
    study.bundle.write_report("evaluation.json", {})
    hb.compare_runs(study.root, study.root)


def comparison_before_the_test(study: hb.Study) -> None:
    untested = hb.Study.synthetic(study.root.with_name("new.hb"))
    untested.train()
    hb.compare_runs(study.root, untested.root)


def comparison_after_new_training(study: hb.Study) -> None:
    study.train(estimator="majority", challenger=None)
    hb.compare_runs(study.root, study.root)


def old_manifest(study: hb.Study) -> None:
    old = study.bundle.read_manifest()
    study.evaluate()
    study.bundle.write_manifest(old)


def withdraw_what_models_were_made_from(study: hb.Study) -> None:
    rows = study.bundle.read_splits()
    trial_id = next(row["trial_id"] for row in rows if row["role"] == "fit")
    study.bundle.write_model("mine", {}, sources=[trial_id])
    study.withdraw(trial_id, "the owner asked")


def model_of_my_own_after_a_withdrawal(study: hb.Study) -> None:
    withdraw_what_models_were_made_from(study)
    study.bundle.read_model("mine")


def trained_model_after_a_withdrawal(study: hb.Study) -> None:
    withdraw_what_models_were_made_from(study)
    study.evaluate()


def empty_folder_of_traces(study: hb.Study) -> None:
    folder = study.root.with_name("traces")
    folder.mkdir()
    hb.import_traces(folder, study.root.with_name("new.hb"))


def unknown_tool(study: hb.Study) -> None:
    call = {"function": {"name": "ask_the_boss", "arguments": '{"question": "why?"}'}}
    trace = json.dumps([{"role": "assistant", "content": "", "tool_calls": [call]}])
    for agent in ("a", "b"):
        path = study.root.with_name("traces") / f"harness/{agent}/1.json"
        path.parent.mkdir(parents=True)
        path.write_text(trace)
    hb.import_traces(study.root.with_name("traces"), study.root.with_name("new.hb"))


CLASSES: list[tuple[type[hb.HalbrandError], str, Callable[[hb.Study], object]]] = [
    (hb.HalbrandError, "budget is a whole number", lambda study: study.audit(budget=-1)),
    (hb.WrongTypeError, "target is a whole number", lambda study: study.audit(target="ten")),  # type: ignore[arg-type]
    (hb.StudyNotFoundError, "is not a Halbrand study", folder_that_is_no_study),
    (hb.UnreadableStudyError, "uses bundle format 99", newer_format),
    (hb.UnreadableStudyError, "is not recorded in", file_that_the_manifest_does_not_name),
    (hb.UnreadableStudyError, "the file is missing", missing_file),
    (hb.UnreadableStudyError, "does not match its checksum", damaged_file),
    (hb.UnreadableStudyError, "manifest.json cannot be read", broken_manifest),
    (hb.NotReadyError, "run fit first", step_before_training),
    (hb.NotReadyError, "mine.json has not been written yet", model_that_nobody_made),
    (hb.NotReadyError, "no model called 'majority'", model_that_was_not_trained),
    (hb.NotReadyError, "run plan first", no_plan_at_all),
    (hb.NotReadyError, "no plan has placed 4 trials", tasks_after_the_plan),
    (hb.NotReadyError, "changed since the last plan", settings_after_the_plan),
    (hb.NotReadyError, "changed since training, from", settings_after_training),
    (hb.NotReadyError, "the training data changed", training_data_after_training),
    (hb.NotReadyError, "were used to train the models", training_trials_in_the_test),
    (hb.NotReadyError, "is not the model that", another_model),
    (hb.NotReadyError, "nothing says which trials", model_of_unknown_origin),
    (hb.NotReadyError, "is from another version", training_of_another_version),
    (hb.NotReadyError, "run test again", evaluation_of_another_version),
    (hb.NotReadyError, "it was not tested yet", comparison_before_the_test),
    (hb.NotReadyError, "tested other models", comparison_after_new_training),
    (hb.NotReadyError, "has changed since you read it", old_manifest),
    (hb.WithdrawnError, "has been revoked", model_of_my_own_after_a_withdrawal),
    (hb.WithdrawnError, "was withdrawn; run fit again", trained_model_after_a_withdrawal),
    (hb.TracesError, "traces", empty_folder_of_traces),
    (hb.TracesError, "JSON", lambda study: read_trace("{")),
    (hb.UnknownToolsError, "ask_the_boss", unknown_tool),
    (hb.InternalError, "has a bug", lambda study: _core.panic_on_purpose("the sky fell", False)),
]


@pytest.mark.parametrize(("expected", "message", "cause"), CLASSES, ids=[row[1] for row in CLASSES])
def test_each_error_has_the_class_that_the_page_names(
    expected: type[hb.HalbrandError],
    message: str,
    cause: Callable[[hb.Study], object],
    study: hb.Study,
) -> None:
    with pytest.raises(ValueError, match=re.escape(message)) as caught:
        cause(study)
    assert type(caught.value) is expected


def test_the_table_has_every_class_that_the_page_names() -> None:
    page = (ROOT / "docs/python.md").read_text("utf-8")
    named = set(re.findall(r"^\| `(\w+Error)` \|", page, re.M)) | {"HalbrandError"}
    assert {expected.__name__ for expected, _, _ in CLASSES} == named
