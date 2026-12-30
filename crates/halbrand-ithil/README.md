# halbrand-ithil

Replays the recorded events of an agent as they were known at a given moment, for Halbrand.

An event has two times: when it happened and when it arrived. A replay sees only what had arrived by the cutoff. It drops copies, sets contradicting versions aside, and splits a recording wherever something is missing.

This is one part of [Halbrand](https://github.com/myselfadityaranjan/halbrand). Most programs need only the crate [`halbrand`](https://github.com/myselfadityaranjan/halbrand/tree/main/crates/halbrand), which joins all parts. The parts may change with every version.
