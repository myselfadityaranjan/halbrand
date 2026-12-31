"""Experimental: is a later session still the same person, even on another device?

All people here are made up. Two things are measured: the time between keys and how straight the
pointer moves. A new device makes everybody's keys 25 ms slower.
"""

from __future__ import annotations

import random
from collections.abc import Iterator

import halbrand as hb
from halbrand.continuity import (
    ContinuityComparison,
    RobustContinuityComparator,
    evaluate_continuity_cohort,
    select_continuity_threshold,
)
from halbrand.demo import companion_continuity_cohort

FEATURES = {"feature_names": ["key_gap", "path_efficiency"], "units": ["milliseconds", "ratio"]}
ALL_VALID = [[True, True]] * 6
Session = list[list[float]]


class Person:
    def __init__(self, rng: random.Random) -> None:
        self.rng, self.gap, self.path = rng, rng.gauss(180, 40), rng.uniform(0.4, 0.95)

    def session(self, slower: float = 0) -> Session:
        """Six samples, which differ a little even for the same person."""
        gauss = self.rng.gauss
        return [[gauss(self.gap + slower, 10), gauss(self.path, 0.02)] for _ in ALL_VALID]


def compare_all(
    comparator: RobustContinuityComparator, people: list[Person], slower: float = 0
) -> Iterator[ContinuityComparison]:
    """Compares everybody with their own profile and with that of one other person."""
    for i, person in enumerate(people):
        profile = comparator.enroll(f"person {i}", person.session(), ALL_VALID, **FEATURES)
        for other in (person, people[i - 1]):
            yield comparator.compare(
                profile, other.session(slower), ALL_VALID, is_genuine=other is person, **FEATURES
            )


def main() -> None:
    rng = random.Random(111)
    population, development, test = ([Person(rng) for _ in range(100)] for _ in range(3))

    # Three groups with nobody in common: one for the scales, one for the threshold, one to test.
    samples = [(i, row) for i, person in enumerate(population) for row in person.session()]
    comparator = RobustContinuityComparator().fit_population(
        [row for _, row in samples],
        [[True, True]] * len(samples),
        **FEATURES,
        people=[i for i, _ in samples],
    )
    threshold = select_continuity_threshold(compare_all(comparator, development))
    if threshold is None:
        raise SystemExit("No threshold tells these people apart.")

    print("When the threshold was chosen, it let at most 5% of strangers in. On other people:\n")
    for device, slower in (("same device", 0), ("new device", 25)):
        report = evaluate_continuity_cohort(compare_all(comparator, test, slower), threshold)
        for who, rate in (
            ("strangers let in", "false_match"),
            ("people locked out", "false_nonmatch"),
        ):
            low, high = report[f"{rate}_interval"]
            share = report[f"{rate}_rate"]
            print(f"  {device:12s} {who:18s} {share:4.0%}  (95% interval: {low:.0%} to {high:.0%})")

    # Would another threshold help? Compare the best threshold with the best rule of any kind that
    # reads the same distances.
    cohort = companion_continuity_cohort()
    gap = hb.profile_threshold_gap(
        cohort["gap_genuine"],
        cohort["gap_nonmates"],
        assigned_pairs=cohort["assigned_pairs"],
        assigned_nonmates=cohort["assigned_nonmates"],
        targets=[9, 20],
    )
    print("\nIn another made-up group, to recognise people on both of their devices:\n")
    for row in gap["comparison"]:
        print(
            f"  {row['target']:2d} people: a threshold lets {row['threshold_false_matches']} "
            f"strangers in, and no rule fewer than {row['best_lookup']}"
        )


if __name__ == "__main__":
    main()
