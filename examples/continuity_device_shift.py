"""Blueprint pp. 22 & 37 worked example: 1-to-1 enrolled continuity and device shift."""

from __future__ import annotations

import halbrand as hb
from halbrand.hollin import (
    ContinuityComparison,
    evaluate_continuity_cohort,
    select_continuity_threshold,
)
from halbrand.niniel import companion_continuity_cohort


def main() -> None:
    cohort = companion_continuity_cohort(people_per_cohort=30, min_samples=3, shift=6)
    gap = hb.profile_threshold_gap(
        cohort["gap_genuine"],
        cohort["gap_nonmates"],
        assigned_pairs=cohort["assigned_pairs"],
        assigned_nonmates=cohort["assigned_nonmates"],
        targets=[1, 3, 9, 14, 20, 27],
    )
    print("Lookup vs Monotone Threshold Gap (27 eligible pairs, 54 nonmates):")
    for row in gap["comparison"]:
        print(
            f"  target={row['target']:2d} | best_lookup={row['best_lookup']:2d} "
            f"| threshold_fm={row['threshold_false_matches']:2d} "
            f"(cutoff={row['smallest_threshold']})"
        )

    def wrap(items: list[tuple[bool, int | None]]) -> list[ContinuityComparison]:
        return [
            ContinuityComparison(
                reference_id=f"p-{i}",
                is_genuine=mate,
                state="issued" if d is not None else "insufficient",
                distance=float(d) if d is not None else None,
                consistent=None,
                overlap_count=1 if d is not None else 0,
                reason="ok" if d is not None else "sparse",
            )
            for i, (mate, d) in enumerate(items)
        ]

    thresh = select_continuity_threshold(wrap(cohort["dev_familiar"]), max_false_match_rate=0.05)
    assert thresh is not None
    fam = evaluate_continuity_cohort(wrap(cohort["eval_familiar"]), thresh)
    shf = evaluate_continuity_cohort(wrap(cohort["eval_shifted"]), thresh)
    print(f"\nFrozen threshold = {thresh}")
    print(f"  Familiar cohort: {fam['mate']['matches']}/{fam['mate']['scored']} genuine matches")
    print(f"  Shifted  cohort: {shf['mate']['matches']}/{shf['mate']['scored']} genuine matches")


if __name__ == "__main__":
    main()
