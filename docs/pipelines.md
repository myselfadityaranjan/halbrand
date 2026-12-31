# Check agents in CI

`halbrand diff` can stop a pull request that makes your agent worse. `halbrand check` can stop a comparison between agents that is really about the harness. This page has a complete GitHub Actions workflow for each.

## Exit codes

A script reads the answer from the exit code:

| Code | `halbrand check` | `halbrand diff` | Other commands |
| ---: | --- | --- | --- |
| 0 | Every answer is NO | The new version is better or no worse | Done |
| 2 | Something is wrong with the command, the files or the study | The same | The same |
| 3 | At least one answer is YES | The new version is worse | `plan`: runs are missing |
| 4 | No answer is YES, but some are CAN'T TELL | CAN'T TELL | |
| 130 | Stopped by Ctrl-C, or by the system | The same | The same |

GitHub stops a step at every code but 0. A `diff` of 100 tasks or fewer [often ends with 4](compare-versions.md#how-many-tasks-it-takes). If that should not stop you, let 4 pass:

<!-- not run: tests/test_pipelines_page.py runs it in a shell -->
```sh
halbrand diff traces-old traces-new || [ $? -eq 4 ]
```

The same works for `check`. All other codes still stop the script.

## Stop a pull request that makes the agent worse

This workflow runs your agent on the tasks and stores its traces. In a pull request, it compares them with the last traces of the branch `main`, and writes the report as a comment.

Save it as `.github/workflows/agent.yml`, and change two things:

- Replace `./run-agent` by your own command. It must write [traces](import.md) into the folder that it is given. The traces must say how good each run was. Many formats [do not say it](import.md#formats). The report then usually says CAN'T TELL, so the job nearly always passes. [If your traces have no results](#if-your-traces-have-no-results) says what to do.
- Set `HALBRAND_COMMIT` to a [commit of Halbrand](https://github.com/myselfadityaranjan/halbrand/commits/main), for example the newest one. Another version of Halbrand may give other answers, so change it only on purpose.

The workflow builds Halbrand from its repository, because the published version 0.1.0 has neither `check` nor `diff`.

```yaml title="agent.yml"
name: Is the new version worse?

on:
  push:
    branches: [main]
  pull_request:

permissions:
  contents: read
  actions: read
  pull-requests: write

env:
  HALBRAND_COMMIT: REPLACE-WITH-A-COMMIT

jobs:
  agent:
    # A pull request from a fork gets no secrets, so the agent could not run.
    if: github.event_name == 'push' || github.event.pull_request.head.repo.full_name == github.repository
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4

      - name: Run the agent on the tasks
        run: ./run-agent traces-new

      - name: Store the traces
        uses: actions/upload-artifact@ea165f8d65b6e75b540449e92b4886f43607fa02 # v4
        with:
          name: agent-traces
          path: traces-new

      - name: Get the traces of main
        if: github.event_name == 'pull_request'
        env:
          GH_TOKEN: ${{ github.token }}
        run: |
          last=$(gh run list --workflow agent.yml --branch main --event push --status success \
            --limit 1 --json databaseId --jq '.[0].databaseId')
          if [ -z "$last" ]; then
            echo "There are no traces of main yet. Let this workflow run there first."
            exit 1
          fi
          gh run download "$last" --name agent-traces --dir traces-old

      - name: Look for Halbrand from an earlier run
        id: halbrand
        uses: actions/cache@0057852bfaa89a56745cba8c7296529d2fc39830 # v4.3.0
        with:
          path: ~/.cargo/bin/halbrand
          key: halbrand-${{ runner.os }}-${{ env.HALBRAND_COMMIT }}

      - name: Build Halbrand
        if: steps.halbrand.outputs.cache-hit != 'true'
        run: |
          rustup toolchain install stable --profile minimal
          cargo +stable install --locked --git https://github.com/myselfadityaranjan/halbrand \
            --rev "$HALBRAND_COMMIT" halbrand

      - name: Compare with main
        if: github.event_name == 'pull_request'
        run: halbrand diff traces-old traces-new --markdown > report.md || [ $? -eq 4 ]

      - name: Show the report
        if: github.event_name == 'pull_request' && !cancelled()
        env:
          GH_TOKEN: ${{ github.token }}
          PULL_REQUEST: ${{ github.event.pull_request.number }}
        run: |
          if [ -s report.md ]; then
            cat report.md >> "$GITHUB_STEP_SUMMARY"
            gh pr comment "$PULL_REQUEST" --edit-last --create-if-none --body-file report.md
          fi
```

- If your main branch is not called `main`, change the name under `push` and after `--branch`. If you save the file under another name, change it after `--workflow`.
- The job fails if the new version is worse. It passes if the report says CAN'T TELL. If that should stop a pull request too, remove `|| [ $? -eq 4 ]`.
- A pull request needs traces of `main`. So put the workflow on `main` first, and let it run there once.
- A new push changes the comment instead of adding one. If other jobs comment from the same account, `--edit-last` could change theirs. Then remove the line with `gh pr comment`. The report is still on the page of the run.
- Names from the traces stand in the report as code, so they cannot notify a person or load an image.
- About 1 harmless pull request in 40 is [called worse](compare-versions.md#how-often-it-is-wrong). Run the agent again before you act on a WORSE that you did not expect.
- If some of your tasks come from the same repository, it can be many more than 1 in 40. Then [name the groups](import.md#groups-of-related-tasks) with a layout that fits your files, for example `halbrand diff traces-old traces-new --layout "{harness}/{agent}/{group}__{task}.json"`. If your traces have no results, name them in [the program below](#if-your-traces-have-no-results) instead.

If the harness changes in the same pull request and the traces name its version, the report says CAN'T TELL. Add `--with-harness` if you want one answer about both.

### If your traces have no results

Let `./run-agent` write one more file into its folder: `solved.txt`. For each run that solved its task, it has a line with the path of the trace in this folder, such as `my-harness/my-agent/task-1.json`.

This Python program puts both folders of traces into one study and adds the results. Save it as `add_results.py` in your repository:

<!-- not run: tests/test_pipelines_page.py runs it in the workflow -->
```python title="add_results.py"
from fnmatch import fnmatchcase
from pathlib import Path

import halbrand as hb

layout = "{agent}/{harness}/*/{task}.json"
study = hb.Study.from_traces("versions", "versions.hb", layout=layout).bundle

# The path of the trace of each run.
agent = {run["trial_id"]: run["target"] for run in study.read_labels()}
paths = {}
for run in study.read_context():
    name, group = run["trial_id"], run.get("group", "")
    paths[name] = layout.format(
        agent=agent[name],
        harness=run["runner"],
        group=group,
        task=run["task_lineage"].removeprefix(f"{group}/"),
        run=name.split("/")[-1],
    )

solved = set()
for version in ("old", "new"):
    for line in Path("versions", version, "solved.txt").read_text().splitlines():
        found = [name for name, path in paths.items() if fnmatchcase(f"{version}/{line}", path)]
        assert len(found) == 1, f"{line} is the trace of {len(found)} runs of the study"
        solved.update(found)

cost = {run["trial_id"]: run["cost_usd"] for run in study.read_outcomes()}
study.write_outcomes(
    {"trial_id": name, "solved": name in solved, "cost_usd": cost.get(name)} for name in paths
)
```

If the paths of your files look different, change `layout` in the program. `{agent}` stands for the folders `old` and `new`, and `*` for the name of your agent. The program stops if a line of `solved.txt` does not fit exactly one run. If you run each task several times, the names of the task and the harness should have at most 50 characters together. Otherwise Halbrand shortens the name of the run, and the program cannot find its number.

| A line of `solved.txt` | `layout` |
| --- | --- |
| `my-harness/my-agent/task-1.json` | `"{agent}/{harness}/*/{task}.json"` |
| `my-harness/my-agent/run-2/task-1.json`, if you run each task several times | `"{agent}/{harness}/*/run-{run}/{task}.json"` |
| `my-harness/my-agent/django__django-11099.json`, to name [groups of related tasks](import.md#groups-of-related-tasks) | `"{agent}/{harness}/*/{group}__{task}.json"` |

In `agent.yml`, put these two steps in the place of "Look for Halbrand from an earlier run", "Build Halbrand" and "Compare with main". They install the Python package too:

```yaml title="Two steps of agent.yml"
      - name: Build Halbrand with Python
        if: github.event_name == 'pull_request'
        run: |
          rustup toolchain install stable --profile minimal
          python3 -m venv ~/halbrand
          RUSTUP_TOOLCHAIN=stable ~/halbrand/bin/pip install \
            "git+https://github.com/myselfadityaranjan/halbrand@$HALBRAND_COMMIT"
          echo ~/halbrand/bin >> "$GITHUB_PATH"

      - name: Compare with main
        if: github.event_name == 'pull_request'
        run: |
          mkdir versions
          mv traces-old versions/old
          mv traces-new versions/new
          python add_results.py
          halbrand diff versions.hb versions.hb --agents old,new --markdown > report.md || [ $? -eq 4 ]
```

These steps have no cache, so they build Halbrand in every pull request.

## Stop a comparison that is about the harness

Use this workflow if you publish comparisons between agents and keep their traces in the repository, in the folder `traces`. Save it as `.github/workflows/comparison.yml`, and set `HALBRAND_COMMIT` as above.

```yaml title="comparison.yml"
name: Agent or harness?

on:
  pull_request:
    paths: ["traces/**"]

permissions:
  contents: read

env:
  HALBRAND_COMMIT: REPLACE-WITH-A-COMMIT

jobs:
  comparison:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4

      - name: Look for Halbrand from an earlier run
        id: halbrand
        uses: actions/cache@0057852bfaa89a56745cba8c7296529d2fc39830 # v4.3.0
        with:
          path: ~/.cargo/bin/halbrand
          key: halbrand-${{ runner.os }}-${{ env.HALBRAND_COMMIT }}

      - name: Build Halbrand
        if: steps.halbrand.outputs.cache-hit != 'true'
        run: |
          rustup toolchain install stable --profile minimal
          cargo +stable install --locked --git https://github.com/myselfadityaranjan/halbrand \
            --rev "$HALBRAND_COMMIT" halbrand

      - name: Check the comparison
        run: halbrand check traces > report.txt || [ $? -eq 4 ]

      - name: Show the report
        if: ${{ !cancelled() }}
        run: |
          if [ -s report.txt ]; then
            (echo '```'; cat report.txt; echo '```') | tee -a "$GITHUB_STEP_SUMMARY"
          fi
```

The job fails if any answer is YES. Use `--agents` and `--harnesses` to look only at the comparison that you publish.

## Read the numbers in a script

`--json` prints everything as JSON, and the exit code stays the same:

<!-- run -->
```sh
halbrand diff traces-old traces-new --json > diff.json
halbrand check traces --json > check.json
```

| Field | Meaning |
| --- | --- |
| `format` | The version of this output, now 1 |
| `command` | `diff` or `check` |
| `answer` | For `diff`: `worse`, `better`, `no_worse` or `cannot_tell`. For `check`: `yes`, `no` or `cannot_tell` |
| `warnings` | Reasons to trust the answer less |

[Reports as JSON](reports.md) lists all other fields. If something is wrong, `--json` prints nothing, and the error output has a text that starts with `error:`.

## What to store

- **The traces of the last good version.** `diff` needs them again for each comparison. The workflow above keeps them as an artifact, which GitHub deletes after some time. Keep the traces of each release in a place where they stay, and [compare with them from time to time](compare-versions.md#what-it-cannot-tell).
- **Not the report.** The same traces and the same commit of Halbrand always give the same report, so you can make it again.
- **The built program.** Building Halbrand takes a few minutes. Both workflows keep it in the cache of GitHub, and build it again if `HALBRAND_COMMIT` changes. The variant with Python does not. A pull request can use what a run on `main` has built.

Traces often contain code, file contents and secrets that an agent has read. Everyone who can read your repository can download its artifacts. If that is a problem, let `./run-agent` write [the format of Halbrand](import.md#a-format-you-can-write-yourself), which only needs the kind of each action.

A study can take the place of traces in `diff`. It contains [no messages and no code](import.md#what-the-import-writes). `halbrand import` makes one from the runs of two agents or more.
