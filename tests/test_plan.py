"""Planning a study: what is stored, what is refused, and what later steps repeat."""

from __future__ import annotations

import json
from collections.abc import Iterable
from pathlib import Path
from typing import Any

import pytest

import halbrand as hb
from halbrand.cli import main
from study_factory import make_study, trial

PATHS = {"A": ("read", "open"), "B": ("open", "read"), "O": ("wait", "wait")}
NO_OUTSIDERS = "outside_candidate_test = false"
SEALED = ("calibration", "test")
Row = dict[str, Any]


def crossed(
    tasks: Iterable[int], agents: str = "AB", runners: str = "XY", **changes: Any
) -> list[Row]:
    return [
        trial(f"t{i:02d}", agent, runner, PATHS[agent[0]], **changes)
        for i in tasks
        for agent in agents
        for runner in runners
    ]


def outsiders(tasks: Iterable[int], agents: Iterable[str]) -> list[Row]:
    return [
        trial(f"t{i:02d}", agent, "X", PATHS["O"], outsider=True) for i in tasks for agent in agents
    ]


def unsplit(root: Path, rows: list[Row], extra: str = NO_OUTSIDERS) -> hb.Study:
    return make_study(root, rows, write_splits=False, extra=extra)


def store(study: hb.Study, rows: list[Row], root: Path, *, labels: bool = True) -> None:
    """Writes the tables of these trials into an existing study, but not their splits."""
    source = unsplit(root, rows).bundle
    study.bundle.write_assignments(source.read_assignments())
    study.bundle.write_observations(source.read_observations())
    study.bundle.write_context(source.read_context())
    if labels:
        study.bundle.write_labels(source.read_labels())


def roles(study: hb.Study) -> dict[str, tuple[str, str | None]]:
    return {s["trial_id"]: (s["role"], s["excluded_reason"]) for s in study.bundle.read_splits()}


# --- A plan is stored completely or not at all -----------------------------------------------


def test_a_failed_plan_leaves_nothing_behind(tmp_path: Path) -> None:
    rows = crossed(range(12)) + outsiders(range(12), ["O1", "O2", "O3"])
    study = unsplit(tmp_path / "s.hb", [{**r, "labelled": False} for r in rows], extra="")
    before = study.bundle.read_manifest()
    for step in (study.plan, study.audit, study.train):
        with pytest.raises(ValueError, match="has both a label and a context record"):
            step()
    assert study.bundle.read_splits() == []
    assert study.bundle.read_manifest() == before

    # The seed was not fixed by the attempt, and the outsiders are not lost.
    store(study, rows, tmp_path / "labelled.hb")
    toml = study.bundle.study_toml_path
    toml.write_text(f"seed = 5\n{toml.read_text()}")
    planned = study.plan()
    assert study.bundle.read_manifest()["splits_made_with"]["seed"] == 5
    assert planned["outsiders"] == {
        "trials": 36,
        "agents": 3,
        "excluded_trials": 24,
        "excluded": {"agent_in_other_part": 24},
    }
    assert planned["warnings"] == []

    in_order = unsplit(tmp_path / "in_order.hb", rows, extra="seed = 5")
    in_order.plan()
    assert roles(study) == roles(in_order)


def test_planning_twice_changes_nothing(tmp_path: Path) -> None:
    study = unsplit(tmp_path / "s.hb", crossed(range(12)))
    first, manifest = study.plan(), study.bundle.read_manifest()
    assert study.plan() == first
    checksums = "artifact_checksums"
    changed = {
        name
        for name, sha in study.bundle.read_manifest()[checksums].items()
        if manifest[checksums].get(name) != sha
    }
    assert changed <= {"withdrawal_ledger.json"}


# --- Trials that come later ------------------------------------------------------------------


def test_trials_added_after_the_plan_join_the_study(tmp_path: Path) -> None:
    study = unsplit(tmp_path / "s.hb", crossed(range(20)))
    assert study.plan()["coverage"]["blocks"] == 14
    before = roles(study)

    store(study, crossed(range(60)), tmp_path / "more.hb")
    planned = study.plan()
    after = roles(study)
    assert after.items() >= before.items()
    assert len(after) == planned["assigned_trials"] == 240
    assert planned["coverage"]["blocks"] == 40
    assert planned["splits"]["added_trials"] == 160
    assert study.check()["comparisons"][0]["tasks"] == 40


def test_every_step_uses_added_trials_or_says_no(tmp_path: Path) -> None:
    study = unsplit(tmp_path / "s.hb", crossed(range(20)))
    study.train()
    store(study, crossed(range(30)), tmp_path / "more.hb")
    for step in (study.check, study.evaluate):
        with pytest.raises(ValueError, match=r"^no plan has placed 40 trials .* run plan again$"):
            step()
    assert study.bundle.read_manifest()["test_set_openings"] == []

    assert study.audit()["dev_known_trials"] == 80
    study.train()
    known = study.evaluate()["models"]["logistic"]["scorecard"]["known"]
    assert known["assigned"] == 24

    store(study, crossed(range(31)), tmp_path / "late.hb")
    for step in (study.plan, study.audit, study.train, study.check, study.evaluate):
        with pytest.raises(ValueError, match="added after the test set was opened.*new study"):
            step()


def test_a_model_that_missed_trials_does_not_open_the_test_set(tmp_path: Path) -> None:
    study = unsplit(tmp_path / "s.hb", crossed(range(20)))
    study.train()
    store(study, crossed(range(60)), tmp_path / "more.hb")
    study.plan()
    with pytest.raises(ValueError, match="the training data changed since training.*train again"):
        study.evaluate()
    assert study.bundle.read_manifest()["test_set_openings"] == []
    study.train()
    assert study.evaluate()["warnings"] == []


def test_another_runner_makes_a_model_out_of_date(tmp_path: Path) -> None:
    """The number of trials to learn from stays the same."""
    study = unsplit(tmp_path / "s.hb", crossed(range(20)))
    study.train()
    fit = next(trial_id for trial_id, (role, _) in roles(study).items() if role == "fit")
    study.bundle.write_context(
        [{**c, "runner": "Y"} if c["trial_id"] == fit else c for c in study.bundle.read_context()]
    )
    with pytest.raises(ValueError, match="the training data changed since training"):
        study.evaluate()
    assert study.bundle.read_manifest()["test_set_openings"] == []


def test_outsiders_that_get_their_label_late_are_not_lost(tmp_path: Path) -> None:
    rows = crossed(range(30)) + outsiders(range(30), ["O1", "O2", "O3"])
    study = unsplit(tmp_path / "s.hb", rows, extra="")
    labels = study.bundle.read_labels()
    study.bundle.write_labels([row for row in labels if not row["target"].startswith("O")])
    study.plan()
    study.train()

    study.bundle.write_labels(labels)
    waiting = r"^no plan has placed 90 trials \(t00/O1/X, .* or labelled after.*; run plan again$"
    for step in (study.check, study.evaluate):
        with pytest.raises(ValueError, match=waiting):
            step()
    planned = study.plan()
    assert planned["outsiders"]["excluded"] == {"agent_in_other_part": 60}
    # Some of them calibrate the model, so the one from before does not do.
    with pytest.raises(ValueError, match="the training data changed since training"):
        study.evaluate()
    assert study.bundle.read_manifest()["test_set_openings"] == []
    study.train()
    tested = study.evaluate()["models"]["logistic"]["scorecard"]["outsider"]
    assert tested["assigned"] == 6


@pytest.mark.parametrize("delete", [False, True])
@pytest.mark.parametrize("fields", ["", '"application_family", "task_lineage"'])
def test_a_study_goes_on_after_the_only_record_of_a_task_is_withdrawn(
    tmp_path: Path, fields: str, delete: bool
) -> None:
    rows = [
        {**r, "context": {**r["context"], "application_family": f"f{i}"}}
        for i in range(20)
        for r in crossed([i])
    ]
    for row in rows:
        row["context"]["task_lineage"] = f"repo-{row['block']}"
    study = unsplit(tmp_path / "s.hb", rows, extra=f"group_by = [{fields}]\n{NO_OUTSIDERS}")
    study.plan()
    task = next(t[:3] for t, (role, _) in roles(study).items() if role == "test")
    only = f"{task}/A/X"
    study.bundle.write_context(
        [
            c
            for c in study.bundle.read_context()
            if c["trial_id"][:3] != task or c["trial_id"] == only
        ]
    )
    study.train()
    before = roles(study)

    study.withdraw(only, "asked")
    if delete:
        study.delete_withdrawn()
    for step in (study.plan, study.check, study.audit, study.train):
        step()
    predictions = study.evaluate()["models"]["logistic"]["known_predictions"]
    assert roles(study) == before
    group = f'["f{int(task[1:])}", "repo-{task}"]' if fields else f"repo-{task}"
    of_task = [p["group_id"] for p in predictions if p["block_id"] == task]
    assert of_task == [group] * 3


def test_nothing_is_left_to_learn_from(tmp_path: Path) -> None:
    study = unsplit(tmp_path / "s.hb", crossed(range(12)))
    study.plan()
    for trial_id, (role, _) in roles(study).items():
        if role in ("fit", "selection"):
            study.withdraw(trial_id, "asked")
    planned = study.plan()
    assert (planned["status"], planned["complete"]) == ("collect", False)
    with pytest.raises(ValueError, match="no task is left for fit, so there is nothing to learn"):
        study.train()
    with pytest.raises(
        ValueError, match="no development trial has both a label and a context record"
    ):
        study.check()
    with pytest.raises(ValueError, match="can be used in any view; .* reason is 'withdrawn'"):
        study.audit()


def test_a_planned_run_that_finished_after_training_is_not_ignored(tmp_path: Path) -> None:
    """Every trial can be registered at the start, and then its row only changes its status."""
    rows = crossed(range(20))
    study = unsplit(tmp_path / "s.hb", rows)
    finished = study.bundle.read_assignments()
    study.plan()
    fit = next(trial_id for trial_id, (role, _) in roles(study).items() if role == "fit")
    study.bundle.write_assignments(
        [{**a, "terminal_status": "interrupted"} if a["trial_id"] == fit else a for a in finished]
    )
    study.train()
    study.bundle.write_assignments(finished)
    with pytest.raises(ValueError, match="the training data changed since training.*train again"):
        study.evaluate()


def test_the_evaluation_warns_about_the_test_runs_as_they_are_now(tmp_path: Path) -> None:
    study = unsplit(tmp_path / "s.hb", crossed(range(20)))
    finished = study.bundle.read_assignments()
    study.plan()
    part = {trial_id: role for trial_id, (role, _) in roles(study).items()}
    lost = [
        {**a, "terminal_status": "interrupted"}
        if part[a["trial_id"]] == "test" and "/B/" in a["trial_id"]
        else a
        for a in finished
    ]
    warning = "no usable run of B in the test tasks, so the test says nothing about B"

    def evaluate(now: list[Row]) -> list[str]:
        study.bundle.write_assignments(now)
        warnings: list[str] = study.evaluate()["warnings"]
        assert (warning in str(study.report(as_markdown=True))) == bool(warnings)
        return warnings

    study.bundle.write_assignments(lost)
    assert study.plan()["warnings"] == [warning]
    assert study.train()["warnings"] == []
    assert evaluate(finished) == []
    assert evaluate(lost) == [warning]


@pytest.mark.parametrize("fields", ["", '"task_lineage"', '"application_family", "task_lineage"'])
def test_every_run_can_be_registered_before_it_happens(tmp_path: Path, fields: str) -> None:
    rows = [
        {**r, "context": {**r["context"], "application_family": f"f{i % 7}"}}
        for i in range(20)
        for r in crossed([i])
    ]
    study = unsplit(tmp_path / "s.hb", rows, extra=f"group_by = [{fields}]\n{NO_OUTSIDERS}")
    finished = study.bundle.read_assignments()
    context, labels = study.bundle.read_context(), study.bundle.read_labels()
    study.bundle.write_assignments(
        [{**a, "terminal_status": "interrupted"} if "/Y" in a["trial_id"] else a for a in finished]
    )
    study.bundle.write_context([c for c in context if "/Y" not in c["trial_id"]])
    study.bundle.write_labels([row for row in labels if "/Y" not in row["trial_id"]])
    planned = study.plan()
    assert (planned["complete"], planned["unrecorded_trials"]) == (False, 40)
    before = roles(study)
    study.train()
    study.evaluate()

    study = unsplit(tmp_path / "all.hb", rows, extra=f"group_by = [{fields}]\n{NO_OUTSIDERS}")
    assert study.plan()["complete"]
    assert roles(study) == before


def test_a_test_run_takes_its_group_from_any_run_of_its_task(tmp_path: Path) -> None:
    """The only context record of this test task is from an outsider that nothing uses."""
    rows = crossed(range(20)) + outsiders(range(20), ["O1"])
    study = unsplit(tmp_path / "s.hb", rows, extra='group_by = ["application_family"]')
    context = [{**c, "application_family": c["trial_id"][:3]} for c in study.bundle.read_context()]
    study.bundle.write_context(context)
    study.plan()
    task = next(t[:3] for t, (role, _) in roles(study).items() if role == "test")
    unused = f"{task}/O1/X"
    assert roles(study)[unused][1] is not None
    study.bundle.write_context(
        [c for c in context if c["trial_id"][:3] != task or c["trial_id"] == unused]
    )
    study.train()
    known = study.evaluate()["models"]["logistic"]["scorecard"]["known"]
    assert known["assigned"] == 12


def test_supplied_splits_must_cover_every_trial(tmp_path: Path) -> None:
    rows = [r for i in range(4) for r in crossed([i], split=["fit", "fit", "test", "fit"][i])]
    study = make_study(tmp_path / "s.hb", rows, extra=NO_OUTSIDERS)
    study.bundle.write_splits([s for s in study.bundle.read_splits() if s["group_id"] != "t03"])
    for step in (study.plan, study.audit, study.train):
        with pytest.raises(ValueError, match="4 trials .* no row in the split table.*write_splits"):
            step()


def test_supplied_splits_may_put_outsiders_among_the_fit_trials(tmp_path: Path) -> None:
    parts = ["fit", "fit", "selection", "calibration", "test"]
    rows = [r for i in range(10) for r in crossed([i], split=parts[i % 5])]
    rows += [{**r, "split": "fit"} for r in outsiders([0, 1, 5, 6], ["O1"])]
    planned = make_study(tmp_path / "s.hb", rows).plan()
    assert planned["parts"]["fit"]["trials"] == 20
    assert {part["missing_trials"] for part in planned["parts"].values()} == {0}


def test_splits_from_the_last_version_stay_valid(tmp_path: Path) -> None:
    rows = crossed(range(30)) + outsiders(range(30), ["O1", "O2", "O3"])
    study = unsplit(tmp_path / "s.hb", rows, extra="")
    planned = study.plan()
    manifest = study.bundle.read_manifest()
    made_with = manifest["splits_made_with"]
    assert (made_with["rule"], made_with["added_trials"]) == (2, 0)
    assert sorted(made_with["outsider_agents"].values()) == [
        ["outsider_calibration"],
        ["outsider_dev"],
        ["outsider_test"],
    ]

    old = {"seed": 111, "group_by": []}
    study.bundle.write_manifest({**manifest, "splits_made_with": old})
    before = roles(study)
    assert study.plan() == {**planned, "splits": {**planned["splits"], "rule": 1}}
    assert roles(study) == before
    assert study.bundle.read_manifest()["splits_made_with"] == old


# --- What cannot be trained --------------------------------------------------------------------


def test_only_usable_trials_link_agents(tmp_path: Path) -> None:
    """Behaviour follows the runner here, and nothing usable tells it from the agent."""
    rows = [
        trial(f"t{i:02d}", agent, runner, PATHS["A" if runner == "X" else "B"], dropped_events=lost)
        for i in range(24)
        for agent, runner, lost in (("A", "X", 0), ("A", "Y", 3), ("B", "X", 3), ("B", "Y", 0))
    ]
    study = unsplit(tmp_path / "s.hb", rows)
    assert study.plan()["status"] == "confounded_no_overlap"
    with pytest.raises(ValueError, match="A and B share no runner"):
        study.train()
    fit = study.train(allow_negative_control=True)
    assert fit["negative_control"]
    for report in (fit, study.evaluate()):
        assert sum("share no runner" in warning for warning in report["warnings"]) == 1


def test_runs_without_actions_do_not_link_agents(tmp_path: Path) -> None:
    rows = crossed(range(24))
    for row in rows:
        if (row["agent"], row["runner"]) in {("A", "Y"), ("B", "X")}:
            row["kinds"] = []
    study = unsplit(tmp_path / "s.hb", rows)
    # They were completed, so only training finds out that they hold nothing.
    assert study.plan()["status"] == "crossed"
    with pytest.raises(ValueError, match="in the usable fit trials, A and B share no runner"):
        study.train()
    fit = study.train(allow_negative_control=True)
    assert fit["negative_control"]
    unlinked = "in the usable fit trials, A and B share no runner"
    assert unlinked in fit["warnings"]
    assert unlinked in study.evaluate()["warnings"]


def test_agents_need_more_than_a_run_in_common(tmp_path: Path) -> None:
    rows = crossed(range(12), "A", "X") + crossed(range(12), "B", "Y")
    study = make_study(tmp_path / "s.hb", rows + crossed([0], "A", "Y"), extra=NO_OUTSIDERS)
    warnings = study.train()["warnings"]
    assert any("by only 1 usable fit trial under a shared runner" in w for w in warnings)


@pytest.mark.parametrize(
    "change", [{"labelled": False}, {"status": "failed"}, {"kinds": []}, {"dropped_events": 1}]
)
def test_an_agent_that_cannot_be_learned_stops_the_training(
    tmp_path: Path, change: dict[str, Any]
) -> None:
    rows = crossed(range(12), "A")
    for row in crossed(range(12), "B"):
        lost = {"dropped_events": change["dropped_events"]} if "dropped_events" in change else {}
        rows.append({**row, **({"assignment": lost} if lost else change)})
    study = make_study(tmp_path / "s.hb", rows, extra=NO_OUTSIDERS)
    with pytest.raises(ValueError, match="no usable fit trial of B, and a model cannot name"):
        study.train(allow_negative_control=True)


def test_trials_without_a_context_record_are_counted_and_not_learned(tmp_path: Path) -> None:
    study = make_study(tmp_path / "s.hb", crossed(range(12)), extra=NO_OUTSIDERS)
    context = study.bundle.read_context()
    study.bundle.write_context(context[3:])
    assert "3 known trials (t00/A/X, t00/A/Y, t00/B/X) without a context record" in str(
        study.plan()["warnings"]
    )
    model = study.train()["models"]["logistic"]
    assert (model["fit_trials"], model["fit_trials_unusable"]) == (45, 3)


@pytest.mark.parametrize("families", [3, 4, 5])
def test_a_few_related_groups_can_be_trained_and_tested(tmp_path: Path, families: int) -> None:
    rows = [
        {**r, "context": {**r["context"], "application_family": f"f{i % families}"}}
        for i in range(60)
        for r in crossed([i])
    ]
    grouped = f'group_by = ["application_family"]\n{NO_OUTSIDERS}'
    study = unsplit(tmp_path / "s.hb", rows, extra=grouped)
    groups = {role: part["groups"] for role, part in study.plan()["parts"].items()}
    assert groups == {"fit": families - 2, "selection": 0, "calibration": 1, "test": 1}
    study.train()
    known = study.evaluate()["models"]["logistic"]["scorecard"]["known"]
    assert known["assigned"] == 240 // families


def test_too_few_tasks_are_refused_before_training(tmp_path: Path) -> None:
    study = unsplit(tmp_path / "s.hb", crossed(range(2)))
    assert "no task is left for calibration" in study.plan()["warnings"][0]
    with pytest.raises(ValueError, match="This study has 2 independent tasks"):
        study.train()
    assert not study.bundle.has_report("fit.json")


def test_repeated_runs_can_be_planned_and_trained(tmp_path: Path) -> None:
    rows = [
        {**r, "trial_id": f"{r['trial_id']}/{repeat}"}
        for r in crossed(range(12))
        for repeat in range(2)
    ]
    study = unsplit(tmp_path / "s.hb", rows)
    planned = study.plan()
    assert (planned["status"], planned["coverage"]["missing_count"]) == ("crossed", 0)
    assert planned["parts"]["fit"]["trials"] == 8 * planned["parts"]["fit"]["tasks"]
    study.train()
    study.evaluate()


# --- What later steps repeat -------------------------------------------------------------------


@pytest.mark.parametrize(
    ("mac", "fields", "pairs", "named"),
    [
        ([("A", "X"), ("A", "Y")], ["platform"], [], "platform"),
        ([("A", "X"), ("B", "Y")], [], [["platform", "runner"]], "platform with runner"),
    ],
    ids=["one field", "two fields together"],
)
def test_a_setup_that_names_the_agent_is_in_every_report(
    tmp_path: Path, mac: list[tuple[str, str]], fields: list[str], pairs: list[Any], named: str
) -> None:
    def platform(r: dict[str, Any]) -> str:
        return "mac" if (r["agent"], r["runner"]) in mac else "linux"

    rows = [{**r, "context": {**r["context"], "platform": platform(r)}} for r in crossed(range(24))]
    study = unsplit(tmp_path / "s.hb", rows)
    warning = (
        f"the recording setup alone ({named}) names the right agent in 100% of runs, and chance "
        "is 50%: a model could learn the setup instead of the agent"
    )
    planned = study.plan()
    assert planned["status"] == "crossed"
    assert planned["context_shortcut_accuracy"] == 1.0
    assert planned["context_shortcut_fields"] == fields
    assert planned["context_shortcut_pairs"] == pairs
    reports = [planned, study.audit(), study.train(), study.evaluate()]
    assert [r["warnings"] for r in reports] == [[warning]] * 4
    text = str(study.report(as_markdown=True))
    assert text.count(warning) == 1
    assert (
        "- Recording setup alone: names the right agent in 100% of trials (chance 50%)"
        in text.splitlines()
    )


def test_agents_that_share_no_runner_are_in_every_report(tmp_path: Path) -> None:
    rows = [r for r in crossed(range(24)) if (r["agent"] == "A") == (r["runner"] == "X")]
    study = unsplit(tmp_path / "s.hb", rows)
    warning = "A and B share no runner, so a difference between them could come from the runner"
    reports = [study.plan(), study.audit(), study.train(allow_negative_control=True)]
    reports.append(study.evaluate())
    assert [r["warnings"][0] for r in reports] == [warning] * 4
    assert str(study.report(as_markdown=True)).count(warning) == 1

    # An audit from before the other runs were collected still says so.
    study = unsplit(tmp_path / "early.hb", rows)
    study.audit()
    store(study, crossed(range(24)), tmp_path / "all.hb")
    assert study.plan()["warnings"] == []
    assert str(study.report(as_markdown=True)).count(warning) == 1


def test_a_field_without_a_value_is_not_recorded(tmp_path: Path) -> None:
    rows = [{**r, "context": {**r["context"], "gpu": None}} for r in crossed(range(6))]
    study = unsplit(tmp_path / "s.hb", rows, extra=f'vary = ["gpu"]\n{NO_OUTSIDERS}')
    assert study.plan()["factors"]["gpu"]["status"] == "not_recorded"


def test_extra_context_is_read_once(tmp_path: Path) -> None:
    rows = [
        {**r, "context": {**r["context"], "harness_version": r["agent"], "speed": 2.5}}
        for r in crossed(range(24))
    ]
    study = unsplit(tmp_path / "s.hb", rows)
    assert study.plan()["context_shortcut_fields"] == ["harness_version"]
    record = study.bundle.read_context()[0]
    assert (record["harness_version"], record["speed"]) == ("A", 2.5)
    assert "factors_json" not in record


# --- The command -------------------------------------------------------------------------------


def test_the_command_prints_one_screen(tmp_path: Path, capfd: pytest.CaptureFixture[str]) -> None:
    study = unsplit(tmp_path / "s.hb", crossed(range(30)))
    assert main(["plan", str(study.root)]) == 0
    assert capfd.readouterr().out == (
        "Does every agent have a run of every task in every harness (runner)?\n"
        "\n"
        "YES, in 20 fit and selection tasks and 2 harnesses.\n"
        "\n"
        "How the runs are used:\n"
        "  Part         Tasks  Agents  Runs  Usable  Missing  Used for\n"
        "  fit             16       2    64      64        0  learning to tell agents apart\n"
        "  selection        4       2    16      16        0  choosing a model\n"
        "  calibration      4       2    16      16        0  deciding when to name an agent\n"
        "  test             6       2    24      24        0  the final test\n"
        "\n"
        "The recording setup alone names the right agent in 50% of runs. Chance is 50%.\n"
    )
    assert main(["plan", str(study.root), "--json"]) == 0
    printed = {"format": 1, "command": "plan", **study.plan()}
    assert json.loads(capfd.readouterr().out) == printed


def test_the_first_finished_task_can_be_a_sealed_one(
    tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    study = unsplit(tmp_path / "s.hb", crossed(range(12)))
    study.plan()
    first = next(t[:3] for t, (role, _) in roles(study).items() if role in SEALED)
    rows = [
        {**r, "status": "completed" if r["block"] == first else "interrupted"}
        for r in crossed(range(12))
    ]
    study = unsplit(tmp_path / "started.hb", rows)
    context, labels = study.bundle.read_context(), study.bundle.read_labels()
    study.bundle.write_context([c for c in context if c["trial_id"][:3] == first])
    study.bundle.write_labels([row for row in labels if row["trial_id"][:3] == first])
    assert main(["plan", str(study.root)]) == 3
    answer = capfd.readouterr().out.split("\n\n")[1].replace("\n", " ")
    assert answer == (
        "NOT YET. 32 runs missing, from 8 of 8 fit and selection tasks. The calibration and test "
        "tasks lack 12 runs. Records are missing for 44 planned runs."
    )


def test_an_error_cannot_change_what_the_terminal_shows(
    tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    assert main(["plan", str(tmp_path / "\x1b[2J\u202es.hb")]) == 2
    said = capfd.readouterr().err
    # Windows does not even allow such a name, so the rest of the message differs there.
    assert "\\u{1b}[2J\\u{202e}s.hb" in said
    assert said.count("\n") == 1


def test_the_command_says_which_runs_are_missing(
    tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    fewer = [r for r in crossed(range(12)) if (r["agent"], r["runner"]) != ("B", "Y")]
    study = unsplit(tmp_path / "fewer.hb", fewer)
    assert main(["plan", str(study.root)]) == 3
    out = capfd.readouterr().out
    assert (
        "NOT YET. 8 runs missing, from 8 of 8 fit and selection tasks. The calibration and test "
        "tasks\nlack 4 runs." in out
    )
    assert "  B      Y        12 tasks (" in out
    page = Path(__file__).parent.parent / "docs" / "plan.md"
    assert out in page.read_text(encoding="utf-8")
    apart = [r for r in crossed(range(12)) if (r["agent"], r["runner"]) in (("A", "X"), ("B", "Y"))]
    study = unsplit(tmp_path / "apart.hb", apart)
    assert main(["plan", str(study.root), "--json"]) == 3
    assert json.loads(capfd.readouterr().out)["status"] == "confounded_no_overlap"


def test_the_exit_code_covers_every_part(tmp_path: Path, capfd: pytest.CaptureFixture[str]) -> None:
    rows = crossed(range(24))
    study = unsplit(tmp_path / "s.hb", rows)
    assert main(["plan", str(study.root)]) == 0
    parts = {trial_id: role for trial_id, (role, _) in roles(study).items()}
    tested = [r for r in rows if parts[r["trial_id"]] != "test" or r["agent"] == "A"]
    study = unsplit(tmp_path / "untested.hb", tested)
    capfd.readouterr()
    assert main(["plan", str(study.root)]) == 3
    out = capfd.readouterr().out
    assert (
        "NOT YET. No run is missing from the 16 fit and selection tasks. The calibration and test "
        "tasks\nlack 10 runs." in out
    )
    planned = study.plan()
    assert (planned["status"], planned["complete"]) == ("crossed", False)
    # Only the evaluation depends on the test runs.
    warning = ["no usable run of B in the test tasks, so the test says nothing about B"]
    reports = [planned, study.audit(), study.train(), study.evaluate()]
    assert [r["warnings"] for r in reports] == [warning, [], [], warning]


def test_a_harness_that_only_a_sealed_task_has_is_missing_elsewhere(
    tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    study = unsplit(tmp_path / "s.hb", crossed(range(12)))
    study.plan()
    sealed = {int(t[1:3]) for t, (role, _) in roles(study).items() if role in SEALED}
    store(study, crossed(range(12)) + crossed(sealed, runners="Z"), tmp_path / "more.hb")
    assert main(["plan", str(study.root)]) == 3
    out = capfd.readouterr().out
    assert "NOT YET. 16 runs missing, from 8 of 8 fit and selection tasks." in out
    assert "  A      Z        8 tasks (" in out


def test_runs_without_records_are_missing(
    tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    rows = [{**r, "labelled": r["block"] > "t11"} for r in crossed(range(24))]
    study = unsplit(tmp_path / "s.hb", rows)
    assert main(["plan", str(study.root)]) == 3
    assert "NOT YET. 36 runs missing, from 9 of 16 fit and selection tasks." in (
        capfd.readouterr().out
    )


def test_the_command_creates_an_empty_study(
    tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    source = unsplit(tmp_path / "source.hb", crossed(range(3)))
    toml, out = source.bundle.study_toml_path, tmp_path / "new study.hb"
    assert main(["plan", str(toml), "--out", str(out)]) == 0
    printed = capfd.readouterr().out
    assert "Created an empty study in" in printed
    assert f"halbrand check '{out}'" in printed
    assert main(["plan", str(out)]) == 2
    assert "the study has no runs yet" in capfd.readouterr().err

    for row in crossed(range(3)):
        source.withdraw(row["trial_id"], "asked")
    assert main(["plan", str(source.root)]) == 2
    assert "every run of this study was withdrawn" in capfd.readouterr().err
