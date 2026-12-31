# Concepts

This page explains the words that all other pages use. After that it says how Halbrand handles time, and what it answers when it does not know.

## Glossary

### Agent

What you compare or want to recognise. Most often this is a language model, such as GPT-5. It can also be one version of a program that uses a model.

### Model

On the pages about [recognising agents](recognise.md), a model is the small classifier that `halbrand fit` trains to name agents. On the other pages, it is the language model inside an agent, such as GPT-5.

### Harness

The program around a model, such as OpenHands or mini-swe-agent. It gives the model its tools and runs what the model asks for. In the files and settings of a study it is called `runner`.

### Task

The job that an agent gets, such as one bug to fix. Agents can only be compared on tasks that they all worked on.

### Run

One attempt by one agent at one task in one harness. The file that records it is a **trace**. Files and reports call a run a **trial**.

### Study

A folder whose name ends in `.hb`. It contains the runs, the settings in `study.toml`, and the reports of every command that you ran on it. [Files of a study](data-contract.md) describes what is inside.

### Step

One action of an agent, such as reading a file or running the tests. Steps are counted from the start of the run. On the pages about [recognising agents](recognise.md), a step is also one of the commands `plan`, `audit`, `fit` and `test`.

### Event

One entry in the record of a run, with its time. Each step is an event. On a web page, a click or a movement of the pointer is one.

### Cutoff

The point in a run up to which Halbrand looks, for example 20 steps or 800 milliseconds. What comes later is ignored.

### View

One way to turn a run into numbers. `counts_v1` counts how often each action was used, and `order_v1` counts which action followed which. `order_v1@20` is this view with a cutoff of 20 steps. [What each view measures](features.md) lists them all.

### Key

What a view sees of one run, written as text. If two runs have the same key, no rule that reads this view can tell them apart.

### Listed agent and outsider

A **listed agent** is one that a model may name. Reports also call it a **known** agent. An **outsider** is any other agent. For an outsider, the right answer is no name. A study needs runs by outsiders to find out how often a model gives them a name by mistake.

### Block

One task with all runs of the listed agents on it, in every harness. A block is **complete** if every listed agent gets its right name in all of these places. One wrong or missing name is enough to spoil it.

### Group

Tasks that belong together, such as those of one repository. They are not independent, so the tasks of a group count as one piece of evidence. Without groups, each task counts on its own.

### Part

The share of the tasks that is used for one purpose. A model learns from the `fit` part. The other parts choose between models (`selection`), decide when a model may give a name (`calibration`) and measure how good it is (`test`). Reports call the runs of the `fit` and `selection` parts the **development** runs. A group is never spread over two parts. [Which tasks go where](plan.md#which-tasks-go-where) has the numbers.

### Sealed test

The runs of the `test` part. Once a study is planned, only `halbrand test` looks at what the agents did in them, and it counts how often.

### Naming gate

The rule that decides whether a model gives a name or stays silent. [When a model may give a name](protocols.md#when-a-model-may-give-a-name) explains it.

### Recording setup

Everything that is known about a run apart from what the agent did: the harness, its version, the platform, and fields of your own. If the setup differs between two agents, a model can learn the setup instead of the agent.

### Negative control

A model that was trained although the study cannot support it, for example because two agents never shared a harness. Its reports say so. A good score of such a model shows how misleading the data are.

## What a study can claim

`claim` in `study.toml` says what the names of the agents stand for. It is your own statement. Halbrand repeats it in every result and does not check it.

| `claim` | The question | What Halbrand offers |
| --- | --- | --- |
| `model_family` | Which kind of model was it? | A study |
| `model_release` | Which exact release was it? | A study |
| `enrolled_continuity` | Is this still the same person? | [Experimental functions](continuity.md), no study |
| `operator_mode` | Was it a person or a program? | Nothing |
| `runner` | Which harness was it? | Nothing |

A study with one of the last three claims is refused.

## The two clocks

An event has two times:

- `occurred_ms` says when it happened.
- `available_ms` says when it arrived where it is used.

The second one decides what a cutoff lets through. Say an agent opens a file after 440 ms, and the event arrives after 460 ms. With a cutoff of 450 ms, Halbrand does not see it. A program that had to answer after 450 ms would not have seen it either. If only the first time counted, a study would promise results that nobody can reach in use.

Many traces record the order of the steps and no times. Both fields then contain the number of the step, and the cutoffs are numbers of steps.

These rules apply to every event:

- **It cannot arrive before it happened.** Such a record is refused.
- **A correction counts from its own arrival.** At an earlier cutoff, the old version is used.
- **A copy counts once.** If an event was sent twice, the first arrival is used.
- **Two versions that contradict each other are left out.** The run is then `degraded`, unless a later correction settles it.
- **Nothing is measured across a gap.** If events are missing, or recording was paused, the actions before and after are not neighbours. [Where a recording is cut](features.md#where-a-recording-is-cut) lists all cases.

The order in which you store the events changes nothing. Neither does an event that arrives after the cutoff.

## When there is no name

Silence is an answer of its own, and never counts as "not one of the listed agents". Every result has a `state`:

| `state` | Meaning |
| --- | --- |
| `issued` | There is a result. For a model, this means that it gave a name. |
| `abstain` | There was enough to see, but the model could not decide, or was not allowed to. |
| `insufficient` | There was too little to see at the cutoff, or the run did not finish. |
| `unsupported` | The view does not work for this kind of recording. |
| `degraded` | Events were lost, or contradict each other. |

`reason` next to it says more. A test never drops a run that got no name. It counts as silent.
