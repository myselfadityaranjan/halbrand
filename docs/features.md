# What each view measures

A **view** turns the events of one run into a short list of numbers. This page says what every number means. The numbers describe behaviour only: names of actions, their order, their times, and how far things moved. They never contain text, code or paths.

A view sees only the events that had [arrived by the cutoff](concepts.md#the-two-clocks). Python and the browser package run the same code and give the same numbers, to the last digit.

## An example recording

The examples below all use this recording. Every event arrived at the moment it happened, came from a mouse or keyboard, and belongs to one stream. The setting `vocabulary` is `["read", "open"]`, and every other setting has its default.

| seq | event_kind | occurred_ms | value | dx | dy |
| --- | --- | --- | --- | --- | --- |
| 0 | read | 100 | | | |
| 1 | open | 220 | | | |
| 2 | point | 260 | | | |
| 3 | read | 290 | | | |
| 4 | scroll | 400 | 120 | | |
| 5 | scroll | 490 | 120 | | |
| 6 | scroll | 580 | -60 | | |
| 7 | key_press | 700 | | | |
| 8 | key_press | 780 | | | |
| 9 | key_press | 900 | | | |
| 10 | pointer_move | 1000 | | 3 | 0 |
| 11 | pointer_move | 1040 | | 0 | 4 |

The rows of each table are in the order of `values`, and the last column is the value for this recording.

## `counts_v1`

How often each action was used. This is the only view that works for a source without the order of events (`summary_only`).

| Name | Unit | What it measures | Example |
| --- | --- | --- | --- |
| `count_read` | count | How many events are named 'read'. | 2 |
| `count_open` | count | How many events are named 'open'. | 1 |
| `total_observed_events` | count | How many events there are, including those outside the vocabulary. | 12 |

There is one `count_` column for each name in the vocabulary. Without any event there is no result (`no_visible_events_at_cutoff`).

## `counts_bit_v1`

The counts, and whether the second event was a certain action. Use it to see whether a single early step already tells agents apart.

| Name | Unit | What it measures | Example |
| --- | --- | --- | --- |
| `count_read` | count | How many events are named 'read'. | 2 |
| `count_open` | count | How many events are named 'open'. | 1 |
| `total_observed_events` | count | How many events there are, including those outside the vocabulary. | 12 |
| `second_is_read` | boolean_flag | 1 if the second event is 'read', and 0 if it is another one. | 0 |

The setting `bit_target_kind` names the action. The last value is missing if there is no second event yet, if events before it were lost, or if recording was interrupted between the first two events. It is also missing if the run has more than one stream, because then nothing says which event came second.

## `order_v1`

Which action follows which.

| Name | Unit | What it measures | Example |
| --- | --- | --- | --- |
| `trans_read_to_read` | count | How often 'read' came right before 'read'. | 0 |
| `trans_read_to_open` | count | How often 'read' came right before 'open'. | 1 |
| `trans_open_to_read` | count | How often 'open' came right before 'read'. | 0 |
| `trans_open_to_open` | count | How often 'open' came right before 'open'. | 0 |
| `eligible_pair_count` | count | How many pairs of neighbouring events there are, including pairs outside the vocabulary. | 11 |

There is one `trans_` column for each ordered pair of names in the vocabulary, so 5 names give 25 columns. Two events are neighbours only if nothing is missing between them. If there is no pair at all, the `trans_` values are missing. Without any event there is no result (`insufficient_uninterrupted_actions`).

## `path_v1`

The same as `order_v1`, with two differences: `point` events are left out first, and the recording must be whole. A single gap anywhere means no result.

| Name | Unit | What it measures | Example |
| --- | --- | --- | --- |
| `trans_read_to_read` | count | How often 'read' came right before 'read', after leaving out 'point' events. | 0 |
| `trans_read_to_open` | count | How often 'read' came right before 'open', after leaving out 'point' events. | 1 |
| `trans_open_to_read` | count | How often 'open' came right before 'read', after leaving out 'point' events. | 1 |
| `trans_open_to_open` | count | How often 'open' came right before 'open', after leaving out 'point' events. | 0 |
| `eligible_pair_count` | count | How many pairs of neighbouring events there are, after leaving out 'point' events, including pairs outside the vocabulary. | 10 |

In the example, `open` and `read` are neighbours here but not in `order_v1`, because of the `point` between them. A recording with a gap, or with fewer than `min_path_actions` actions, has no result (`insufficient_uninterrupted_actions`).

## `timing_v1`

The pace of a run.

| Name | Unit | What it measures | Example |
| --- | --- | --- | --- |
| `median_gap_ms` | milliseconds | The median time from one event to the next. | 90 |
| `valid_pair_count` | count | How many times between events the median is taken over. | 11 |

Only times between neighbouring events count. If a clock ran backwards between two events, that time is left out. With fewer than `min_timing_pairs` times there is no result (`valid_pairs_0_below_min_2`).

## `pointer_v1`

How directly the pointer moves. It reads `pointer_move` events, whose `dx` and `dy` say how far the pointer moved.

| Name | Unit | What it measures | Example |
| --- | --- | --- | --- |
| `path_efficiency` | ratio | How direct the pointer paths are: the distance from start to end divided by the distance travelled, averaged over the paths. 1 is a straight line. | 0.714 |
| `valid_segment_count` | count | How many pointer paths the average is taken over. | 1 |

In the example the pointer travels 3 + 4 = 7 and ends up 5 away from where it began, and 5 / 7 is 0.714. A path runs until something is missing in the recording, or until a move from an input mode that is not in `allowed_pointer_modes`. A path in which nothing moved does not count, and a move without `dx` or `dy` is skipped. A move of more than 9,007,199,254,740,991 in one direction is refused as an error. Without any path there is no result (`no_nonzero_pointer_paths`, or `unsupported_pointer_input_mode` if there were moves from other modes).

## `scroll_v1`

How often scrolling changes direction. It reads `scroll` events, whose `value` is positive in one direction and negative in the other.

| Name | Unit | What it measures | Example |
| --- | --- | --- | --- |
| `reversal_fraction` | ratio | The share of neighbouring scrolls in a burst that go in opposite directions. | 0.5 |
| `valid_scroll_pair_count` | count | How many pairs of neighbouring scrolls in a burst the share is taken over. | 2 |

Two scrolls belong to one burst if at most `scroll_burst_pause_ms` passed between them. Other events may lie between them. A scroll that moved nothing is skipped, and a scroll whose input mode is `assisted` or `unknown` ends the burst. Without any pair there is no result (`single_or_zero_scroll_deltas_in_burst`, or `unsupported_scroll_input_mode` if there were scrolls from those modes).

## `typing_v1`

The rhythm of typing. It reads `key_press` events, which say that a key was pressed and never which one.

| Name | Unit | What it measures | Example |
| --- | --- | --- | --- |
| `median_key_gap_ms` | milliseconds | The median time from one key press to the next. | 100 |
| `valid_key_pair_count` | count | How many times between key presses the median is taken over. | 2 |

Nothing is measured across a key press flagged `automated_insert` or `composition_span`, because nobody typed it key by key, or across one from a mode that is not in `allowed_typing_modes`. With fewer than `min_timing_pairs` times there is no result (`valid_key_pairs_0_below_min_2`, or `unsupported_typing_input_mode` if there were key presses from other modes).

## `rhythm_v1`

Action shares, uninterrupted burst lengths, relative first-occurrence positions, and sequence entropies.

| Name | Unit | What it measures | Example |
| --- | --- | --- | --- |
| `share_read` | ratio | Share of visible events named 'read'. | 0.167 |
| `max_run_read` | count | Longest uninterrupted streak of 'read' events. | 1 |
| `first_pos_read` | ratio | Relative position of the first 'read' event, or 1 if absent. | 0 |
| `share_open` | ratio | Share of visible events named 'open'. | 0.083 |
| `max_run_open` | count | Longest uninterrupted streak of 'open' events. | 1 |
| `first_pos_open` | ratio | Relative position of the first 'open' event, or 1 if absent. | 0.091 |
| `action_entropy` | dimensionless | Shannon entropy in nats over observed action kinds. | 1.705 |
| `transition_entropy` | dimensionless | Shannon entropy in nats over uninterrupted neighbouring action pairs. | 2.146 |
| `mean_run_length` | ratio | Mean length of uninterrupted streaks of the same action kind. | 1.714 |
| `unique_action_count` | count | Number of distinct action kinds observed. | 6 |
| `total_observed_events` | count | How many events there are, including those outside the vocabulary. | 12 |

## `ngrams_v1`

Uninterrupted 3-event (trigram) motif counts within segments. Without any uninterrupted 3-event window there is no result (`no_valid_triples_in_segments`).

| Name | Unit | What it measures | Example |
| --- | --- | --- | --- |
| `trigram_read_read_read` | count | How often 'read', 'read', 'read' occurred in order without a gap. | 0 |
| `trigram_read_read_open` | count | How often 'read', 'read', 'open' occurred in order without a gap. | 0 |
| `trigram_read_open_read` | count | How often 'read', 'open', 'read' occurred in order without a gap. | 0 |
| `trigram_read_open_open` | count | How often 'read', 'open', 'open' occurred in order without a gap. | 0 |
| `trigram_open_read_read` | count | How often 'open', 'read', 'read' occurred in order without a gap. | 0 |
| `trigram_open_read_open` | count | How often 'open', 'read', 'open' occurred in order without a gap. | 0 |
| `trigram_open_open_read` | count | How often 'open', 'open', 'read' occurred in order without a gap. | 0 |
| `trigram_open_open_open` | count | How often 'open', 'open', 'open' occurred in order without a gap. | 0 |
| `eligible_triple_count` | count | How many uninterrupted triples of neighbouring events there are, including triples outside the vocabulary. | 10 |

## `trajectory_v1`

Action shares across four sequential quartiles of the visible prefix, capturing how behavior shifts from start to cutoff. With fewer than four visible events there is no result (`fewer_than_four_events`, or `no_visible_events_at_cutoff` when empty).

| Name | Unit | What it measures | Example |
| --- | --- | --- | --- |
| `q1_share_read` | ratio | Share of events in quartile 1 of the prefix named 'read'. | 0.333 |
| `q1_share_open` | ratio | Share of events in quartile 1 of the prefix named 'open'. | 0.333 |
| `q2_share_read` | ratio | Share of events in quartile 2 of the prefix named 'read'. | 0.333 |
| `q2_share_open` | ratio | Share of events in quartile 2 of the prefix named 'open'. | 0 |
| `q3_share_read` | ratio | Share of events in quartile 3 of the prefix named 'read'. | 0 |
| `q3_share_open` | ratio | Share of events in quartile 3 of the prefix named 'open'. | 0 |
| `q4_share_read` | ratio | Share of events in quartile 4 of the prefix named 'read'. | 0 |
| `q4_share_open` | ratio | Share of events in quartile 4 of the prefix named 'open'. | 0 |
| `total_observed_events` | count | How many events there are, including those outside the vocabulary. | 12 |

## Where a recording is cut

Nothing is measured across a place where something may be missing:

- a sequence number that is absent, or an event that arrived in conflicting versions
- an event flagged `privacy_boundary`, `privacy_interruption`, `collection_gap` or `segment_reset`
- a new `segment_id`

Each of these is listed under `gaps` in the replay, if later events follow it. The replay is the record of what was known at the cutoff, and [`replay_and_extract_batch`](#extracting-features-yourself) returns it. Events that arrived in conflicting versions are also listed under `quarantined`. Events in different streams are never neighbours either.

Lost events alone never make a result `degraded`, and events lost at the end of a recording do not even leave a gap. So count what your recorder loses, and store the number as [`dropped_events`](browser.md#lost-events) of the run. A study then neither trains on that run nor names it. If you extract features yourself, leave such runs out.

If the server [converted the times of a device](browser.md#times-of-the-device), the time between two events is taken from the device's own clock (`device_ms`), so it does not depend on how the recording was sent.

## What comes with the numbers

- **`validity_mask`** says which values may be used. A missing value is stored as 0, so always read the mask. In `counts_v1` a 0 that is valid means "never happened".
- **`coverage`** is the share of values that are valid.
- **`state`** is `issued` if there is a result. Otherwise it is `insufficient` (too little evidence) or `unsupported` (the view does not cover this kind of input), and `reason` says why. If an event arrived in conflicting versions, it is `degraded`, whatever the numbers say.
- **`exact_key`** is the evidence as readable text, for example `read>open>read` for `path_v1`, with `||` at every cut. Two runs with the same key look the same to a rule that sees only this view. There is no key without a result.
- **`input_key`** is the text of the valid values alone, with `_` for a missing one. Two runs with the same key look the same to a model.
- **`view_revision`** changes whenever a later version of Halbrand could give a different number or key. A model refuses numbers from another revision.

## Settings

You can choose the names in the vocabulary, how much evidence a view needs, and which input modes it accepts. [Settings of a study](settings.md#extract-what-the-views-count) lists these settings with their defaults. Set them under `[extract]` in `study.toml`, or pass them as `options` to the functions below.

If no recorded event has a name of the vocabulary, a study stops with an error. The functions below do so only if you left `vocabulary` out.

## Extracting features yourself

`Study` does this for you. To get the numbers directly, ask for any number of views and cutoffs in one call:

<!-- run -->
```python
import halbrand as hb

events = [
    {
        "trial_id": "t1",
        "stream_id": "main",
        "seq": seq,
        "event_kind": kind,
        "occurred_ms": 100 * seq,
        "available_ms": 100 * seq,
        "clock_domain": "service_availability",
        "unit": "count",
        "segment_id": 0,
        "input_mode": "programmatic",
        "quality_flags": [],
        "revision": 1,
    }
    for seq, kind in enumerate(["read", "open", "read"])
]
tables = hb.extract_features(
    [{"trial_id": "t1", "observations": events}],
    views=["path_v1", "timing_v1"],
    cutoffs_ms=[100, 1000],
    options={"vocabulary": ["read", "open"]},
)
for table in tables:
    for row in table["rows"]:
        print(table["view_name"], table["cutoff_ms"], row["state"], row["exact_key"])
```

<!-- printed -->
```text
path_v1 100 issued read>open
path_v1 1000 issued read>open>read
timing_v1 100 insufficient None
timing_v1 1000 issued med=100|n=2
```

You get one table for each view and cutoff, with a row for each run. `hb.descriptor_for_view("path_v1")` returns the names, units and meanings shown above for your own settings. To see which events a number was measured on, use `hb.replay_and_extract_batch`, which returns the replay too.
