"""End-to-end tests for the 5-line `hb.Study` SDK, `niniel` presets, `compare_runs`, and CLI."""

from __future__ import annotations

import json
from pathlib import Path

import halbrand as hb
from halbrand.cli import main as cli_main
from halbrand.niniel import experiment_preset, grey_havens_archive


def test_five_line_study_api_on_nine_agent_benchmark(tmp_path: Path) -> None:
    bundle_dir = tmp_path / "agents.hb"
    hb.Study.synthetic(bundle_dir, preset="nine_agents", seed=111)

    study = hb.Study(bundle_dir)
    audit = study.audit()
    fit = study.train()
    evaluation = study.evaluate()
    report_md = study.report(as_markdown=True)

    assert audit["scope"] == "development_table_only"
    assert "logistic" in fit["models"] and "white_tree" in fit["models"]
    assert evaluation["models"]["white_tree"]["scorecard"]["known"]["assigned"] > 0
    assert "Halbrand Study Report" in str(report_md)


def test_presets_grey_havens_and_compare_runs(tmp_path: Path) -> None:
    for level in (3, 7, 9):
        cfg = hb.parse_study_toml(experiment_preset(level))
        assert len(cfg["candidates"]) == level
        assert cfg["seed"] == 111

    gh = grey_havens_archive(seed=111)
    assert any(a["terminal_status"] == "timed_out" for a in gh["assignments"])

    run1 = tmp_path / "run-01.hb"
    run2 = tmp_path / "run-02.hb"
    s1 = hb.Study.synthetic(run1, preset="companion")
    s1.train(estimator="logistic", challenger=None)
    s1.evaluate()

    s2 = hb.Study.synthetic(run2, preset="companion")
    s2.train(estimator="white_tree", challenger=None)
    s2.evaluate()

    cmp_report = hb.compare_runs(run1, run2)
    assert cmp_report["common_assigned_trials"] == 80
    assert cmp_report["changed_settings"] == {"model": {"a": "logistic", "b": "white_tree"}}


def test_cli_workflow_plan_audit_fit_test_compare_demo(tmp_path: Path, capsys) -> None:
    toml_path = tmp_path / "study.toml"
    toml_path.write_text(experiment_preset(3), encoding="utf-8")
    init_dir = tmp_path / "init.hb"

    assert cli_main(["plan", str(toml_path), "--out", str(init_dir), "--json"]) == 0
    out = json.loads(capsys.readouterr().out)
    assert out["status"] == "initialized"

    demo_a = tmp_path / "demo-a.hb"
    demo_b = tmp_path / "demo-b.hb"
    assert cli_main(["demo", "--preset", "companion", "--out", str(demo_a), "--json"]) == 0
    capsys.readouterr()

    assert cli_main(["audit", str(demo_a), "--json"]) == 0
    audit_out = json.loads(capsys.readouterr().out)
    assert audit_out["scope"] == "development_table_only"

    hb.Study.synthetic(demo_b, preset="companion")
    assert cli_main(["fit", str(demo_b), "--model", "white_tree", "--challenger", "none"]) == 0
    capsys.readouterr()
    assert cli_main(["test", str(demo_b), "--json"]) == 0
    capsys.readouterr()
    assert cli_main(["compare", str(demo_a), str(demo_b), "--json"]) == 0
    cmp_out = json.loads(capsys.readouterr().out)
    assert cmp_out["common_assigned_trials"] == 80
