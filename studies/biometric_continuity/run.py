"""Protocol B real-human validation study on the public CMU Keystroke Dynamics Benchmark.

Downloads `DSL-StrongPasswordData.csv` inside an ephemeral `boat.dev` VM (zero raw subject data
committed to git), splits strictly by disjoint human subjects (17 population / 17 calibration /
17 sealed evaluation), evaluates natural drift + cross-device additive shift (+25 ms) +
multiplicative speed shift (1.20x), verifies the `halbrand continuity` CLI on real human data,
and writes aggregate metrics to `studies/biometric_continuity/results.json`.
"""

from __future__ import annotations

import argparse
import csv
import json
import subprocess
import sys
import tempfile
import time
import urllib.request
from collections import defaultdict
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(ROOT / "scripts"))

CMU_URL = "https://www.cs.cmu.edu/~keystroke/DSL-StrongPasswordData.csv"


def _download_cmu(dest: Path) -> Path:
    dest.parent.mkdir(parents=True, exist_ok=True)
    if not dest.exists():
        req = urllib.request.Request(CMU_URL, headers={"User-Agent": "halbrand-study/0.4"})
        with urllib.request.urlopen(req, timeout=60) as resp:
            dest.write_bytes(resp.read())
    return dest


def _load_cmu(csv_path: Path) -> tuple[list[str], dict[str, dict[int, list[list[float]]]]]:
    """Loads CMU CSV into `(feature_names, {subject: {session_idx: [rows_in_ms]}})`."""
    by_subj: dict[str, dict[int, list[list[float]]]] = defaultdict(lambda: defaultdict(list))
    with csv_path.open("r", encoding="utf-8", newline="") as f:
        reader = csv.reader(f)
        header = next(reader)
        # Columns: subject, sessionIndex, rep, H.period, DD.period.t, UD.period.t, ...
        feat_names = header[3:]
        for row in reader:
            if len(row) != len(header):
                continue
            subj = row[0].strip()
            sess = int(row[1])
            # CMU timings are in seconds; convert to milliseconds
            vals = [float(x) * 1000.0 for x in row[3:]]
            by_subj[subj][sess].append(vals)
    return feat_names, {s: dict(sessions) for s, sessions in sorted(by_subj.items())}


def _transform_row(row: list[float], condition: str) -> list[float]:
    if condition == "natural":
        return list(row)
    if condition == "additive_shift_25ms":
        return [v + 25.0 for v in row]
    if condition == "speed_scale_120pct":
        return [v * 1.20 for v in row]
    raise ValueError(f"Unknown condition: {condition}")


def _ratio_normalize_rows(rows: list[list[float]]) -> list[list[float]]:
    import numpy as np

    out: list[list[float]] = []
    for row in rows:
        pos = [v for v in row if v > 0.0]
        med = float(np.median(pos)) if pos else 1.0
        denom = med if med > 1e-9 else 1.0
        out.append([v / denom for v in row])
    return out


def _run_worker(out_path: Path, csv_path: Path, cli_bin: Path | None) -> None:
    import numpy as np

    import halbrand as hb
    from halbrand.continuity import (
        RobustContinuityComparator,
        evaluate_continuity_cohort,
        select_continuity_threshold,
    )

    t0 = time.monotonic()
    _download_cmu(csv_path)
    feat_names, data = _load_cmu(csv_path)
    subjects = sorted(data.keys())
    assert len(subjects) == 51, f"Expected 51 CMU subjects, got {len(subjects)}"

    pop_subjs = subjects[:17]
    cal_subjs = subjects[17:34]
    eval_subjs = subjects[34:51]
    n_feats = len(feat_names)

    conditions = ("natural", "additive_shift_25ms", "speed_scale_120pct")
    modes = ("raw", "shift_normalized", "ratio_normalized")
    results: dict[str, dict[str, Any]] = {}

    for mode in modes:
        use_ratio = mode == "ratio_normalized"
        use_shift = mode == "shift_normalized"
        units = ["ratio" if use_ratio else "milliseconds"] * n_feats

        pop_rows: list[list[float]] = []
        pop_people: list[str] = []
        for s in pop_subjs:
            for sess in range(1, 9):
                rows = data[s].get(sess, [])
                if use_ratio:
                    rows = _ratio_normalize_rows(rows)
                pop_rows.extend(rows)
                pop_people.extend([s] * len(rows))

        pop_arr = np.array(pop_rows, dtype=np.float64)
        pop_mask = np.ones_like(pop_arr, dtype=bool)
        comp = RobustContinuityComparator(min_samples=3, min_feature_overlap=5)
        comp.fit_population(pop_arr, pop_mask, feat_names, units, people=pop_people)

        def _enroll_cohort(
            cohort_subjs: list[str],
            *,
            _comp: Any = comp,
            _use_ratio: bool = use_ratio,
            _units: list[str] = units,
        ) -> dict[str, Any]:
            profiles = {}
            for s in cohort_subjs:
                rows = [r for sess in range(1, 5) for r in data[s].get(sess, [])]
                if _use_ratio:
                    rows = _ratio_normalize_rows(rows)
                arr = np.array(rows, dtype=np.float64)
                profiles[s] = _comp.enroll(
                    s, arr, np.ones_like(arr, dtype=bool), feature_names=feat_names, units=_units
                )
            return profiles

        def _score_cohort(
            cohort_subjs: list[str],
            profiles: dict[str, Any],
            condition: str,
            *,
            _comp: Any = comp,
            _use_ratio: bool = use_ratio,
            _use_shift: bool = use_shift,
            _units: list[str] = units,
        ) -> list[Any]:
            cmps = []
            for s in cohort_subjs:
                # 4 genuine probes (one per later session 5..8)
                for sess in range(5, 9):
                    rows = [_transform_row(r, condition) for r in data[s].get(sess, [])]
                    if _use_ratio:
                        rows = _ratio_normalize_rows(rows)
                    arr = np.array(rows, dtype=np.float64)
                    cmps.append(
                        _comp.compare(
                            profiles[s],
                            arr,
                            np.ones_like(arr, dtype=bool),
                            is_genuine=True,
                            feature_names=feat_names,
                            units=_units,
                            shift_normalize=_use_shift,
                        )
                    )
                # 16 impostor probes (each of the other 16 subjects' session 5 claiming to be s)
                for other in cohort_subjs:
                    if other == s:
                        continue
                    rows = [_transform_row(r, condition) for r in data[other].get(5, [])]
                    if _use_ratio:
                        rows = _ratio_normalize_rows(rows)
                    arr = np.array(rows, dtype=np.float64)
                    cmps.append(
                        _comp.compare(
                            profiles[s],
                            arr,
                            np.ones_like(arr, dtype=bool),
                            is_genuine=False,
                            feature_names=feat_names,
                            units=_units,
                            shift_normalize=_use_shift,
                        )
                    )
            return cmps

        cal_profiles = _enroll_cohort(cal_subjs)
        eval_profiles = _enroll_cohort(eval_subjs)

        # Calibrate frozen threshold strictly on natural calibration cohort (no condition leak).
        cal_cmps = _score_cohort(cal_subjs, cal_profiles, "natural")
        threshold = select_continuity_threshold(cal_cmps, max_false_match_rate=0.05)
        assert threshold is not None, f"Failed to calibrate threshold for mode={mode}"

        mode_out: dict[str, Any] = {"calibrated_threshold": round(threshold, 6), "conditions": {}}
        for cond in conditions:
            eval_cmps = _score_cohort(eval_subjs, eval_profiles, cond)
            summary = evaluate_continuity_cohort(eval_cmps, threshold)

            # Compute lookup-vs-monotone threshold gap on eval distances
            gen_by_person: dict[str, list[int]] = defaultdict(list)
            nonmates: dict[str, int] = {}
            for idx, c in enumerate(eval_cmps):
                if c.distance is None:
                    continue
                d_int = int(round(c.distance * 100.0))
                if c.is_genuine:
                    gen_by_person[c.reference_id].append(d_int)
                else:
                    nonmates[f"nm-{idx}"] = d_int
            gap = hb.profile_threshold_gap(
                dict(gen_by_person),
                nonmates,
                assigned_pairs=len(eval_subjs),
                assigned_nonmates=len(nonmates),
                targets=[8, 12, 15],
            )
            mode_out["conditions"][cond] = {
                "threshold": threshold,
                "genuine_accept_rate": summary["mate"]["rate"],
                "false_nonmatch_rate": summary["false_nonmatch_rate"],
                "false_nonmatch_ci95": summary["false_nonmatch_interval"],
                "false_match_rate": summary["false_match_rate"],
                "false_match_ci95": summary["false_match_interval"],
                "genuine_matches": summary["mate"]["matches"],
                "genuine_scored": summary["mate"]["scored"],
                "impostor_matches": summary["nonmate"]["matches"],
                "impostor_scored": summary["nonmate"]["scored"],
                "gap_comparison": gap["comparison"],
            }
        results[mode] = mode_out

    # Also smoke-test the new Rust `halbrand continuity` CLI directly on a 6-subject CMU slice!
    cli_check: dict[str, Any] = {}
    if cli_bin is not None and cli_bin.exists():
        cohort_json = {
            "features": feat_names,
            "units": ["milliseconds"] * n_feats,
            "population": [{"person": s, "rows": data[s][1][:10]} for s in pop_subjs[:6]],
            "enroll": [{"person": s, "rows": data[s][1][:10]} for s in eval_subjs[:4]],
            "calibration_probes": [
                {"reference_id": s, "is_genuine": True, "rows": data[s][5][:10]}
                for s in eval_subjs[:4]
            ]
            + [
                {"reference_id": s, "is_genuine": False, "rows": data[o][5][:10]}
                for s in eval_subjs[:4]
                for o in eval_subjs[:4]
                if o != s
            ],
            "eval_probes": [
                {
                    "reference_id": s,
                    "is_genuine": True,
                    "rows": [[v + 25.0 for v in r] for r in data[s][6][:10]],
                }
                for s in eval_subjs[:4]
            ]
            + [
                {
                    "reference_id": s,
                    "is_genuine": False,
                    "rows": [[v + 25.0 for v in r] for r in data[o][6][:10]],
                }
                for s in eval_subjs[:4]
                for o in eval_subjs[:4]
                if o != s
            ],
        }
        with tempfile.TemporaryDirectory() as tmp:
            p_in = Path(tmp) / "cmu_cli_sample.json"
            p_in.write_text(json.dumps(cohort_json), encoding="utf-8")
            for act in ("enroll", "calibrate", "evaluate", "gap"):
                proc = subprocess.run(
                    [
                        str(cli_bin),
                        "continuity",
                        str(p_in),
                        "--action",
                        act,
                        "--shift-normalize",
                        "--json",
                    ],
                    capture_output=True,
                    text=True,
                    check=True,
                )
                cli_check[act] = json.loads(proc.stdout)

    payload = {
        "dataset": "CMU Keystroke Dynamics Benchmark (DSL-StrongPasswordData.csv)",
        "source_url": CMU_URL,
        "subjects_total": len(subjects),
        "split": {"population": 17, "calibration": 17, "evaluation": 17},
        "sessions_total": sum(len(rows) for s in data.values() for rows in s.values()),
        "n_features": n_feats,
        "max_false_match_target": 0.05,
        "elapsed_s": round(time.monotonic() - t0, 2),
        "modes": results,
        "cli_verified_actions": sorted(cli_check.keys()),
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(payload, indent=2), encoding="utf-8")
    print(f"CMU biometric study complete in {payload['elapsed_s']}s -> {out_path}")


def run_on_boat(out_path: Path) -> None:
    import boat_pool

    setup = (
        "set -euo pipefail\n"
        'export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"\n'
        "if ! command -v cargo >/dev/null 2>&1; then "
        "curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal; "
        'export PATH="$HOME/.cargo/bin:$PATH"; fi\n'
        "cd /home/user/halbrand\n"
        "python3 -m venv .venv && source .venv/bin/activate\n"
        "pip install -q --upgrade pip maturin numpy\n"
        "maturin develop --manifest-path crates/halbrand-py/Cargo.toml\n"
    )
    pool = boat_pool.BoatPool(max_workers=1, ttl_s=1800, label="study=cmu-biometric-continuity")
    job = boat_pool.ShardedJob(
        job_id="cmu-keystroke",
        command=(
            "source /home/user/halbrand/.venv/bin/activate && "
            "python -u /home/user/halbrand/studies/biometric_continuity/run.py worker "
            "--csv /tmp/DSL-StrongPasswordData.csv "
            "--out /tmp/cmu_results.json"
        ),
        collect_files={"/tmp/cmu_results.json": str(out_path)},
        timeout_s=600,
    )
    results = pool.run_sharded_jobs(
        [job],
        push_dir=ROOT,
        remote_dir="/home/user/halbrand",
        setup_command=setup,
        setup_timeout_s=900,
        name_prefix="hb-cmu-biometric",
    )
    if not results[0].ok:
        raise RuntimeError(f"Boat CMU job failed:\n{results[0].stdout}\n{results[0].stderr}")
    print(results[0].stdout.strip())


def main() -> int:
    p = argparse.ArgumentParser(description="CMU Keystroke Dynamics Protocol B Study")
    sub = p.add_subparsers(dest="cmd", required=True)
    run_cmd = sub.add_parser("run")
    run_cmd.add_argument("--out", type=Path, required=True)
    run_cmd.add_argument("--backend", choices=("boat", "local"), default="boat")

    w = sub.add_parser("worker")
    w.add_argument("--csv", type=Path, required=True)
    w.add_argument("--cli-bin", type=Path, default=None)
    w.add_argument("--out", type=Path, required=True)

    args = p.parse_args()
    if args.cmd == "run":
        if args.backend == "boat":
            run_on_boat(args.out)
        else:
            with tempfile.TemporaryDirectory() as tmp:
                _run_worker(args.out, Path(tmp) / "DSL-StrongPasswordData.csv", None)
    elif args.cmd == "worker":
        _run_worker(args.out, args.csv, args.cli_bin)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
