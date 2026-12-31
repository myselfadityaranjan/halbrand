"""The made-up studies as Python users get them. The Rust tests say what is in them."""

import json
from pathlib import Path

import pytest

import halbrand as hb
from halbrand import demo
from halbrand.adapters import import_traces
from halbrand.cli import main

TABLES = ("assignments", "observations", "context", "labels", "splits", "outcomes")


def _verdicts(report: dict) -> dict[tuple[str, ...], str]:
    return {tuple(c["agents"]): c["verdict"] for c in report["comparisons"]}


@pytest.mark.parametrize(
    ("preset", "made", "tables"),
    [
        ("harness", demo.harness_study, {*TABLES} - {"splits"}),
        ("companion", demo.companion_agent_cohort, {*TABLES} - {"outcomes"}),
        ("nine_agents", demo.nine_agent_benchmark, {*TABLES} - {"splits", "outcomes"}),
    ],
)
def test_a_preset_is_on_disk_what_its_function_returns(tmp_path: Path, preset, made, tables):
    study = made()
    assert {name for name in TABLES if name in study} == tables
    written = hb.Study.synthetic(tmp_path / "written.hb", preset=preset).bundle
    by_hand = hb.RunBundle.init(tmp_path / "by_hand.hb", study["study_toml"])
    for name in tables:
        getattr(by_hand, f"write_{name}")(study[name])
        stored = getattr(by_hand, f"read_{name}")()
        assert stored == getattr(written, f"read_{name}")() == study[name]
    assert written.study_toml_path.read_text() == study["study_toml"]


def test_the_archive_has_as_many_tasks_as_the_page_says() -> None:
    page = (Path(__file__).parent.parent / "docs/demos.md").read_text("utf-8")
    tasks = {row["block_id"] for row in niniel.grey_havens_archive()["assignments"]}
    assert f"| `grey_havens_archive` | The nine agents on {len(tasks)} tasks, " in page


def test_a_seed_is_used_or_refused(tmp_path: Path, capfd: pytest.CaptureFixture[str]) -> None:
    assert demo.harness_study(seed=1) != demo.harness_study(seed=2)
    assert demo.nine_agent_benchmark(seed=1) != demo.nine_agent_benchmark(seed=2)
    assert demo.grey_havens_archive(seed=1) != demo.grey_havens_archive(seed=2)
    assert demo.grey_havens_archive(seed=111) == demo.grey_havens_archive()
    first, second = (
        hb.Study.synthetic(tmp_path / f"{seed}.hb", preset="nine_agents", seed=seed).bundle
        for seed in (1, 2)
    )
    assert first.read_study_config()["seed"] == 1
    assert first.read_observations() != second.read_observations()
    with pytest.raises(ValueError, match="nothing in 'companion' is random"):
        hb.Study.synthetic(tmp_path / "refused.hb", preset="companion", seed=1)
    for seed in (-1, 2**63, 2**200):
        with pytest.raises(ValueError, match=f"from 0 to {2**63 - 1} .got {seed}"):
            demo.harness_study(seed=seed)
    with pytest.raises(ValueError, match="no made-up study called 'other'"):
        hb.Study.synthetic(tmp_path / "refused.hb", preset="other")  # type: ignore[arg-type]
    command = ["demo", "--preset", "companion", "--seed", "1"]
    assert main([*command, "--out", str(tmp_path / "refused.hb")]) == 2
    assert "leave the seed out" in capfd.readouterr().err
    assert not (tmp_path / "refused.hb").exists()


def test_wrong_numbers_are_named() -> None:
    counted = "is a whole number from 0 to 100000 .got"
    for make, wrong, message in [
        (demo.nine_agent_benchmark, {"blocks": -1}, f"blocks {counted} -1"),
        (demo.nine_agent_benchmark, {"blocks": 100_001}, f"blocks {counted} 100001"),
        (demo.companion_agent_cohort, {"fit_blocks": -1}, f"fit_blocks {counted} -1"),
        (demo.companion_agent_cohort, {"test_blocks": 1.5}, f"test_blocks {counted} 1.5"),
        (
            demo.companion_agent_cohort,
            {"calibration_blocks": -2},
            f"calibration_blocks {counted}",
        ),
        (demo.companion_continuity_cohort, {"people_per_cohort": 2**70}, "people_per_cohort is"),
        (demo.companion_continuity_cohort, {"min_samples": -1}, f"min_samples {counted} -1"),
        (demo.companion_continuity_cohort, {"shift": 2**40}, "shift is a whole number from -"),
        (demo.nine_agent_benchmark, {"blocks": 0}, "at least one task and one runner"),
        (demo.nine_agent_benchmark, {"runners": []}, "at least one task and one runner"),
    ]:
        with pytest.raises(ValueError, match=message):
            make(**wrong)
    for count in (-3, 4):
        with pytest.raises(ValueError, match=f"can list 3, 7 or 9 agents, not {count}"):
            demo.experiment_preset(count)  # type: ignore[arg-type]
    assert '"agent-07"]' in demo.experiment_preset(7)


def test_the_harness_demo_has_both_answers(
    tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    out = str(tmp_path / "demo.hb")
    assert main(["demo", "--seed", "3", "--out", out, "--json"]) == 0
    report = json.loads(capfd.readouterr().out)["check"]
    assert report["answer"] == "yes"
    assert report["scope"] == "development_tasks"
    verdicts = _verdicts(report)
    assert verdicts["careful", "quick"] == "holds"
    assert verdicts["twin-a", "twin-b"] == "depends_on_harness"
    assert hb.Study(out).bundle.read_study_config()["seed"] == 3
    assert hb.Study(out).bundle.read_observations() == demo.harness_study(seed=3)["observations"]

    # The other steps work with it too, and the agents that nobody can tell apart stay unnamed.
    study = hb.Study(out)
    study.audit()
    study.train()
    tested = study.evaluate()
    known = tested["models"][tested["selected_model"]]["scorecard"]["known"]
    assert known["correct"] >= 24
    assert known["wrong"] <= 10


def test_made_up_traces_lead_to_the_same_answer(tmp_path: Path) -> None:
    assert demo.write_harness_traces(tmp_path / "traces", seed=3) == 480
    report = import_traces(tmp_path / "traces", tmp_path / "study.hb")
    assert (report["tasks"], report["warnings"]) == (60, [])
    imported = hb.Study(tmp_path / "study.hb")
    made = hb.Study.synthetic(tmp_path / "made.hb", preset="harness", seed=3)
    assert imported.bundle.read_observations() == made.bundle.read_observations()
    found = imported.check()
    assert found["answer"] == "yes"
    assert _verdicts(found) == _verdicts(made.check())
    with pytest.raises(ValueError, match="not an empty folder"):
        demo.write_harness_traces(tmp_path / "traces")
    (tmp_path / "file").touch()
    with pytest.raises(OSError, match="file"):
        demo.write_harness_traces(tmp_path / "file" / "traces")
