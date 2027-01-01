"""Auto-scaling ephemeral Linux x86_64 VM pool orchestrator backed by `boat.dev`.

Reads live account limits via `boat --org <org> limits --all --json` so experiments run
cleanly within the 2-VM Trial tier today and automatically scale across 100–2,400 VMs
whenever the account tier is upgraded.

Every created sandbox is tracked and unconditionally deleted in `finally` and `SIGINT`/`SIGTERM`
handlers so no compute hours are ever leaked.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import shlex
import signal
import subprocess
import sys
import threading
import time
from collections.abc import Callable, Sequence
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any


@dataclass(frozen=True)
class BoatLimits:
    """Account sandbox capacity queried live from `boat limits --all --json`."""

    access_tier: str
    max_active_sandboxes: int
    active_sandboxes: int
    creation_rate_per_minute: int
    creation_requests_remaining_day: int
    remaining_hours: float
    available_machine_types: tuple[str, ...]

    @property
    def available_slots(self) -> int:
        return max(0, self.max_active_sandboxes - self.active_sandboxes)


@dataclass(frozen=True)
class ShardedJob:
    """One logical unit of work assigned to a `boat.dev` worker sandbox."""

    job_id: str
    command: str
    upload_files: dict[str, str] = field(default_factory=dict)  # local_path -> remote_path
    collect_files: dict[str, str] = field(default_factory=dict)  # remote_path -> local_path
    timeout_s: int = 900


@dataclass(frozen=True)
class JobResult:
    """Outcome of a single sharded job executed on a `boat.dev` sandbox."""

    job_id: str
    sandbox_id: str
    exit_code: int
    stdout: str
    stderr: str
    elapsed_s: float
    collected_files: list[str]

    @property
    def ok(self) -> bool:
        return self.exit_code == 0


def _boat_env() -> dict[str, str]:
    env = dict(os.environ)
    env["BOAT_NO_UPDATE"] = "1"
    return env


def _run_boat(
    args: Sequence[str],
    *,
    org: str = "personal",
    timeout_s: int = 120,
    check: bool = True,
) -> subprocess.CompletedProcess[str]:
    cmd = ["boat", "--org", org, *args]
    return subprocess.run(
        cmd,
        env=_boat_env(),
        capture_output=True,
        text=True,
        timeout=timeout_s,
        check=check,
    )


def parse_limits_payload(payload: dict[str, Any]) -> BoatLimits:
    """Parses the JSON output of `boat limits --all --json` into typed `BoatLimits`."""
    current = payload.get("currentLimits") or {}
    starts_day = (payload.get("starts") or {}).get("day") or {}
    types = tuple(
        m["type"]
        for m in (payload.get("machineTypes") or [])
        if m.get("available") and isinstance(m.get("type"), str)
    )
    return BoatLimits(
        access_tier=str(payload.get("accessTier", "unknown")),
        max_active_sandboxes=int(
            current.get("activeSandboxes", payload.get("maxActiveSandboxes", 1))
        ),
        active_sandboxes=int(payload.get("activeSandboxes", 0)),
        creation_rate_per_minute=int(current.get("creationRatePerMinute", 5)),
        creation_requests_remaining_day=int(starts_day.get("remaining", 50)),
        remaining_hours=float(payload.get("creditBalanceHours", 0.0)),
        available_machine_types=types or ("default",),
    )


def query_limits(*, org: str = "personal") -> BoatLimits:
    """Queries live `boat.dev` sandbox limits for `org`."""
    proc = _run_boat(["limits", "--all", "--json"], org=org, timeout_s=30)
    return parse_limits_payload(json.loads(proc.stdout))


def parse_created_sandbox_id(stdout: str) -> str:
    """Extracts the sandbox ID from `boat new --json` streaming JSONL or JSON output."""
    for line in stdout.splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            obj = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(obj, dict):
            if isinstance(obj.get("id"), str) and obj["id"].startswith("bx_"):
                return obj["id"]
            sb = obj.get("sandbox")
            if isinstance(sb, dict) and isinstance(sb.get("id"), str):
                return sb["id"]
    raise RuntimeError(f"Could not extract sandbox id from `boat new` output: {stdout[:300]}")


def parse_exec_payload(stdout: str) -> tuple[int, str, str]:
    """Parses `boat exec` JSON or JSONL streaming output into `(exit_code, stdout, stderr)`."""
    text = stdout.strip()
    if not text:
        return 1, "", "empty output from boat exec"
    try:
        single = json.loads(text)
        if isinstance(single, dict) and "exitCode" in single:
            return (
                int(single["exitCode"]),
                str(single.get("stdout", "")),
                str(single.get("stderr", "")),
            )
    except json.JSONDecodeError:
        pass

    out_chunks: list[str] = []
    err_chunks: list[str] = []
    exit_code: int | None = None
    for line in text.splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            ev = json.loads(line)
        except json.JSONDecodeError:
            continue
        if not isinstance(ev, dict):
            continue
        kind = ev.get("type")
        if kind == "stdout" and isinstance(ev.get("data"), str):
            out_chunks.append(ev["data"])
        elif kind == "stderr" and isinstance(ev.get("data"), str):
            err_chunks.append(ev["data"])
        elif kind == "exit" and ev.get("exitCode") is not None:
            exit_code = int(ev["exitCode"])
    if exit_code is None:
        return 1, "".join(out_chunks), "".join(err_chunks) or "missing exit event"
    return exit_code, "".join(out_chunks), "".join(err_chunks)


def choose_worker_count(
    num_jobs: int,
    limits: BoatLimits,
    *,
    max_workers: int | None = None,
) -> int:
    """Chooses safe concurrent VM count respecting account limits and job count."""
    if num_jobs <= 0:
        return 0
    cap = max(1, limits.available_slots)
    if max_workers is not None:
        cap = min(cap, max(1, max_workers))
    return min(num_jobs, cap)


class BoatPool:
    """Manages an auto-scaled pool of ephemeral `boat.dev` Linux sandboxes."""

    def __init__(
        self,
        *,
        org: str = "personal",
        machine_type: str = "default",
        ttl_s: int = 3600,
        label: str = "project=halbrand",
        max_workers: int | None = None,
    ) -> None:
        self.org = org
        self.machine_type = machine_type
        self.ttl_s = ttl_s
        self.label = label
        self.max_workers = max_workers
        self._lock = threading.Lock()
        self._sandboxes: set[str] = set()
        self._last_create_ts: float = 0.0

    def _create_sandbox(self, name: str, creation_rate_per_minute: int) -> str:
        min_gap = 60.0 / max(1, creation_rate_per_minute) + 0.5
        with self._lock:
            wait = min_gap - (time.monotonic() - self._last_create_ts)
            if wait > 0:
                time.sleep(wait)
            self._last_create_ts = time.monotonic()

        proc = _run_boat(
            [
                "new",
                "--type",
                self.machine_type,
                "--ttl",
                str(self.ttl_s),
                "--no-env",
                "--name",
                name,
                "--label",
                self.label,
                "--json",
            ],
            org=self.org,
            timeout_s=120,
        )
        box_id = parse_created_sandbox_id(proc.stdout)
        with self._lock:
            self._sandboxes.add(box_id)
        return box_id

    def _delete_sandbox(self, box_id: str) -> None:
        try:
            _run_boat(["delete", box_id, "--yes"], org=self.org, timeout_s=60, check=False)
        finally:
            with self._lock:
                self._sandboxes.discard(box_id)

    def cleanup_all(self) -> None:
        """Deletes every sandbox created by this pool."""
        with self._lock:
            ids = list(self._sandboxes)
        for box_id in ids:
            self._delete_sandbox(box_id)

    def _push_repo(self, box_id: str, local_dir: Path, remote_dir: str) -> None:
        _run_boat(
            ["push", box_id, str(local_dir), "--to", remote_dir],
            org=self.org,
            timeout_s=300,
        )

    def _exec(self, box_id: str, command: str, timeout_s: int) -> tuple[int, str, str]:
        proc = _run_boat(
            ["exec", box_id, "--timeout", str(timeout_s), f"bash -lc {shlex.quote(command)}"],
            org=self.org,
            timeout_s=timeout_s + 60,
            check=False,
        )
        if proc.stdout.strip():
            return parse_exec_payload(proc.stdout)
        return proc.returncode, proc.stdout, proc.stderr

    def run_sharded_jobs(
        self,
        jobs: Sequence[ShardedJob],
        *,
        push_dir: Path | None = None,
        remote_dir: str = "/home/user/halbrand",
        setup_command: str | None = None,
        setup_timeout_s: int = 600,
        name_prefix: str = "halbrand-worker",
        on_job_done: Callable[[JobResult], None] | None = None,
    ) -> list[JobResult]:
        """Executes `jobs` across an auto-scaled pool of `boat.dev` VMs, cleaning up on exit."""
        if not jobs:
            return []

        limits = query_limits(org=self.org)
        if self.machine_type not in limits.available_machine_types:
            raise RuntimeError(
                f"Machine type {self.machine_type!r} is unavailable on tier "
                f"{limits.access_tier!r} (available: {limits.available_machine_types})"
            )
        workers = choose_worker_count(len(jobs), limits, max_workers=self.max_workers)
        if workers <= 0:
            raise RuntimeError(
                f"No free boat.dev sandbox slots ({limits.active_sandboxes}/"
                f"{limits.max_active_sandboxes} currently active)"
            )

        prev_sigint = signal.getsignal(signal.SIGINT)
        prev_sigterm = signal.getsignal(signal.SIGTERM)

        def _handle_signal(signum: int, _frame: Any) -> None:
            self.cleanup_all()
            sys.exit(128 + signum)

        in_main = threading.current_thread() is threading.main_thread()
        if in_main:
            signal.signal(signal.SIGINT, _handle_signal)
            signal.signal(signal.SIGTERM, _handle_signal)

        # Round-robin shard jobs across `workers` reusable VMs so setup cost is amortized.
        shards: list[list[ShardedJob]] = [[] for _ in range(workers)]
        for idx, job in enumerate(jobs):
            shards[idx % workers].append(job)

        results_by_id: dict[str, JobResult] = {}

        def _worker(worker_idx: int, shard: list[ShardedJob]) -> list[JobResult]:
            box_id = self._create_sandbox(
                f"{name_prefix}-{worker_idx}", limits.creation_rate_per_minute
            )
            local_results: list[JobResult] = []
            try:
                if push_dir is not None:
                    self._push_repo(box_id, push_dir, remote_dir)
                if setup_command:
                    code, out, err = self._exec(box_id, setup_command, setup_timeout_s)
                    if code != 0:
                        raise RuntimeError(
                            f"Setup failed on {box_id} (exit {code}):\n{out[-800:]}\n{err[-800:]}"
                        )
                for job in shard:
                    t0 = time.monotonic()
                    for local_src, remote_dst in job.upload_files.items():
                        _run_boat(
                            ["files", "put", box_id, local_src, remote_dst],
                            org=self.org,
                            timeout_s=180,
                        )
                    code, out, err = self._exec(box_id, job.command, job.timeout_s)
                    collected: list[str] = []
                    if code == 0:
                        for remote_src, local_dst in job.collect_files.items():
                            Path(local_dst).parent.mkdir(parents=True, exist_ok=True)
                            _run_boat(
                                ["files", "get", box_id, remote_src, local_dst],
                                org=self.org,
                                timeout_s=180,
                            )
                            collected.append(local_dst)
                    res = JobResult(
                        job_id=job.job_id,
                        sandbox_id=box_id,
                        exit_code=code,
                        stdout=out,
                        stderr=err,
                        elapsed_s=round(time.monotonic() - t0, 2),
                        collected_files=collected,
                    )
                    local_results.append(res)
                    if on_job_done is not None:
                        on_job_done(res)
                return local_results
            finally:
                self._delete_sandbox(box_id)

        try:
            with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as ex:
                futs = [ex.submit(_worker, i, shard) for i, shard in enumerate(shards)]
                for fut in concurrent.futures.as_completed(futs):
                    for res in fut.result():
                        results_by_id[res.job_id] = res
        finally:
            self.cleanup_all()
            if in_main:
                signal.signal(signal.SIGINT, prev_sigint)
                signal.signal(signal.SIGTERM, prev_sigterm)

        return [results_by_id[job.job_id] for job in jobs]


def _cli() -> int:
    p = argparse.ArgumentParser(description="Auto-scaling boat.dev VM pool orchestrator.")
    sub = p.add_subparsers(dest="cmd", required=True)
    sub.add_parser("limits", help="Show live boat.dev concurrency limits.")
    smoke = sub.add_parser("smoke", help="Run a live parallel smoke test across available VMs.")
    smoke.add_argument("--workers", type=int, default=2)
    args = p.parse_args()

    if args.cmd == "limits":
        lim = query_limits()
        print(json.dumps(lim.__dict__, indent=2))
        return 0

    if args.cmd == "smoke":
        pool = BoatPool(max_workers=args.workers, ttl_s=600)
        jobs = [
            ShardedJob(
                job_id=f"smoke-{i}",
                command=f"echo worker={i} host=$(hostname) arch=$(uname -m) cpus=$(nproc)",
                timeout_s=60,
            )
            for i in range(args.workers)
        ]
        results = pool.run_sharded_jobs(jobs, name_prefix="halbrand-smoke")
        for r in results:
            print(f"[{r.job_id} on {r.sandbox_id}] exit={r.exit_code} {r.stdout.strip()}")
        return 0 if all(r.ok for r in results) else 1
    return 0


if __name__ == "__main__":
    raise SystemExit(_cli())
