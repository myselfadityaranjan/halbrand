"""Downloads the public SWE-bench traces this study uses, about 1.0 GB.

    python studies/swe_bench_harness/fetch.py ~/halbrand-data/swe-bench

Files are checked against the server's MD5, and finished files are skipped on a second run. The
traces state no licence, so keep them on your machine: this repository contains none of them.
"""

from __future__ import annotations

import hashlib
import re
import sys
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from functools import partial
from html import unescape
from pathlib import Path

BUCKET = "https://swe-bench-submissions.s3.amazonaws.com"
RUNS = {
    ("sonnet-4", "openhands"): "verified/20250524_openhands_claude_4_sonnet",
    ("sonnet-4", "mini"): "bash-only/20250726_mini-v1.0.0_claude-sonnet-4-20250514",
    ("gpt-5", "openhands"): "verified/20250807_openhands_gpt5",
    ("gpt-5", "mini"): "bash-only/20250807_mini-v1.7.0_gpt-5",
    ("kimi-k2", "openhands"): "verified/20250716_openhands_kimi_k2",
    ("kimi-k2", "mini"): "bash-only/20250807_mini-v1.7.0_kimi-k2-instruct",
    ("qwen3-coder", "openhands"): "verified/20250805-openhands-Qwen3-Coder-480B-A35B-Instruct",
    ("qwen3-coder", "mini"): "bash-only/20250802_mini-v1.0.0_qwen3-coder-480b-a35b-instruct",
}


def list_objects(run: str) -> list[tuple[str, str]]:
    """Returns (key, md5) for every trace of one run."""
    found, token = [], ""
    while True:
        query = {"list-type": "2", "prefix": f"{run}/trajs/"}
        if token:
            query["continuation-token"] = token
        with urllib.request.urlopen(f"{BUCKET}/?{urllib.parse.urlencode(query)}") as r:
            page = r.read().decode()
        for item in re.findall(r"<Contents>(.*?)</Contents>", page, re.S):
            key = unescape(re.search(r"<Key>(.*?)</Key>", item)[1])
            found.append((key, unescape(re.search(r"<ETag>(.*?)</ETag>", item)[1]).strip('"')))
        more = re.search(r"<NextContinuationToken>(.*?)</NextContinuationToken>", page)
        if not more:
            return found
        token = unescape(more[1])


def fetch(folder: Path, key: str, md5: str) -> str:
    # Either trajs/<task>.json, trajs/<task>/<task>.traj.json or trajs/<task>/trajectory.json.
    task = key.split("/trajs/", 1)[1].split("/")[0].removesuffix(".json")
    if not re.fullmatch(r"[a-z0-9-]+__[\w.-]+-\d+", task) or not key.endswith(".json"):
        return "skipped"
    path = folder / f"{task}.json"
    if path.exists() and hashlib.md5(path.read_bytes()).hexdigest() == md5:
        return "kept"
    with urllib.request.urlopen(f"{BUCKET}/{urllib.parse.quote(key)}", timeout=60) as r:
        data = r.read()
    if "-" not in md5 and hashlib.md5(data).hexdigest() != md5:
        return "damaged"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)
    return "downloaded"


def main() -> None:
    root = Path(sys.argv[1]).expanduser()
    for (model, harness), run in RUNS.items():
        objects = list_objects(run)
        with ThreadPoolExecutor(16) as pool:
            get = partial(fetch, root / harness / model)
            done = list(pool.map(get, *zip(*objects, strict=True)))
        counts = {state: done.count(state) for state in sorted(set(done))}
        print(f"{model} on {harness}: {counts}", flush=True)


if __name__ == "__main__":
    main()
