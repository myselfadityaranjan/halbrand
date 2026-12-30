# Your first ten minutes

At the end of this page, you know whether the harness could explain the differences between your own agents. You need the traces of at least two agents that worked on the same tasks. If you have none yet, use the made-up ones below.

These words are on every page:

- A **harness** is the program around a model. It gives the model its tools and runs what the model asks for. OpenHands and mini-swe-agent are harnesses.
- An **agent** is what you compare, most often a model such as GPT-5.
- A **task** is one problem to solve, such as one bug to fix.
- A **run** is one attempt of one agent at one task in one harness.
- A **trace** is the file that the harness wrote about a run.
- A **step** is one action in a run, such as reading a file.

## 1. Install Halbrand

You need Python 3.11 or newer and [Rust](https://rustup.rs) 1.89 or newer. The build can take ten minutes, so start it now and read on.

<!-- not run: it needs the network -->
```sh
git clone https://github.com/myselfadityaranjan/halbrand.git
cd halbrand
python3 -m venv .venv && source .venv/bin/activate
pip install .
```

`python3 --version` shows your version of Python. The one that comes with macOS is 3.9, which is too old. Install a newer one and use its name in the third line, such as `python3.13`. On Windows, `.venv\Scripts\activate` replaces `source .venv/bin/activate`.

## 2. Look at a finished answer

<!-- run -->
```sh
halbrand demo
```

This makes a study of four made-up coding agents in two harnesses, and checks it. The agents are made up, so the right answers are known. `twin-a` and `twin-b` have the same habits, but each harness makes one of them work in another way. `careful` and `quick` really do work differently.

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

Now compare the two rows. Within a harness, the twins are easy to tell apart: 88% after 5 steps. Across harnesses, the classifier is right only 15% of the time, so it takes one twin for the other. What it learned was a habit of the harness and not of the agent. If both rows were 88%, the difference would belong to the agents.

### The second answer: CAN'T TELL

<!-- printed -->
```text
...
CAN'T TELL. The harness may matter, but these tasks do not settle it.
  Agents             Harness           Tasks          5 steps  10 steps  20 steps  40 steps
  careful vs twin-b  editor, terminal     40  within      72%       97%       99%       99%
                                              across      42%       89%       94%       94%
  ... and 3 more, listed with --json
  -> Collect more tasks. About 660 should settle it, of which a part is again kept for later
     tests.
...
```

The row `across` is lower here too. But with 40 tasks, that could be chance. The last line says about how many tasks would settle it. The screen shows only the rows that say the most. Add `--json` to a command to get all of them.

### The third answer: NO

<!-- printed -->
```text
...
NO for 1 comparison (careful vs quick in editor and terminal). What sets these agents apart
holds in both harnesses.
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
  ... and 5 more, listed with --json
...
```

You see this part only if the traces hold scores. In `editor`, `careful` scores 0.150 more than `twin-b`. In `terminal`, it scores 0.050 less. So the gap changes by 0.200 from one harness to the other. But the true change could be anything from -0.141 to +0.541. This range holds zero, so 40 tasks cannot tell.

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

- **Related tasks.** Ten tasks from one repository say less than ten tasks from ten repositories. [Agent or harness?](harness-check.md) says how to name the groups.
- **The harness alone.** This is the same game with two runs of one agent, one from each harness. A high number means that this agent works differently in the two harnesses.
- **No version is recorded.** A harness changes from version to version. If the traces do not name the version, Halbrand cannot warn you that two agents ran in different ones.
- **20 more tasks.** The demo keeps 20 of its 60 tasks for a later test of a model. A check of a folder uses all tasks.

## 3. Ask about your own traces

To find out whether a difference holds, both agents need runs of the same tasks in at least two harnesses. Put one file for each run into a folder, as `harness/agent/task.json`. The same task needs the same file name everywhere:

<!-- not printed: a picture of a folder -->
```text
my-traces/
  openhands/gpt-5/task-1.json
  openhands/qwen3-coder/task-1.json
  mini-swe-agent/gpt-5/task-1.json
  mini-swe-agent/qwen3-coder/task-1.json
```

If you have no traces at hand, the first command below writes 480 made-up ones into the folder `traces`. The second one checks the folder:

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

`check` reads the files on your computer and sends nothing. It keeps only the kind and the order of the actions, and never the text, code or commands.

### Are all runs there?

Look at this before you trust an answer. Import the folder, and compare the table with what you expect:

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
- **Unreadable** are files that hold no usable trace. The text below the table says why.
- **Missing** are runs without a file. Halbrand expects every agent to run every task in each harness where it ran at all.

Read the lines that start with `Warning:` too. They name what could mislead you, such as two agents in different versions of a harness.

The import also makes a study, which is a folder that keeps the runs and all reports. Ask it again at any time, without reading the traces anew:

<!-- run -->
```sh
halbrand check study.hb
halbrand report study.hb
```

### Your folders look different

Say with `--layout` where the path names the harness, the agent and the task:

| Your files | What to add |
| --- | --- |
| `openhands_gpt-5/task-1.json` | `--layout "{harness}_{agent}/{task}.json"` |
| `openhands/gpt-5/run-1/task-1.json`, with several runs of each task | `--layout "{harness}/{agent}/run-{run}/{task}.json"` |
| `openhands/gpt-5/django/task-1.json`, with related tasks in one folder | `--layout "{harness}/{agent}/{group}/{task}.json"` |
| `gpt-5/task-1.json`, all from one harness | `--layout "{agent}/{task}.json"` |
| The jobs folder of Harbor | `--layout harbor` |

[Import your traces](import.md) has the list of formats, and a format that you can write yourself if your harness is not in it.

## 4. Act on the answer

One screen can hold all three answers, each for other pairs of agents. To look at one pair alone, add `--agents`:

<!-- run -->
```sh
halbrand check traces --agents careful,quick
```

<!-- printed -->
```text
Could the harness explain the differences between these agents?

NO. What sets these agents apart holds in both harnesses.
  Agents            Harness           Tasks          5 steps  10 steps  20 steps  40 steps
  careful vs quick  editor, terminal     60  within     100%      100%      100%      100%
                                             across     100%      100%      100%      100%
...
```

### After YES

Name the harness in what you say about these agents. Do not write "`twin-a` starts by running the program". Write "in the `terminal` harness, `twin-a` starts by running the program". The first sentence of the answer says which case you have:

- **"What sets these agents apart in one harness does not fully carry over to the other."** Compare the agents within one harness.
- **"These agents have no completed runs in the same harness"**: you cannot compare them yet. Run both in the same harness.
- **"These agents share one harness but ran most tasks in different versions of it"**: run both in the same version.
- **"The gap between the scores of these agents changes with the harness."** Name the harness with every score.

A YES does not mean that your traces are wrong. It also does not say which agent is better.

### After NO

You can say that the difference between the two agents holds in both harnesses. Name the two harnesses, because a NO says nothing about a third one. A NO also does not mean that the harness has no effect at all. A drop of less than 10 points still counts as NO.

If the answer is **"These agents act too much alike to tell apart"**, there is no difference to explain. This covers only the kind, order and number of their actions.

### After CAN'T TELL

This is not a weak YES or a weak NO. The first sentence says what is missing:

- **"These agents have completed runs in only one shared harness"**: name this harness in what you say, or run both agents on the same tasks in a second one.
- **"Too few independent tasks were run by both agents in both harnesses."** It takes at least 10. Plan for 100 or more.
- **"The harness may matter, but these tasks do not settle it."** Collect about as many tasks as the last line says. If that is too many for you, report the question as open.
- **"At least one of these agents has no completed run with a usable record of actions."** The text below the table of the import says why.

[Agent or harness?](harness-check.md) lists every answer.

## 5. Compare two versions of one agent

Did you change the prompt or the model of your agent? Run the old and the new version on the same tasks in the same harness. Then `halbrand diff traces-old traces-new` compares the two folders. To try it on the made-up traces, take `quick` for the new version of `careful`:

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

The old version solved 70.8% of its runs, and the new one 39.2%. The true loss is most likely between 19.8 and 42.6 points, so chance does not explain it. This answer needs traces that say whether the task was solved, and many do not. Without that, `diff` can only say whether the versions act differently. [Is the new version worse?](compare-versions.md) explains the rest of the screen.

## When it stops with an error

| The message says | What to do |
| --- | --- |
| `there is no folder` | Check the path. The command looks from the folder that you are in. |
| `matches the layout` | Your files are arranged in another way. [Say how](#your-folders-look-different) with `--layout`. |
| `a comparison needs at least two agents` | The folder holds one agent only. Name the folder that holds all harnesses. |
| `does not know what some tools in these traces do` | The message ends with lines for a file. Save them as `tools.toml`, replace each `"?"` by what the tool does, and add `--tools tools.toml`. |
| `none of the ... traces in ... can be read` | The message gives the most common reason. If it says that the format may not be supported, write the traces in [a format of your own](import.md). |
| `but the file says that it is` | The name of the file and its content name two different tasks. Rename the file, or write `*` instead of `{task}` in the layout. |
| `holds runs of several agents` | `diff` compares one agent on each side. Choose them with `--agents OLD,NEW`. |
| `already holds a study` | Choose another name after `--out`. |

## Where to go next

- [Agent or harness?](harness-check.md) shows a case with real agents and every answer that `check` can give.
- [Check agents in CI](pipelines.md) lets a pipeline stop on an answer.
- [Recognise an agent](recognise.md) trains a model that names agents, and tests it fairly.
- [Made-up studies to try](demos.md) has more agents whose answers are known.
