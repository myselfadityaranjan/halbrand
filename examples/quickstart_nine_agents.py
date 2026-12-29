"""Quickstart: 5-line Halbrand study on the 9-agent cross-runner benchmark (`seed = 111`)."""

from __future__ import annotations

import tempfile
from pathlib import Path

import halbrand as hb


def main() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        bundle_path = Path(tmp) / "agents.hb"
        hb.Study.synthetic(bundle_path, preset="nine_agents", seed=111)

        study = hb.Study(bundle_path)
        study.audit()
        study.train()
        study.evaluate()
        print(study.report(as_markdown=True))


if __name__ == "__main__":
    main()
