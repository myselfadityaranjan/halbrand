# halbrand-anor

The settings, records and file formats that all parts of Halbrand share.

It reads `study.toml`, says what a valid record of a run looks like, and keeps track of what each result was made from, so that a withdrawn run can be followed to every model and report that used it.

This is one part of [Halbrand](https://github.com/myselfadityaranjan/halbrand). Most programs need only the crate [`halbrand`](https://github.com/myselfadityaranjan/halbrand/tree/main/crates/halbrand), which joins all parts. The parts may change with every version.
