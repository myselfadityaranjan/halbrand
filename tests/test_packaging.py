"""What would make a build or a release misleading."""

from __future__ import annotations

import json
import tomllib
from pathlib import Path

import halbrand as hb

ROOT = Path(__file__).parent.parent


def test_every_package_has_the_same_version() -> None:
    python = tomllib.loads((ROOT / "pyproject.toml").read_text(encoding="utf-8"))
    rust = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    browser = ROOT / "packages" / "halbrand-browser" / "package.json"
    assert {
        python["project"]["version"],
        rust["workspace"]["package"]["version"],
        json.loads(browser.read_text(encoding="utf-8"))["version"],
    } == {hb.core_version()}


def test_every_package_and_page_says_the_same_about_halbrand() -> None:
    python = tomllib.loads((ROOT / "pyproject.toml").read_text(encoding="utf-8"))
    says = python["project"]["description"]
    for place, line in {
        "mkdocs.yml": f"site_description: {says}",
        "README.md": f"**{says}**",
        "crates/halbrand/Cargo.toml": f'description = "{says}"',
        "crates/halbrand/README.md": says,
    }.items():
        assert line in (ROOT / place).read_text(encoding="utf-8").splitlines(), place


def test_no_older_build_hides_the_current_one() -> None:
    """Python prefers a file made for one version over the one that works for all of them."""
    found = sorted(p.name for p in Path(hb.__file__).parent.glob("_core.*") if p.suffix != ".pyi")
    assert len(found) == 1, f"delete the compiled files {found} and run `maturin develop` again"
