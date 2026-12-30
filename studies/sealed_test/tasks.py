"""Chooses the tasks of the sealed test, by the rule in PLAN.md, and writes tasks.json.

    python studies/sealed_test/tasks.py

It reads public metadata from Hugging Face and Docker Hub, and downloads no images. The statement
of a task is not stored here, only its SHA-256, so that run.py can tell if the text has changed.
"""

from __future__ import annotations

import hashlib
import json
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Any

DATASET, SPLIT = "nebius/SWE-rebench-leaderboard", "2026_03"
SIZES = {"pilot": 6, "development": 40, "sealed": 40}
# The projects of SWE-bench Verified, which the first study used.
SEEN = (
    "astropy/astropy",
    "django/django",
    "matplotlib/matplotlib",
    "mwaskom/seaborn",
    "pallets/flask",
    "psf/requests",
    "pydata/xarray",
    "pylint-dev/pylint",
    "pytest-dev/pytest",
    "scikit-learn/scikit-learn",
    "sphinx-doc/sphinx",
    "sympy/sympy",
)
OUT = Path(__file__).parent / "tasks.json"


def sha256(text: str) -> str:
    return hashlib.sha256(text.encode()).hexdigest()


def choose(tasks: list[dict[str, Any]]) -> dict[str, list[dict[str, Any]]]:
    """Fills the groups one after the other, project by project.

    A project belongs to the group that was being filled when its turn came. If it has more tasks
    than the group needs, the others are left out for good, because no other group may use them.
    The spares are the projects that no group needed.
    """
    projects: dict[str, list[dict[str, Any]]] = {}
    for task in sorted(tasks, key=lambda t: t["task"]):
        if task["project"] not in SEEN:
            projects.setdefault(task["project"], []).append(task)
    groups: dict[str, list[dict[str, Any]]] = {name: [] for name in (*SIZES, "spare")}
    for project in sorted(projects, key=lambda p: sha256(f"sealed-test:{p}")):
        name = next((n for n, size in SIZES.items() if len(groups[n]) < size), "spare")
        groups[name] += projects[project]
    return {name: found[: SIZES.get(name)] for name, found in groups.items()}


def _get(url: str) -> Any:
    request = urllib.request.Request(url, headers={"User-Agent": "python"})
    with urllib.request.urlopen(request, timeout=60) as answer:
        return json.load(answer)


def _rows() -> list[dict[str, Any]]:
    rows: list[dict[str, Any]] = []
    while True:
        query = {"dataset": DATASET, "config": "default", "split": SPLIT}
        query |= {"offset": len(rows), "length": 100}
        url = "https://datasets-server.huggingface.co/rows?" + urllib.parse.urlencode(query)
        page = _get(url)
        rows += [row["row"] for row in page["rows"]]
        if len(rows) >= page["num_rows_total"]:
            return rows


def _pinned(image: str) -> str:
    """The image with its digest, because the tag can be moved to another build."""
    name, tag = image.split(":")
    digest = _get(f"https://hub.docker.com/v2/repositories/{name}/tags/{tag}")["digest"]
    return f"{name}@{digest}"


def main() -> None:
    revision = _get(f"https://huggingface.co/api/datasets/{DATASET}")["sha"]
    rows = _rows()
    with ThreadPoolExecutor(8) as pool:
        images = list(pool.map(_pinned, (row["docker_image"] for row in rows)))
    groups = choose(
        [
            {
                "task": row["instance_id"],
                "project": row["repo"],
                "created": row["created_at"][:10],
                "image": image,
                "statement_sha256": sha256(row["problem_statement"]),
            }
            for row, image in zip(rows, images, strict=True)
        ]
    )
    source = {"dataset": DATASET, "split": SPLIT, "revision": revision, "license": "CC BY 4.0"}
    OUT.write_text(json.dumps({"source": source, "groups": groups}, indent=1) + "\n")
    for name, tasks in groups.items():
        print(f"{name}: {len(tasks)} tasks from {len({t['project'] for t in tasks})} projects")


if __name__ == "__main__":
    main()
