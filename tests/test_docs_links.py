"""Every link between the pages leads to a file and a heading that exist, and every page has one.

`mkdocs build --strict` checks `docs/` alone. This also checks the pages beside it, and the links to
files of this repository on GitHub, and the names of the crates and of the conformance tests.
"""

from __future__ import annotations

import re
from functools import cache
from pathlib import Path

import pytest

ROOT = Path(__file__).parent.parent
ON_GITHUB = re.compile(r"https://github\.com/myselfadityaranjan/halbrand/(?:blob|tree)/main/?")
SKIPPED = {"node_modules", "target", "site", ".git", ".venv"}
PAGES = [
    page
    for page in sorted(ROOT.rglob("*.md"))
    if not SKIPPED.intersection(page.relative_to(ROOT).parts)
]


def text(page: Path) -> str:
    """A page without its blocks of code, which can hold lines that look like headings."""
    return re.sub(r"^```.*?^```$", "", page.read_text("utf-8"), flags=re.M | re.S)


@cache
def anchors(page: Path) -> set[str]:
    """The names of the headings, as GitHub and MkDocs make them."""
    found: set[str] = set()
    for heading in re.findall(r"^#+ (.*)$", text(page), re.M):
        plain = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", heading).strip().lower()
        name = re.sub(r"[^\w\- ]", "", plain).replace(" ", "-")
        found.add(name)
    return found


def links(page: Path) -> list[tuple[str, Path, str]]:
    """Each link to a file of this repository: as it is written, the file, and the heading."""
    found = []
    for link in re.findall(r"\]\(([^)\s]+)\)", text(page)):
        path, _, anchor = link.partition("#")
        if ON_GITHUB.match(path):
            found.append((link, ROOT / ON_GITHUB.sub("", path), anchor))
        elif "://" not in path and not path.startswith("mailto:"):
            found.append((link, page.parent / path if path else page, anchor))
    return found


@pytest.mark.parametrize("page", PAGES, ids=lambda page: str(page.relative_to(ROOT)))
def test_every_link_leads_somewhere(page: Path) -> None:
    for link, target, anchor in links(page):
        assert target.exists(), link
        if anchor and target.suffix == ".md":
            assert anchor in anchors(target.resolve()), link


def test_every_page_of_the_documentation_is_linked_and_in_the_menu() -> None:
    linked = {
        target.resolve()
        for page in PAGES
        for _, target, _ in links(page)
        if target.resolve() != page.resolve()
    }
    menu = re.findall(r": ([\w-]+\.md)$", (ROOT / "mkdocs.yml").read_text("utf-8"), re.M)
    pages = {page.name for page in (ROOT / "docs").glob("*.md")}
    assert sorted(menu) == sorted(pages)
    assert {name for name in pages if (ROOT / "docs" / name).resolve() not in linked} <= {
        "index.md"
    }


def test_the_pages_about_the_code_name_what_is_there() -> None:
    page = (ROOT / "docs/how-it-is-built.md").read_text("utf-8")
    crates = {manifest.parent.name for manifest in (ROOT / "crates").glob("*/Cargo.toml")}
    assert set(re.findall(r"^\| `(halbrand[\w-]*)` \|", page, re.M)) == crates
    assert set(re.findall(r"`(halbrand-\w+)`", page)) <= crates
    page = (ROOT / "docs/conformance.md").read_text("utf-8")
    [name] = re.findall(r"`(test_fault_\w+)`", page)
    files = re.findall(r"tests/test_\w+\.py", page)
    assert len(files) == 2
    for file in files:
        assert f"def {name}(" in (ROOT / file).read_text("utf-8"), file
