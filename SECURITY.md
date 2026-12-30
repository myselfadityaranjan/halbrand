# Security

## Reporting a problem

Please do not open a public issue for a security problem. Use **Report a vulnerability** on the repository's [Security tab](https://github.com/myselfadityaranjan/halbrand/security/advisories/new). Only the maintainer can see the report.

Say which version you used and how to reproduce the problem. Use made-up data, not private traces. This is a one-person project, so an answer may take a week.

## Supported versions

Only the newest release and `main` get fixes.

**Do not open `.hb` bundles from other people with v0.1.0.** That version stored models as Python pickles, and opening one can run code. Later versions store models as JSON and refuse the old bundles.

## What Halbrand should guarantee

A report is most useful if it breaks one of these:

- Opening a `.hb` bundle or importing a folder of traces never runs code from it.
- Importing traces stores only the type and order of actions, never text, code, paths or commands.
- A bundle whose files were changed after they were written is refused. The exception is `study.toml`, which is yours to edit: changes count once `halbrand plan` runs again.
- Withdrawing a trial or participant blocks every model and report that used it.
- The browser recorder never stores typed text, keys, form contents or URLs.

Checksums find damage and accidental edits. They do not prove who made a bundle, because anyone who can change the files can also change the checksums.
