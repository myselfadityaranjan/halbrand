# Concepts & Two-Clock Replay

## Five Distinct Attribution Questions

A single "identity confidence" score obscures which hypothesis is actually supported by behavioral telemetry. Halbrand separates five distinct claim levels (`anor::ClaimLevel`):

| Level | Claim | Ground Truth Required | Valid Output |
| --- | --- | --- | --- |
| 1 | `operator_mode` | Opt-in human sessions, instrumented agent runs, labeled handoffs | Automation-like, human-like, mixed, or insufficient |
| 2 | `runner` | Automation software and version recorded by the experiment controller | Runner consistency only; underlying model remains unresolved |
| 3 | `model_family` | Verified assignments across runners, task classes, and conditions | Family label only when family-level crossed evaluation passes |
| 4 | `model_release` | Fixed candidate set, exact release provenance, independently varied factors, absent candidates | Versioned name, `abstain`, `insufficient`, or `unsupported` |
| 5 | `enrolled_continuity` | One consenting participant's earlier enrollment reference and later probe | Consistent, inconsistent, or inconclusive for that single reference |

A study can run with `model_family` or `model_release`. The claim is your own statement about what the names of the agents stand for. Halbrand repeats it in every result and does not check it. A study with one of the other claims is refused: `enrolled_continuity` has its own functions in `halbrand.hollin`, and nothing in Halbrand answers the first two questions yet.

## Two-Clock Visibility Contract (`ithil`)

Offline logs contain both when an event occurred (`occurred_ms`) and when it became usable by the scoring service (`available_ms`). Replaying by `occurred_ms` leaks future telemetry into training.

`halbrand-ithil` enforces:

1. **Strict causality**: Every observation must satisfy `0 <= occurred_ms <= available_ms`.
2. **Service-availability cutoffs**: Replay at `cutoff_ms` retains only observations with `available_ms <= cutoff_ms` and records `late_excluded_events`.
3. **Revision isolation**: Late corrections carrying a higher `revision` are applied only at cutoffs greater than or equal to the correction's `available_ms`.
4. **Duplicate quarantine**: An event sent more than once keeps its first arrival. If the newest revision of an event has conflicting versions, it is either quarantined (marking `AssessmentState::Degraded`) or rejected in fail-fast mode. A later revision settles the conflict.
5. **Gap & privacy segmentation**: Missing sequence numbers, flags such as `privacy_boundary`, and a new `segment_id` split a stream, so that no feature is measured across a place where something may be missing. Each cut is reported under `gaps`, if later events follow it. [What each view measures](features.md#where-a-recording-is-cut) lists them all.

The result depends only on which records arrived by the cutoff. Their input order does not matter, and neither does anything that arrives later, even a malformed record.

## Explicit Silence States

A blank score never implies rejection. Every Halbrand assessment carries an explicit `AssessmentState`:

- `issued`: Passed frozen compatibility, evidence, and calibration gates.
- `abstain`: Evidence was usable, but ambiguous or out-of-distribution.
- `insufficient`: Required evidence had not arrived by `cutoff_ms` or lacked minimum overlap.
- `unsupported`: Input modality, telemetry granularity (`summary_only`), or feature schema is outside tested scope.
- `degraded`: Upstream ingestion queue saturated or conflicting duplicates were quarantined.
