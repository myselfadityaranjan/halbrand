"""Inspectable `.hb` run-directory persistence backed by Apache Parquet and JSON.

Implements the Blueprint pp. 13-14 layout:
    run-01.hb/
      manifest.json
      study.toml
      assignments.parquet
      observations.parquet
      context.parquet
      labels.parquet
      splits.parquet
      withdrawal_ledger.json
      model/
      report/
"""

from __future__ import annotations

import json
from collections.abc import Iterable, Iterator
from contextlib import contextmanager
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

import pyarrow as pa
import pyarrow.parquet as pq

from halbrand._bridge import (
    apply_withdrawal,
    core_version,
    descriptor_for_view,
    ensure_record_permitted,
    parse_study_toml,
    register_artifacts,
    sha256_hex,
    validate_assignments,
    validate_labels,
    verify_disjoint_splits,
)

ASSIGNMENTS_SCHEMA = pa.schema(
    [
        ("trial_id", pa.string()),
        ("block_id", pa.string()),
        ("planned_role", pa.string()),
        ("source_revision", pa.string()),
        ("started_ms", pa.int64()),
        ("terminal_status", pa.string()),
        ("reason", pa.string()),
        ("participant_id", pa.string()),
        ("dropped_events", pa.int64()),
    ]
)

OBSERVATIONS_SCHEMA = pa.schema(
    [
        ("trial_id", pa.string()),
        ("stream_id", pa.string()),
        ("seq", pa.uint64()),
        ("event_kind", pa.string()),
        ("occurred_ms", pa.int64()),
        ("available_ms", pa.int64()),
        ("device_ms", pa.int64()),
        ("clock_domain", pa.string()),
        ("unit", pa.string()),
        ("value", pa.float64()),
        ("dx", pa.float64()),
        ("dy", pa.float64()),
        ("segment_id", pa.uint32()),
        ("input_mode", pa.string()),
        ("quality_flags_json", pa.string()),
        ("revision", pa.uint32()),
    ]
)

CONTEXT_SCHEMA = pa.schema(
    [
        ("trial_id", pa.string()),
        ("task_lineage", pa.string()),
        ("application_family", pa.string()),
        ("runner", pa.string()),
        ("input_mode", pa.string()),
        ("condition", pa.string()),
        ("platform", pa.string()),
        ("protocol", pa.string()),
        ("source_granularity", pa.string()),
        ("factors_json", pa.string()),
    ]
)

LABELS_SCHEMA = pa.schema(
    [
        ("trial_id", pa.string()),
        ("interval_start_ms", pa.int64()),
        ("interval_end_ms", pa.int64()),
        ("target", pa.string()),
        ("source", pa.string()),
        ("confidence", pa.float64()),
        ("segment_id", pa.uint32()),
    ]
)

SPLITS_SCHEMA = pa.schema(
    [
        ("trial_id", pa.string()),
        ("group_id", pa.string()),
        ("role", pa.string()),
        ("excluded_reason", pa.string()),
    ]
)


def _now() -> str:
    return datetime.now(UTC).isoformat(timespec="seconds")


_TIME_VIEWS = ("timing", "typing", "scroll")


def _check_supported(cfg: dict[str, Any]) -> dict[str, Any]:
    """Refuses studies that parse but that no step of Halbrand could run."""
    if cfg["recipe"] != "agent":
        raise ValueError(
            f"recipe = '{cfg['recipe']}' cannot run as a study yet; compare enrolled profiles "
            "directly with halbrand.hollin.RobustContinuityComparator"
        )
    if cfg["claim"] == "runner":
        raise ValueError(
            "claim = 'runner' is not supported: coverage and training assume that every listed "
            "candidate runs on several runners"
        )
    for view in cfg["views"]:
        descriptor_for_view(view)
        if cfg["cutoffs_steps"] and view.startswith(_TIME_VIEWS):
            raise ValueError(f"{view} measures time, so it needs cutoffs_ms, not cutoffs_steps")
    return cfg


def _check_clocks(domains: set[str], cfg: dict[str, Any]) -> None:
    """Keeps step numbers from being read as milliseconds, and the reverse."""
    in_steps = bool(cfg["cutoffs_steps"])
    if any((domain == "step_order") != in_steps for domain in domains):
        raise ValueError(
            "events with clock_domain = 'step_order' go with cutoffs_steps in study.toml, and "
            "events with real times go with cutoffs_ms"
        )


def _reject_unknown_fields(what: str, records: list[dict[str, Any]], known: set[str]) -> None:
    for r in records:
        if unknown := sorted(set(r) - known):
            raise ValueError(
                f"{what} for trial {r.get('trial_id')} has unknown fields: {', '.join(unknown)}"
            )


def _factors(record: dict[str, Any]) -> str:
    """Context fields beyond the standard ones, limited to short plain values."""
    extra = {k: v for k, v in record.items() if k not in CONTEXT_SCHEMA.names}
    for name, value in extra.items():
        if not isinstance(value, str | int | float | bool | None) or len(str(value)) > 128:
            raise ValueError(
                f"context field {name} must be a short text, number or true/false, not free-form "
                "content"
            )
    return json.dumps(extra, sort_keys=True)


def _empty_ledger() -> dict[str, Any]:
    return {
        "graph": {"nodes": {}, "children": {}},
        "revoked_reasons": {},
        "audit_log": [],
    }


_TABLES = {
    "assignments.parquet": ASSIGNMENTS_SCHEMA,
    "observations.parquet": OBSERVATIONS_SCHEMA,
    "context.parquet": CONTEXT_SCHEMA,
    "labels.parquet": LABELS_SCHEMA,
    "splits.parquet": SPLITS_SCHEMA,
}
_LEDGER = "withdrawal_ledger.json"
_FORMAT = 2  # 1 was v0.1.0, which stored pickled models and incomplete lineage


class RunBundle:
    """Reads and writes a `.hb` study directory.

    Every file is recorded with its checksum in `manifest.json` and checked when it is read. That
    catches accidents and stale files. It does not stop someone who also edits the manifest.
    """

    def __init__(self, path: str | Path) -> None:
        self.root = Path(path)

    @property
    def manifest_path(self) -> Path:
        return self.root / "manifest.json"

    @property
    def study_toml_path(self) -> Path:
        return self.root / "study.toml"

    @property
    def assignments_path(self) -> Path:
        return self.root / "assignments.parquet"

    @property
    def observations_path(self) -> Path:
        return self.root / "observations.parquet"

    @property
    def context_path(self) -> Path:
        return self.root / "context.parquet"

    @property
    def labels_path(self) -> Path:
        return self.root / "labels.parquet"

    @property
    def splits_path(self) -> Path:
        return self.root / "splits.parquet"

    @property
    def ledger_path(self) -> Path:
        return self.root / "withdrawal_ledger.json"

    @property
    def model_dir(self) -> Path:
        return self.root / "model"

    @property
    def report_dir(self) -> Path:
        return self.root / "report"

    @staticmethod
    def check_is_free(path: Path) -> None:
        """Refuses a place that holds anything, so that a new study never replaces a file."""
        if (path / "manifest.json").exists():
            raise ValueError(f"{path} already holds a study; choose another path")
        if path.exists() and (not path.is_dir() or any(path.iterdir())):
            raise ValueError(f"{path} already exists and is not an empty folder")

    @classmethod
    def init(
        cls,
        path: str | Path,
        study_toml_text: str,
        *,
        study_revision: str = "rev-01",
        owner: str = "local-researcher",
        scope: str = "research_only",
    ) -> RunBundle:
        """Creates a new `.hb` directory after validating `study.toml` through Rust `anor`."""
        cfg = _check_supported(parse_study_toml(study_toml_text))
        bundle = cls(path)
        cls.check_is_free(bundle.root)
        bundle.root.mkdir(parents=True, exist_ok=True)
        bundle.model_dir.mkdir(exist_ok=True)
        bundle.report_dir.mkdir(exist_ok=True)
        bundle.study_toml_path.write_text(study_toml_text, encoding="utf-8")

        manifest = {
            "schema_version": _FORMAT,
            "study_revision": study_revision,
            "study_sha256": sha256_hex(study_toml_text.encode("utf-8")),
            "input_snapshot_sha256": "",
            "extractor_versions": {
                "halbrand_core": core_version(),
                "gil": descriptor_for_view("counts_v1")["revision"],
            },
            "seed": cfg["seed"],
            "scope": scope,
            "owner": owner,
            "created_at": _now(),
            "retention_days": cfg["privacy"]["retention_days"],
            "allowed_outputs": ["plan", "audit", "model", "report"],
            "view_descriptors": {},
            "artifact_checksums": {},
            "splits_made_with": None,
            "test_set_openings": [],
        }
        bundle.write_manifest(manifest)
        bundle.write_ledger(_empty_ledger())
        return bundle

    def read_study_config(self) -> dict[str, Any]:
        text = self.study_toml_path.read_text(encoding="utf-8")
        if sha256_hex(text.encode("utf-8")) != self.read_manifest()["study_sha256"]:
            raise ValueError("study.toml has changed since the last plan; run plan again to use it")
        return parse_study_toml(text)

    @contextmanager
    def accepting_study_toml(self) -> Iterator[None]:
        """Accepts the current study.toml for later steps, unless the work inside fails."""
        text = self.study_toml_path.read_text(encoding="utf-8")
        cfg = _check_supported(parse_study_toml(text))
        stored = self._read("observations.parquet")
        if stored is not None:
            clocks = pq.read_table(pa.BufferReader(stored), columns=["clock_domain"])
            _check_clocks(set(clocks["clock_domain"].unique().to_pylist()), cfg)
        manifest = self.read_manifest()
        accepted = {
            "study_sha256": sha256_hex(text.encode("utf-8")),
            "seed": cfg["seed"],
            "retention_days": cfg["privacy"]["retention_days"],
        }
        earlier = {field: manifest[field] for field in accepted}
        self.write_manifest({**manifest, **accepted})
        try:
            yield
        except BaseException:
            self.write_manifest({**self.read_manifest(), **earlier})
            raise

    def _read(self, name: str) -> bytes | None:
        """Returns a file's bytes after checking them, or None if it was never written."""
        path = self.root / name
        recorded = self.read_manifest()["artifact_checksums"].get(name)
        if recorded is None:
            if path.exists():
                raise ValueError(f"{name} is not recorded in manifest.json; write it with Halbrand")
            return None
        if not path.exists():
            raise ValueError(f"{name} is recorded in manifest.json but the file is missing")
        data = path.read_bytes()
        if sha256_hex(data) != recorded:
            raise ValueError(
                f"{name} does not match its checksum in manifest.json: it was changed or damaged "
                "after Halbrand wrote it"
            )
        return data

    def _write(self, name: str, data: bytes) -> Path:
        path = self.root / name
        path.parent.mkdir(exist_ok=True)
        path.write_bytes(data)
        manifest = self.read_manifest()
        manifest["artifact_checksums"][name] = sha256_hex(data)
        self._save_manifest(manifest)
        return path

    def _delete(self, name: str) -> None:
        (self.root / name).unlink(missing_ok=True)
        manifest = self.read_manifest()
        manifest["artifact_checksums"].pop(name, None)
        self._save_manifest(manifest)

    def _save_manifest(self, manifest: dict[str, Any]) -> None:
        checksums = manifest["artifact_checksums"]
        tables = [f"{name}:{checksums[name]}" for name in sorted(checksums) if name in _TABLES]
        manifest["input_snapshot_sha256"] = sha256_hex("|".join(tables).encode("utf-8"))
        self.write_manifest(manifest)

    def _write_table(self, name: str, rows: list[dict[str, Any]]) -> None:
        sink = pa.BufferOutputStream()
        pq.write_table(pa.Table.from_pylist(rows, schema=_TABLES[name]), sink)
        self._write(name, sink.getvalue().to_pybytes())

    def _read_table(self, name: str) -> list[dict[str, Any]]:
        data = self._read(name)
        if data is None:
            return []
        # Columns added since the file was written read as empty.
        empty = dict.fromkeys(_TABLES[name].names)
        return [{**empty, **row} for row in pq.read_table(pa.BufferReader(data)).to_pylist()]

    def _write_json(self, name: str, payload: Any) -> Path:
        text = json.dumps(payload, indent=2, sort_keys=True) + "\n"
        return self._write(name, text.encode("utf-8"))

    def _read_json(self, name: str) -> dict[str, Any]:
        data = self._read(name)
        if data is None:
            raise ValueError(f"{name} has not been written yet")
        value = json.loads(data)
        if not isinstance(value, dict):
            raise ValueError(f"{name} does not hold a JSON object")
        return value

    def read_manifest(self) -> dict[str, Any]:
        manifest = json.loads(self.manifest_path.read_text(encoding="utf-8"))
        if manifest["schema_version"] != _FORMAT:
            raise ValueError(
                f"{self.root} uses bundle format {manifest['schema_version']}, but this version "
                f"of Halbrand reads format {_FORMAT}; create the study again from your own records"
            )
        return {"created_at": None, "splits_made_with": None, **manifest}

    def write_manifest(self, manifest: dict[str, Any]) -> None:
        self.manifest_path.write_text(
            json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )

    def read_ledger(self) -> dict[str, Any]:
        return self._read_json(_LEDGER)

    def write_ledger(self, ledger: dict[str, Any]) -> None:
        self._write_json(_LEDGER, ledger)

    def register_lineage(
        self, artifact_id: str, kind: str, parents: Iterable[str] | None = None
    ) -> None:
        """Records what an artifact was made from, replacing any earlier record of it."""
        artifact = (artifact_id, kind, sorted(set(parents or ())))
        self.write_ledger(register_artifacts(self.read_ledger(), [artifact]))

    def revoke_record(self, record_id: str, reason: str) -> dict[str, Any]:
        """Withdraws a trial or participant, along with everything made from it."""
        ledger = self.read_ledger()
        nodes = ledger["graph"]["nodes"]
        sources = []
        for a in self.read_assignments():
            parents = [a["participant_id"]] if a["participant_id"] else []
            node = nodes.get(a["trial_id"])
            if node is None or (not node["revoked"] and node["parents"] != parents):
                sources.append((a["trial_id"], "trial", parents))
        ledger = register_artifacts(ledger, sources)
        graph = ledger["graph"]
        if record_id not in graph["nodes"] and record_id not in graph["children"]:
            raise ValueError(f"no trial, participant or artifact called '{record_id}'")
        out = apply_withdrawal(ledger, record_id, reason)
        self.write_ledger(out["ledger"])
        impact: dict[str, Any] = out["impact"]
        return impact

    def ensure_permitted(self, record_or_artifact_id: str) -> bool:
        return ensure_record_permitted(self.read_ledger(), record_or_artifact_id)

    def withdrawn_trials(self) -> set[str]:
        """Trials that were withdrawn themselves or belong to a withdrawn participant."""
        ledger = self.read_ledger()
        withdrawn = set(ledger["revoked_reasons"])
        withdrawn |= {i for i, node in ledger["graph"]["nodes"].items() if node["revoked"]}
        return {
            a["trial_id"]
            for a in self.read_assignments()
            if a["trial_id"] in withdrawn or a["participant_id"] in withdrawn
        }

    def delete_withdrawn(self) -> dict[str, Any]:
        """Deletes withdrawn trials' data, and the models and reports made from them.

        The assignment and split tables keep a row per trial, so its block still counts as
        incomplete, but nothing says whose trial it was. This cannot be undone.
        """
        gone = self.withdrawn_trials()
        recorded = self.read_manifest()["artifact_checksums"]
        nodes = self.read_ledger()["graph"]["nodes"]
        revoked = [i for i, node in nodes.items() if node["revoked"]]
        files = {i: name for i in revoked for name in (i, f"{i}.json") if name in recorded}

        redacted = {"participant_id": None, "terminal_status": "interrupted", "reason": "withdrawn"}
        self._write_table(
            "assignments.parquet",
            [{**a, **redacted} if a["trial_id"] in gone else a for a in self.read_assignments()],
        )
        for name in ("observations.parquet", "context.parquet", "labels.parquet"):
            if name in recorded:
                kept = [r for r in self._read_table(name) if r["trial_id"] not in gone]
                self._write_table(name, kept)
        for name in files.values():
            self._delete(name)

        ledger = self.read_ledger()
        ledger["audit_log"].append(
            {
                "record_id": "*",
                "reason": "delete_withdrawn",
                "affected_artifacts": sorted(files),
                "action": f"deleted_data_of_{len(gone)}_trials",
            }
        )
        self.write_ledger(ledger)
        return {"trials": len(gone), "artifacts": sorted(files)}

    def write_model(self, name: str, payload: dict[str, Any]) -> str:
        """Stores a model as JSON and returns its path inside the bundle."""
        path = f"model/{name}.json"
        self._write_json(path, payload)
        return path

    def read_model(self, name: str) -> dict[str, Any]:
        self.ensure_permitted(f"model/{name}")
        return self._read_json(f"model/{name}.json")

    def record_test_opening(self, model_names: Iterable[str]) -> dict[str, int]:
        """Logs one look at the test set, and counts the looks taken for other models."""
        manifest = self.read_manifest()
        checksums = manifest["artifact_checksums"]
        models = {name: checksums[f"model/{name}.json"] for name in model_names}
        earlier = manifest["test_set_openings"]
        others = {sha for opening in earlier for sha in opening["models"].values()}
        manifest["test_set_openings"] = [*earlier, {"opened_at": _now(), "models": models}]
        self.write_manifest(manifest)
        return {
            "times_opened": len(earlier) + 1,
            "other_models_tested_before": len(others - set(models.values())),
        }

    def write_assignments(self, records: list[dict[str, Any]]) -> None:
        _reject_unknown_fields("assignment", records, set(ASSIGNMENTS_SCHEMA.names))
        rows = [
            {
                "trial_id": r["trial_id"],
                "block_id": r["block_id"],
                "planned_role": r["planned_role"],
                "source_revision": r.get("source_revision", "v1"),
                "started_ms": int(r.get("started_ms", 0)),
                "terminal_status": r.get("terminal_status", "completed"),
                "reason": r.get("reason"),
                "participant_id": r.get("participant_id"),
                "dropped_events": int(r.get("dropped_events") or 0),
            }
            for r in records
        ]
        validate_assignments(rows)
        self._write_table("assignments.parquet", rows)

    def read_assignments(self) -> list[dict[str, Any]]:
        return self._read_table("assignments.parquet")

    def write_observations(self, records: list[dict[str, Any]]) -> None:
        known = {*OBSERVATIONS_SCHEMA.names, "quality_flags"} - {"quality_flags_json"}
        _reject_unknown_fields("observation", records, known)
        if any(r.get("clock_domain") == "device_monotonic" for r in records):
            raise ValueError(
                "device_monotonic times cannot be compared with a server cutoff; convert each "
                "batch with halbrand.to_server_clock, which marks it as 'mapped_cross_clock'"
            )
        cfg = self.read_study_config()
        default_clock = "step_order" if cfg["cutoffs_steps"] else "service_availability"
        _check_clocks({r.get("clock_domain", default_clock) for r in records}, cfg)
        rows = [
            {
                "trial_id": r["trial_id"],
                "stream_id": r.get("stream_id", "main"),
                "seq": int(r["seq"]),
                "event_kind": r["event_kind"],
                "occurred_ms": int(r["occurred_ms"]),
                "available_ms": int(r["available_ms"]),
                "device_ms": r.get("device_ms"),
                "clock_domain": r.get("clock_domain", default_clock),
                "unit": r.get("unit", "count"),
                "value": r.get("value"),
                "dx": r.get("dx"),
                "dy": r.get("dy"),
                "segment_id": int(r.get("segment_id", 0)),
                "input_mode": r.get("input_mode", "programmatic"),
                "quality_flags_json": json.dumps(r.get("quality_flags", [])),
                "revision": int(r.get("revision", 1)),
            }
            for r in records
        ]
        self._write_table("observations.parquet", rows)

    def read_observations(self) -> list[dict[str, Any]]:
        raw = self._read_table("observations.parquet")
        out = []
        for r in raw:
            flags = json.loads(r.pop("quality_flags_json") or "[]")
            r["quality_flags"] = flags
            out.append(r)
        return out

    def write_context(self, records: list[dict[str, Any]]) -> None:
        rows = [
            {
                "trial_id": r["trial_id"],
                "task_lineage": r["task_lineage"],
                "application_family": r.get("application_family", "default"),
                "runner": r["runner"],
                "input_mode": r.get("input_mode", "programmatic"),
                "condition": r.get("condition", "default"),
                "platform": r.get("platform", ""),
                "protocol": r.get("protocol", ""),
                "source_granularity": r.get("source_granularity", "event_stream"),
                "factors_json": _factors(r),
            }
            for r in records
        ]
        self._write_table("context.parquet", rows)

    def read_context(self) -> list[dict[str, Any]]:
        rows = self._read_table("context.parquet")
        return [{**r, **json.loads(r.pop("factors_json") or "{}")} for r in rows]

    def write_labels(
        self,
        records: list[dict[str, Any]],
        *,
        allow_inferred: bool = False,
        allow_self_declared: bool = False,
    ) -> None:
        """Stores which agent made each trial. Labels nobody verified need an explicit opt-in."""
        _reject_unknown_fields("label", records, set(LABELS_SCHEMA.names))
        normalized = [
            {
                "trial_id": r["trial_id"],
                "interval_start_ms": int(r.get("interval_start_ms", 0)),
                "interval_end_ms": int(r.get("interval_end_ms", 0)),
                "target": r["target"],
                "source": r.get("source", "verified_lab"),
                "confidence": float(r.get("confidence", 1.0)),
                "segment_id": r.get("segment_id"),
            }
            for r in records
        ]
        validate_labels(
            normalized, allow_inferred=allow_inferred, allow_self_declared=allow_self_declared
        )
        self._write_table("labels.parquet", normalized)

    def read_labels(self) -> list[dict[str, Any]]:
        return self._read_table("labels.parquet")

    def write_splits(
        self, records: list[dict[str, Any]], *, made_with: dict[str, Any] | None = None
    ) -> None:
        """Stores the splits. `made_with` holds the settings that produced them, if any did."""
        verify_disjoint_splits(records)
        rows = [
            {
                "trial_id": r["trial_id"],
                "group_id": r["group_id"],
                "role": r["role"],
                "excluded_reason": r.get("excluded_reason"),
            }
            for r in records
        ]
        self._write_table("splits.parquet", rows)
        self.write_manifest({**self.read_manifest(), "splits_made_with": made_with})

    def read_splits(self) -> list[dict[str, Any]]:
        return self._read_table("splits.parquet")

    def write_report(
        self, name: str, payload: dict[str, Any], *, sources: Iterable[str] = ()
    ) -> Path:
        """Stores a report along with the trials and models it was made from."""
        path = self._write_json(f"report/{name}", payload)
        self.register_lineage(f"report/{name}", "report", sources)
        return path

    def read_report(self, name: str) -> dict[str, Any]:
        self.ensure_permitted(f"report/{name}")
        return self._read_json(f"report/{name}")

    def has_report(self, name: str) -> bool:
        return f"report/{name}" in self.read_manifest()["artifact_checksums"]
