# halbrand-bundle

Creates, reads, checks and updates the .hb studies of Halbrand.

A study is a folder with Parquet tables, JSON files and a manifest with their checksums. Every record is checked when it is written, and a change happens completely or not at all.

This is one part of [Halbrand](https://github.com/myselfadityaranjan/halbrand). Most programs need only the crate [`halbrand`](https://github.com/myselfadityaranjan/halbrand/tree/main/crates/halbrand), which joins all parts. The parts may change with every version.
