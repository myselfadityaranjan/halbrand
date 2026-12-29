"""Blueprint pp. 19-21 worked example: East/West cross-runner conflict and one-bit resolution."""

from __future__ import annotations

from collections import defaultdict

import halbrand as hb
from halbrand.niniel import east_west_panel


def main() -> None:
    panel = east_west_panel()
    obs_by_t: dict[str, list[dict]] = defaultdict(list)
    for o in panel["observations"]:
        obs_by_t[o["trial_id"]].append(o)
    labels = {lbl["trial_id"]: lbl["target"] for lbl in panel["labels"]}
    opts = {
        "vocabulary": panel["vocabulary"],
        "bit_target_kind": "R",
        "min_timing_pairs": 2,
        "min_path_actions": 2,
        "scroll_burst_pause_ms": 500,
        "allowed_typing_modes": ["mouse_keyboard"],
        "allowed_pointer_modes": ["mouse_keyboard", "programmatic"],
    }
    payload = [
        {"trial_id": a["trial_id"], "observations": obs_by_t[a["trial_id"]]}
        for a in panel["assignments"]
    ]

    print("HALBRAND / East-West Feasibility Frontier (Minimum outsider false names)")
    for cutoff in (450, 800):
        for view in ("counts_v1", "counts_bit_v1", "order_v1"):
            extracted = hb.replay_and_extract_batch(payload, cutoff, view, options=opts)
            fmap = {x["trial_id"]: x["view"]["exact_key"] for x in extracted}
            groups: dict[str, list[tuple[str, str]]] = defaultdict(list)
            outsiders: dict[str, str] = {}
            for a in panel["assignments"]:
                tid = a["trial_id"]
                if a["planned_role"] == "outsider":
                    outsiders[tid] = fmap[tid]
                else:
                    groups[a["block_id"]].append((fmap[tid], labels[tid]))
            res = hb.compute_frontier(dict(groups), outsiders)
            curve = [pt["minimum"] for pt in res["curve"]]
            print(f"  {view:14s} @ {cutoff} ms -> {curve}")


if __name__ == "__main__":
    main()
