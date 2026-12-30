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


def _empty_ledger() -> dict[str, Any]:
    return {
        "graph": {"nodes": {}, "children": {}},
        "revoked_reasons": {},
        "audit_log": [],
    }


class RunBundle:
    """Manages an inspectable `.hb` study bundle directory with strict trust boundaries."""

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
        cfg = parse_study_toml(study_toml_text)
        bundle = cls(path)
        bundle.root.mkdir(parents=True, exist_ok=True)
        bundle.model_dir.mkdir(exist_ok=True)
        bundle.report_dir.mkdir(exist_ok=True)
        bundle.study_toml_path.write_text(study_toml_text, encoding="utf-8")

        manifest = {
            "schema_version": 1,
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
            "retention_days": cfg["privacy"]["retention_days"],
            "allowed_outputs": ["plan", "audit", "model", "report"],
            "view_descriptors": {},
            "artifact_checksums": {},
        }
        bundle.write_manifest(manifest)
        if not bundle.ledger_path.exists():
            bundle.write_ledger(_empty_ledger())
        return bundle

    def read_study_config(self) -> dict[str, Any]:
        return parse_study_toml(self.study_toml_path.read_text(encoding="utf-8"))

    def read_manifest(self) -> dict[str, Any]:
        return json.loads(self.manifest_path.read_text(encoding="utf-8"))

    def write_manifest(self, manifest: dict[str, Any]) -> None:
        self.manifest_path.write_text(
            json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )

    def read_ledger(self) -> dict[str, Any]:
        if not self.ledger_path.exists():
            return _empty_ledger()
        return json.loads(self.ledger_path.read_text(encoding="utf-8"))

    def write_ledger(self, ledger: dict[str, Any]) -> None:
        self.ledger_path.write_text(
            json.dumps(ledger, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )

    def register_lineage(
        self, artifact_id: str, kind: str, parents: list[str] | None = None
    ) -> None:
        ledger = self.read_ledger()
        graph = ledger.setdefault("graph", {"nodes": {}, "children": {}})
        parent_list = list(parents or [])
        graph["nodes"][artifact_id] = {
            "artifact_id": artifact_id,
            "kind": kind,
            "parents": parent_list,
            "revoked": False,
        }
        for p in parent_list:
            children = graph["children"].setdefault(p, [])
            if artifact_id not in children:
                children.append(artifact_id)
                children.sort()
        self.write_ledger(ledger)

    def revoke_record(self, record_id: str, reason: str) -> dict[str, Any]:
        """Revokes a trial or participant ID via Rust `anor`, tainting downstream artifacts."""
        ledger = self.read_ledger()
        out = apply_withdrawal(ledger, record_id, reason)
        self.write_ledger(out["ledger"])
        return out["impact"]

    def ensure_permitted(self, record_or_artifact_id: str) -> bool:
        return ensure_record_permitted(self.read_ledger(), record_or_artifact_id)

    def write_assignments(self, records: list[dict[str, Any]]) -> None:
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
            }
            for r in records
        ]
        validate_assignments(rows)
        table = pa.Table.from_pylist(rows, schema=ASSIGNMENTS_SCHEMA)
        pq.write_table(table, self.assignments_path)
        self._update_checksum("assignments.parquet", self.assignments_path)

    def read_assignments(self) -> list[dict[str, Any]]:
        if not self.assignments_path.exists():
            return []
        return pq.read_table(self.assignments_path).to_pylist()

    def write_observations(self, records: list[dict[str, Any]]) -> None:
        rows = [
            {
                "trial_id": r["trial_id"],
                "stream_id": r.get("stream_id", "main"),
                "seq": int(r["seq"]),
                "event_kind": r["event_kind"],
                "occurred_ms": int(r["occurred_ms"]),
                "available_ms": int(r["available_ms"]),
                "clock_domain": r.get("clock_domain", "service_availability"),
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
        table = pa.Table.from_pylist(rows, schema=OBSERVATIONS_SCHEMA)
        pq.write_table(table, self.observations_path)
        self._update_checksum("observations.parquet", self.observations_path)

    def read_observations(self) -> list[dict[str, Any]]:
        if not self.observations_path.exists():
            return []
        raw = pq.read_table(self.observations_path).to_pylist()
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
            }
            for r in records
        ]
        table = pa.Table.from_pylist(rows, schema=CONTEXT_SCHEMA)
        pq.write_table(table, self.context_path)
        self._update_checksum("context.parquet", self.context_path)

    def read_context(self) -> list[dict[str, Any]]:
        if not self.context_path.exists():
            return []
        return pq.read_table(self.context_path).to_pylist()

    def write_labels(
        self, records: list[dict[str, Any]], *, allow_inferred: bool = False
    ) -> None:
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
        validate_labels(normalized, allow_inferred=allow_inferred)
        table = pa.Table.from_pylist(normalized, schema=LABELS_SCHEMA)
        pq.write_table(table, self.labels_path)
        self._update_checksum("labels.parquet", self.labels_path)

    def read_labels(self) -> list[dict[str, Any]]:
        if not self.labels_path.exists():
            return []
        return pq.read_table(self.labels_path).to_pylist()

    def write_splits(self, records: list[dict[str, Any]]) -> None:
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
        table = pa.Table.from_pylist(rows, schema=SPLITS_SCHEMA)
        pq.write_table(table, self.splits_path)
        self._update_checksum("splits.parquet", self.splits_path)

    def read_splits(self) -> list[dict[str, Any]]:
        if not self.splits_path.exists():
            return []
        return pq.read_table(self.splits_path).to_pylist()

    def write_report(self, name: str, payload: dict[str, Any]) -> Path:
        self.report_dir.mkdir(exist_ok=True)
        out = self.report_dir / name
        out.write_text(json.dumps(payload, indent=2, sort_keys=True) + "\n", encoding="utf-8")
        self._update_checksum(f"report/{name}", out)
        return out

    def read_report(self, name: str) -> dict[str, Any]:
        return json.loads((self.report_dir / name).read_text(encoding="utf-8"))

    def _update_checksum(self, key: str, path: Path) -> None:
        if not self.manifest_path.exists():
            return
        manifest = self.read_manifest()
        digest = sha256_hex(path.read_bytes())
        manifest.setdefault("artifact_checksums", {})[key] = digest
        # Recompute snapshot hash over input tables
        input_parts = [
            f"{k}:{manifest['artifact_checksums'][k]}"
            for k in sorted(manifest["artifact_checksums"])
            if k.endswith(".parquet")
        ]
        manifest["input_snapshot_sha256"] = sha256_hex("|".join(input_parts).encode("utf-8"))
        self.write_manifest(manifest)
