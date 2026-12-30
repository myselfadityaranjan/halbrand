"""Why agents can be named in each of two harnesses, but not in both with one rule.

Agents A and B and a stranger C each did three things on two tasks. A task counts if A and B get
their right names in it. For each number of tasks, the solver finds how often the stranger must be
given a name by mistake, whatever the rule.
"""

from __future__ import annotations

from collections import defaultdict

import halbrand as hb
from halbrand.niniel import east_west_panel

Key = str | None


def fewest_mistakes(keys: dict[str, Key], runners: str) -> list[int]:
    """The fewest runs of the stranger that get a name if 0, 1 or 2 tasks have to count."""
    tasks: dict[str, list[tuple[Key, str]]] = defaultdict(list)
    strangers: dict[str, Key] = {}
    for trial, key in keys.items():
        task, agent, runner = trial.split("/")
        if runner not in runners:
            continue
        if agent == "C":
            strangers[trial] = key
        else:
            tasks[task].append((key, agent))
    return [point["minimum"] for point in hb.compute_frontier(dict(tasks), strangers)["curve"]]


def main() -> None:
    panel = east_west_panel()
    events: dict[str, list[dict]] = defaultdict(list)
    for event in panel["observations"]:
        events[event["trial_id"]].append(event)
    trials = [{"trial_id": trial, "observations": of_trial} for trial, of_trial in events.items()]

    print("Fewest mistakes for 0, 1 and 2 tasks\n")
    print("What the rule sees          only X      only Y      both")
    for cutoff in (450, 800):
        for view in ("counts_v1", "order_v1"):
            options = {"vocabulary": panel["vocabulary"]}
            seen = hb.replay_and_extract_batch(trials, cutoff, view, options=options)
            keys = {trial["trial_id"]: trial["view"]["exact_key"] for trial in seen}
            curves = [str(fewest_mistakes(keys, runners)) for runners in ("X", "Y", "XY")]
            print(f"  {view:10s} at {cutoff} ms   {'   '.join(curves)}")
    print("\nAt 450 ms, each harness has a task that costs nothing, but not the same one.")
    print("At 800 ms, the order of the actions tells all three apart.")


if __name__ == "__main__":
    main()
