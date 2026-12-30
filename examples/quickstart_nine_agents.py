"""A whole study in five lines: can a model name nine agents by the order of what they do?

The agents are made up, and so are three unknown agents that no model should name. The steps are the
same for a study of your own.
"""

from __future__ import annotations

import tempfile
from pathlib import Path

import halbrand as hb


def main() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        study = hb.Study.synthetic(Path(tmp) / "agents.hb", preset="nine_agents")
        study.plan()  # shares the tasks out between learning, calibration and the final test
        study.audit()  # asks whether any model could do it
        study.train()  # never sees the tasks of the final test
        study.evaluate()  # opens the final test, and writes down that it did
        print(study.report(as_markdown=True))


if __name__ == "__main__":
    main()
