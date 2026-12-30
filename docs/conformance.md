# Conformance

Twelve mistakes can make a study of agents look right when it is wrong. A release of Halbrand must notice each of them.

One test puts all twelve into complete studies, one at a time. It runs each study as a user would, from Python or the command line. Next to most of the faulty studies stands a sound one, which must still work. So Halbrand cannot pass by refusing everything.

| | What is wrong with the study | What Halbrand must do |
| --- | --- | --- |
| 1 | Each agent ran in a harness of its own | Refuse to train, and list the runs that are missing. If you train anyway, the report calls it a negative control. |
| 2 | A task is in both training and test, under two names | Refuse to plan, and name two of the runs |
| 3 | An event happened before the cutoff but arrived after it | Leave it out at this cutoff, and use it at a later one |
| 4 | The source gives only totals, and the order of the events is made up | Refuse features that need the order, and still allow counts |
| 5 | A task can be solved in each harness alone, but not in both at once | Say that no view passes. An [outsider](concepts.md#listed-agent-and-outsider) that stands in the way of two tasks counts once. |
| 6 | Outsiders look like a listed agent, or two listed agents look the same | Count every outsider that would get a name, or say `impossible`. A search that was stopped is `unresolved`. |
| 7 | The model never gives a name | Report that it named nobody, with no error rate, and fail the check of how many runs were named |
| 8 | The test uses a device that training never saw | Keep the model and its limits as they were, and report the new device on its own |
| 9 | Some runs left nothing behind | Count them in every total, and say why they are empty |
| 10 | The stored model expects its inputs in another order | Refuse the model, even though the number of inputs is right |
| 11 | The recorder lost events | Give the run no name, and say how many events were lost |
| 12 | A person takes back their data | Block everything made from it, delete it on request, and train again without it |

For studies of agents, fault 8 is a new platform. For [the continuity of a user](continuity.md), only the functions are tested, because this has no steps of its own in a study yet.

## Run it yourself

[Set up the project](https://github.com/myselfadityaranjan/halbrand/blob/main/CONTRIBUTING.md), and then run:

```sh
pytest tests/test_conformance_study.py tests/test_conformance_12.py
```

The first file has the complete studies. The second one tries the functions underneath. In both, the test of fault 1 is called `test_fault_01_runner_shortcut`, and so on.
