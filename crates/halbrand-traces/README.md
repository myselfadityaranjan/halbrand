# halbrand-traces

Reads the traces that AI agents leave behind and keeps only what they did, in which order, for Halbrand.

It knows the formats of several agent harnesses, and sorts every step into one of six actions: `read`, `search`, `edit`, `run`, `test` or `other`. No text, code, path or command is kept.

This is one part of [Halbrand](https://github.com/myselfadityaranjan/halbrand). Most programs need only the crate [`halbrand`](https://github.com/myselfadityaranjan/halbrand/tree/main/crates/halbrand), which joins all parts. The parts may change with every version.
