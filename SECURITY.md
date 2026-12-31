# Security

## Report a problem

Please do not open a public issue for a security problem. Use **Report a vulnerability** on the [Security tab](https://github.com/myselfadityaranjan/halbrand/security/advisories/new) of the repository. Only the maintainer can read it.

Say which version you used and how to repeat the problem. Use made-up data, not private traces. One person maintains this project, so an answer may take a week.

## Supported versions

Only the newest release and `main` get fixes.

**Do not open `.hb` studies from other people with version 0.1.0.** It can run code that is hidden in them. Later versions refuse these old studies, and never run code from a study.

## What Halbrand promises

A report helps most if it breaks one of these promises:

- Halbrand never runs code from a study or from a trace.
- An import never stores messages, code, or the arguments of tools and commands. It stores the type and order of the actions, names, scores and costs. Its report also names files, tools, and [programs that it does not know](KNOWN_ISSUES.md#studies).
- No command uses a file of a study, other than `manifest.json`, that was changed after Halbrand wrote it. `halbrand report` shows stored reports, and may not notice that the data behind them were changed. You may edit `study.toml` yourself. Your changes count once you run `halbrand plan` again.
- If you withdraw a run or a person, every model and report that used their records is blocked.
- The browser recorder never stores typed text, keys, the contents of forms, or URLs.

## What it does not promise

Checksums find damage and edits by accident. They do not prove who made a study, because someone who can change a file can also change its checksum in `manifest.json`. That file has no checksum itself, so Halbrand can miss a change in it, for example in the list of looks at the test runs.
