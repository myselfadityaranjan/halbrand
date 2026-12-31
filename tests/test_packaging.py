"""What would make a build or a release misleading."""

from __future__ import annotations

import json
import re
import tomllib
from pathlib import Path

import halbrand as hb

ROOT = Path(__file__).parent.parent


def text(file: str) -> str:
    return (ROOT / file).read_text(encoding="utf-8")


def versions() -> dict[str, str]:
    """The version of Halbrand in each place that holds one."""
    workspace = tomllib.loads(text("Cargo.toml"))["workspace"]
    crates = {name: of for name, of in workspace["dependencies"].items() if "path" in of}
    found = {"Cargo.toml, [workspace.package]": workspace["package"]["version"]}
    found |= {f"Cargo.toml, {name}": of["version"] for name, of in crates.items()}
    for lock in ("Cargo.lock", "fuzz/Cargo.lock"):
        locked = tomllib.loads(text(lock))["package"]
        found[lock] = " and ".join({of["version"] for of in locked if of["name"] in crates})

    browser = "packages/halbrand-browser"
    found[f"{browser}/package.json"] = json.loads(text(f"{browser}/package.json"))["version"]
    locked = json.loads(text(f"{browser}/package-lock.json"))
    found[f"{browser}/package-lock.json"] = locked["version"]
    found[f"{browser}/package-lock.json, packages"] = locked["packages"][""]["version"]

    for page, sentence in {
        f"{browser}/README.md": r"halbrand-browser-(.+)\.tgz",
        "KNOWN_ISSUES.md": r"in Halbrand (\S+), the version",
        "CHANGELOG.md": r"\n## (\S+)",
    }.items():
        match = re.search(sentence, text(page))
        found[page] = match[1] if match else "no version"
    return found


def test_no_place_with_the_version_is_forgotten() -> None:
    version = tomllib.loads(text("pyproject.toml"))["project"]["version"]
    others = {place: found for place, found in versions().items() if found != version}
    assert not others, f"pyproject.toml has version {version}, but these differ: {others}"
    assert hb.__version__ == version, "run `maturin develop` again"


def test_every_package_and_page_says_the_same_about_halbrand() -> None:
    says = tomllib.loads(text("pyproject.toml"))["project"]["description"]
    for place, line in {
        "mkdocs.yml": f"site_description: {says}",
        "README.md": f"**{says}**",
        "crates/halbrand/Cargo.toml": f'description = "{says}"',
        "crates/halbrand/README.md": says,
    }.items():
        assert line in text(place).splitlines(), place


def test_no_older_build_hides_the_current_one() -> None:
    """Python prefers a file made for one version over the one that works for all of them."""
    found = sorted(p.name for p in Path(hb.__file__).parent.glob("_core.*") if p.suffix != ".pyi")
    assert len(found) == 1, f"delete the compiled files {found} and run `maturin develop` again"
