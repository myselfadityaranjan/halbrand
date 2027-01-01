# Get started

At the end of this page, you have an answer about your own agents: could the harness explain the differences between them?

For that, you need traces of at least two agents that ran the same tasks in the same two harnesses. You need at least 10 such tasks. With 100, you will often find out that the harness matters. To find out that it does not matter, plan for 300 or more. If you have no such traces, use the made-up ones below.

These words are on every page:

- A **harness** is the program around a model. It gives the model its tools and runs what the model asks for. OpenHands and mini-swe-agent are harnesses.
- An **agent** is what you compare. Most often this is a model, such as GPT-5. It can also be one version of a program that uses a model.
- A **task** is one problem to solve, such as one bug to fix.
- A **run** is one attempt of one agent at one task in one harness.
- A **trace** is the file that the harness wrote about a run.
- A **step** is one action in a run, such as reading a file.

## 1. Install Halbrand

=== "Prebuilt wheel (v0.4.0)"

    Download the prebuilt Python wheel for your platform (Linux `x86_64` / `aarch64`, macOS `universal2`, or Windows `amd64`) from [GitHub Releases (`v0.4.0`)](https://github.com/myselfadityaranjan/halbrand/releases/tag/v0.4.0) and install with `pip`:

    ```sh
    pip install halbrand-0.4.0-*.whl
    ```

    Core `halbrand` has zero runtime dependencies. For optional Python ML plug-ins (`halbrand.plugins`), also install `numpy`, `scikit-learn`, and `scipy` (or `pip install ".[ml]"` from source).

=== "Build from source"

    Requires [Rust](https://rustup.rs) 1.89 or newer and [Python](https://www.python.org/downloads/) 3.11 or newer. Check `python3 --version` first; if it reports less than 3.11, use a newer binary such as `python3.13`.

    ```sh
    git clone https://github.com/myselfadityaranjan/halbrand.git
    cd halbrand
    python3 -m venv .venv && source .venv/bin/activate
    pip install .
    ```

    - If you created `.venv` with an older Python, recreate it with `python3.13 -m venv --clear .venv`.
    - In a new terminal, reactivate with `source .venv/bin/activate` (or `.venv\Scripts\activate` on Windows).

=== "Rust CLI only"

    If you want only the standalone `halbrand` binary without Python:

    ```sh
    git clone https://github.com/myselfadityaranjan/halbrand.git
    cd halbrand
    cargo install --locked --path crates/halbrand
    ```

## 2. Look at a finished answer

<!-- run -->
```sh
halbrand demo
```

This makes a study of four made-up coding agents in two harnesses, checks it, and keeps it in `demo.hb`. If you have a `demo.hb` already, for example from the README, choose another name: `halbrand demo --out demo-2.hb`.

The agents are made up, so the right answers are known:

- `careful` and `quick` really do work differently.
- `twin-a` and `twin-b` have the same habits. But the harness `terminal` makes `twin-a` run the program first, and the harness `editor` makes `twin-b` do that.

### The first answer: YES

<!-- printed -->
```text
Could the harness explain the differences between these agents?

YES. What sets these agents apart in one harness does not fully carry over to the other.
  Agents            Harness           Tasks          5 steps  10 steps  20 steps  40 steps
  twin-a vs twin-b  editor, terminal     40  within      88%       89%       89%       90%
                                             across      15%       16%       13%       14%
  -> Compare them within one harness at a time, and say which.
...
```

Think of a guessing game. You see two runs of the same task in the same harness, one by `twin-a` and one by `twin-b`. Which run is whose? Halbrand trains a small classifier to play this game on many tasks. The percentages say how often it is right. A coin toss is right 50% of the time.

| On the screen | What it means |
| --- | --- |
| `YES` | The harness could explain at least a part of the difference. |
| `twin-a vs twin-b` | The two agents that are compared. |
| `editor, terminal` | The two harnesses in which both agents ran. |
| `40` | The number of tasks that both agents ran in both harnesses. |
| `5 steps` to `40 steps` | The cutoff. The classifier sees only the first 5, 10, 20 or 40 steps of each run. |
| `within` | The classifier learned from other tasks in the same harness. |
| `across` | The classifier learned in the other harness. |
| `->` | What to do now. |

Now compare the two rows. Within a harness, the twins are easy to tell apart: 88% after 5 steps. Across harnesses, the classifier is right only 15% of the time, so it confuses the twins. What it learned was a habit of the harness and not of the agent. If both rows were 88%, the difference would belong to the agents.

From 88% to 15% is a drop of 73 points. The answer is YES if the drop is at least 10 points at any cutoff and chance does not explain it.

### The second answer: CAN'T TELL

<!-- printed -->
```text
...
CAN'T TELL. The harness may matter, but these tasks do not settle it.
  Agents             Harness           Tasks          5 steps  10 steps  20 steps  40 steps
  careful vs twin-b  editor, terminal     40  within      72%       97%       99%       99%
                                              across      42%       89%       94%       94%
  careful vs twin-a  editor, terminal     40  within      76%       98%      100%      100%
                                              across      55%       98%       99%       99%
  ... and 2 more, listed in the JSON report (--json on the command line)
  -> Collect more tasks. If the harness does not matter, about 660 should settle it, of which a
     part is again kept for later tests.
...
```

After 5 steps, `across` is lower than `within` here too. But with 40 tasks, that could be chance. The last line gives a first guess of how many tasks it takes. The screen shows only the rows that say the most. `halbrand check demo.hb --json` prints all of them, as JSON for programs.

### The third answer: NO

<!-- printed -->
```text
...
NO for 1 comparison (careful vs quick in editor and terminal). What sets them apart in their
first 40 steps holds in both harnesses.
...
```

A classifier that learned in one harness still tells `careful` from `quick` in the other. So this difference is about the agents.

### The second question: scores

<!-- printed -->
```text
...
And the differences between their scores?

CAN'T TELL. The gap between their scores may change, but these tasks do not settle it.
  Agents             Harness   Tasks          Scores     Gap      Change (95%)
  careful vs twin-b  editor       40  0.750 vs 0.600  +0.150            +0.200
                     terminal         0.650 vs 0.700  -0.050  [-0.141, +0.541]
  ... and 5 more, listed in the JSON report (--json on the command line)
...
```

You see this part only if the traces have scores. In `editor`, `careful` scores 0.150 more than `twin-b`. In `terminal`, it scores 0.050 less. So the gap changes by 0.200 from one harness to the other. But the true change could be anything from -0.141 to +0.541. This range contains zero, so 40 tasks cannot tell.

### The notes below

<!-- printed -->
```text
...
- If some tasks are related, such as tasks from one repository, the answers are too sure. Name
  their groups then, with `{group}` in the layout of an import or with `group_by` in study.toml.
- The harness alone: runs of one agent in two harnesses are told apart 40% to 92% of the time.
- No version is recorded for editor and terminal.
- 20 more tasks are kept for later tests and were not looked at.
...
```

- **Related tasks.** Ten tasks from one repository say less than ten tasks from ten repositories. If you do not name their groups, you can get a YES that is only chance. [Groups of related tasks](import.md#groups-of-related-tasks) says how to name them.
- **The harness alone.** This is the same game with two runs of one agent, one from each harness. A high number means that this agent works differently in the two harnesses.
- **No version is recorded.** A harness changes from version to version. If the traces do not name the version, Halbrand cannot warn you that two agents ran in different ones.
- **20 more tasks.** The demo keeps 20 of its 60 tasks for a test that this page does not need. A check of a folder uses all tasks.

## 3. Ask about your own traces

To find out whether the harness explains a difference, both agents need runs of the same tasks in at least two harnesses. Put one file for each run into a folder, as `harness/agent/task.json`. The same task needs the same file name everywhere:

<!-- not printed: a picture of a folder -->
```text
my-traces/
  openhands/gpt-5/task-1.json
  openhands/qwen3-coder/task-1.json
  mini-swe-agent/gpt-5/task-1.json
  mini-swe-agent/qwen3-coder/task-1.json
```

If you have no traces at hand, the first command below writes 480 made-up ones into the folder `traces`. If you have this folder already, leave out that command. The second one checks the folder:

<!-- run -->
```sh
halbrand demo --traces traces
halbrand check traces
```

<!-- printed -->
```text
Could the harness explain the differences between these agents?

YES. What sets these agents apart in one harness does not fully carry over to the other.
  Agents            Harness           Tasks          5 steps  10 steps  20 steps  40 steps
  twin-a vs twin-b  editor, terminal     60  within      87%       87%       87%       87%
                                             across      14%       15%       14%       14%
  -> Compare them within one harness at a time, and say which.
...
Nothing was written. To keep these runs as a study, use halbrand import.
```

`check` reads the files on your computer. It writes nothing and sends nothing.

### Are all runs there?

Look at this before you trust an answer. Import the folder, and compare the table with what you expect. If you have a `study.hb` already, choose another name:

<!-- run -->
```sh
halbrand import traces --out study.hb
```

<!-- printed -->
```text
Imported 60 tasks into study.hb

  Harness   Agent    Traces  Unreadable  Missing
  editor    careful      60           0        0
  editor    quick        60           0        0
...
```

- **Traces** are the runs that could be read.
- **Unreadable** counts two things: files without a usable trace, and [runs that something else ended](import.md#runs-that-something-else-ended), such as the machine. Both stay in the study as failed runs. The text below the table gives the reasons.
- **Missing** are runs without a file. Halbrand expects every agent to run every task in each harness where it ran at all.

Read the lines that start with `Warning:` too. They name what could mislead you, such as two agents in different versions of a harness.

The import also makes a study, which is a folder that keeps the runs and all reports. You can ask the study at any time, and Halbrand does not read the traces again:

<!-- run -->
```sh
halbrand check study.hb
halbrand report study.hb
```

`report` shows one line for each of five commands. Only the line `check` matters here. The other four belong to a study that trains a classifier to [recognise agents](recognise.md).

### Your folders look different

Say with `--layout` where the path names the harness, the agent and the task. For files such as `openhands_gpt-5/task-1.json`, add `--layout "{harness}_{agent}/{task}.json"`.

[Import your traces](import.md#if-your-files-are-laid-out-differently) has more examples, such as several runs of each task or the jobs folder of Harbor. It also lists the formats, and shows one that you can write yourself if your harness is not among them.

## 4. Act on the answer

One screen can have all three answers, each for other pairs of agents. To look at one pair alone, add `--agents`:

<!-- run -->
```sh
halbrand check traces --agents careful,quick
```

<!-- printed -->
```text
Could the harness explain the differences between these agents?

NO. What sets them apart in their first 40 steps holds in both harnesses.
  Agents            Harness           Tasks          5 steps  10 steps  20 steps  40 steps
  careful vs quick  editor, terminal     60  within     100%      100%      100%      100%
                                             across     100%      100%      100%      100%
...
```

### After YES

Name the harness in what you say about these agents. Do not write "`twin-a` starts by running the program". Write "in the `terminal` harness, `twin-a` starts by running the program". The first sentence of the answer says what depends on the harness:

- **"What sets these agents apart in one harness does not fully carry over to the other."** Compare the agents within one harness.
- **"The gap between the scores of these agents changes with the harness."** Name the harness with every score.

A YES does not mean that your traces are wrong. It also does not say which agent is better.

To compare the agents within one harness, put its traces into a folder of their own, such as `one/openhands/...`. Then run `halbrand diff one one --agents gpt-5,qwen3-coder`. The report calls the first agent the old version and the second one the new version. Read the part "Does it act differently?". The first answer is about results, and says CAN'T TELL if your traces have none. `halbrand check` cannot compare agents in one harness, because it needs two.

### After NO

You can say that the difference between the two agents holds in both harnesses. Name the two harnesses, because a NO says nothing about a third one. A NO also does not mean that the harness has no effect at all. It means that the drop is less than 10 points at every cutoff, here in the first 40 steps.

If the answer is **"In their first 40 steps, these agents act too much alike to tell apart"**, any difference is too small to matter here: a classifier is right less than 60% of the time. This covers only the type, order and number of their actions.

### After CAN'T TELL

This is not a weak YES or a weak NO. The first sentence says what is missing, for example:

- **"Too few independent tasks were run by both agents in both harnesses."** Run both agents on more tasks. It takes at least 10, and often 100 to 300 to settle the question. If you named groups of related tasks, add tasks from other groups, because each group counts once.
- **"The harness may matter, but these tasks do not settle it."** Collect more tasks. The number in the last line is a first guess, for the case that the harness does not matter. If it matters a little, [it takes more](method-check.md#the-number-of-tasks-that-a-report-asks-for), and the next report says so. If that is too many for you, report the question as open.
- **"In their first 40 steps, the harness does not seem to matter. But many runs go on after that"**. The check looked at the start of long runs only. Run it again with a [later cutoff](harness-check.md#runs-that-go-on-after-the-last-cutoff). The last line says which one.

A YES or a CAN'T TELL can also have another reason, such as two agents that never ran in the same harness. [Is it the agent or the harness?](harness-check.md#what-to-do-after-each-answer) lists every answer and what to do.

## 5. Compare two versions of one agent

Did you change the prompt or the model of your agent? Run the old and the new version on the same tasks in the same harness, and put the traces of each into a folder of its own. Then `halbrand diff traces-old traces-new` compares the two folders.

To try it on the made-up traces, let `quick` be the new version of `careful`. One folder can stand on both sides:

<!-- run -->
```sh
halbrand diff traces traces --agents careful,quick
```

<!-- printed -->
```text
Is the new version (quick) worse than the old one (careful)?

WORSE. The new version solves fewer tasks.

  Per run    Old    New          Change (95% interval)
  Solved   70.8%  39.2%  -31.7 points (-42.6 to -19.8)
  Actions   21.4    9.7         -11.8 (-12.5 to -11.1)
  Cost     $0.67  $0.29      -$0.38 (-$0.42 to -$0.33)
...
```

The old version solved 70.8% of its runs, and the new one 39.2%. The true loss is most likely between 19.8 and 42.6 points, so chance does not explain it. This answer needs a result for every run, and many traces have none. [Add scores to your runs](import.md#add-scores-to-your-runs) says what to do then. [Is the new version worse?](compare-versions.md) explains the rest of the screen.

## When it stops with an error

| The message says | What to do |
| --- | --- |
| `there is no folder` | Check the path. The command looks from the folder that you are in. |
| `matches the layout` | First check that you named the folder that contains the harnesses, and not one of the folders in it. If you did, your files are arranged in another way. [Say how](#your-folders-look-different) with `--layout`. |
| `needs at least two agents` | The folder has one agent only, and `check` and `import` need two. To compare two versions of one agent, use `halbrand diff OLD NEW`. |
| `does not know what some tools in these traces do` | The message ends with lines for a file. Save them as `tools.toml`, replace each `"?"` by what the tool does, and add `--tools tools.toml`. |
| `none of the traces in ... can be read` | The message gives the most common reason, and says in how many of the traces it was found. If it is that no action was recognised, write the traces in [a format of your own](import.md#a-format-you-can-write-yourself). |
| `in no format that Halbrand knows` | Write the traces in a format of your own, too. If they come from a program [in the list of formats](import.md#formats), please tell us. |
| `but the file says that it is` | The path and the content of the file name two different tasks. Compare your layout with [these examples](import.md#if-your-files-are-laid-out-differently). If it is right, rename the file. If every file says its task, you can also write `*` instead of `{task}`. |
| `holds runs of several agents` | `diff` compares one agent on each side. Choose them with `--agents OLD,NEW`. |
| `already holds a study` | Add `--out` with a new name. If you do not need the old study, you can also delete its folder. |
| `already exists and is not an empty folder` | Use the traces that are there, or give another name after `--traces`. |

## Where to go next

- [Is it the agent or the harness?](harness-check.md) shows a case with real agents and every answer that `check` can give.
- [Check agents in CI](pipelines.md) lets a pipeline stop on an answer.
- [Recognise an agent](recognise.md) trains a classifier that names agents, and tests it fairly.
- [Made-up studies to try](demos.md) has more agents whose answers are known.
- [Commands](commands.md) lists every command and option.
