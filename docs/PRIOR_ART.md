# Prior art

This page says which parts of Halbrand are new and which are not, and it lists the work that Halbrand builds on. The search ended on 30 December 2026. It may have missed something, so nothing here is a claim to be first.

## What is not new

- **The harness changes the score.** The harness is the program around the model, also called the scaffold. Entries [37] to [43] measure this. Some of them split the score into a part for the model, a part for the harness and a part for the combination.
- **The harness changes the traces.** Entries [44] to [47] describe how agents act in one harness or in several.
- **Learning in one harness and testing in another.** This is the test that `halbrand check` runs on traces. Known By Their Actions [13] did it before, for web agents. Its classifier named six models well in the harness it had learned from. In the other harness it did about as well as a guess.
- **Asking whether a gap in scores changes with the harness.** `halbrand check` does this if the runs have scores. Coding Agents Have Converged [42] did it before, with a similar test.
- **Recognising agents**, even in a harness that the classifier never saw. Say Shibboleth [35] learns in two harnesses and still names the model almost as well in a third.
- **The parts of the audit.** Entry [22] has the errors that no model can avoid, and [26] the problem that the audit solves. Entries [7], [8] and [24] have models that may stay silent. Entries [19] to [21] choose which runs to add.

## What Halbrand adds

**The harness check** lets you ask this about your own traces of coding agents. It answers for each pair of agents and each cutoff. It allows for a small number of tasks and for many comparisons at once, and it can answer CAN'T TELL. It also points out agents that never ran in the same harness, or in the same version of it. We found no other tool among these sources that does this.

**The audit** answers one question before you train a model: if you want a certain number of tasks to be named completely right, how many outsiders must then get a name too? It answers this for the features you chose and for what was known at the cutoff. We found no other tool among these sources that answers it.

## Where the sources disagree

- **How much the harness matters.** In [37], it moves scores more than the model does. In [41], the model matters most. Both are about scores. On traces, `halbrand check` is about how agents act, so a YES there does not mean that a ranking by score would change.
- **Whether agents can be recognised in another harness.** In [35] they can. In [our study on real traces](https://github.com/myselfadityaranjan/halbrand/tree/main/studies/swe_bench_harness), telling two models apart became much harder. But our study learned in one harness and read only the type, order and number of actions. The other one sets traps that make a model give away its name and its style. What carries over depends on what you record.

## Find a source by topic

| Topic | Entries |
| --- | --- |
| How the harness changes scores | 37 to 43 |
| How agents act, and tools that read their traces | 2, 44 to 50 |
| Recognising agents | 1, 13 to 18, 35, 36 |
| Recognising people by how they behave | 3, 4, 9, 12, 32, 33 |
| Models that may stay silent | 7, 8, 11, 24, 25, 34 |
| What no model can do | 22, 26, 29, 30, 31 |
| Which data to collect | 19, 20, 21 |
| Testing in other conditions, and on matched sets | 6, 23 |
| What was known at which time, and early decisions | 5, 27, 28 |
| File format | 10 |

## Sources

1. [Known By Their Actions: project results](https://github.com/KabakaWilliam/known_actions#results). Lugoloobi et al. The project's own results by task and site. See also the paper [13].
2. [AgentLab, ServiceNow](https://github.com/ServiceNow/AgentLab). Runs experiments with web agents, with benchmarks and advice on repeating them.
3. [Bob: Pipeline Simple](https://www.idiap.ch/software/bob/docs/bob/bob.bio.base/v7.1.0/pipeline_simple_intro.html). Idiap Research Institute. Trains, enrols references and compares new samples with them.
4. [Keystroke Verification Challenge](https://arxiv.org/abs/2311.06000). Stragapede et al. How to test whether typing tells who someone is, and whether the test is fair to all groups.
5. [Feast: Feature retrieval](https://docs.feast.dev/v0.60-branch/getting-started/concepts/feature-retrieval). Gives the features of a past moment, from the times of the events. Halbrand also asks when each event became known.
6. [WILDS: A Benchmark of in-the-Wild Distribution Shifts](https://proceedings.mlr.press/v139/koh21a.html). Koh et al., ICML 2021. Tests models on data from other places and times than those they learned from.
7. [Selective Classification for Deep Neural Networks](https://arxiv.org/abs/1705.08500). Geifman and El-Yaniv, NeurIPS 2017. How many errors remain if a model may stay silent, and how often it then answers.
8. [Towards Open Set Deep Networks](https://arxiv.org/abs/1511.06233). Bendale and Boult, CVPR 2016. An early way to reject classes that the model never saw.
9. [Insights from BB-MAS](https://arxiv.org/abs/1912.02736). Belman et al. How the same people behave on a desktop, a tablet and a phone.
10. [Apache Parquet: Overview](https://parquet.apache.org/docs/overview/). Apache Software Foundation. The open file format of the tables in a `.hb` study.
11. [scikit-learn: Probability calibration](https://scikit-learn.org/stable/modules/calibration.html). How to check whether the probabilities of a model are right, on data of their own.
12. [NIST SP 800-63B-4: Session monitoring](https://pages.nist.gov/800-63-4/sp800-63b/session/). What to consider for privacy if you record how people behave.
13. [Known By Their Actions: revised paper](https://arxiv.org/html/2605.14786v2). Lugoloobi et al., 2026, v2. Appendix B.6 learns to name six models in one browser harness and tests in the other. Macro-F1 (the mean score over the six models) falls from between 0.80 and 0.83 to between 0.10 and 0.21, where guessing gives about 0.17. Learning from both harnesses brings it back to between 0.74 and 0.81. Table 15 covers transfer between tasks.
14. [FP-Agent: Fingerprinting AI Browsing Agents](https://arxiv.org/abs/2605.01247). Wang, Shafiq, and Vekaria. A controlled study of browsing agents and people.
15. [Whose Agent Are You?](https://arxiv.org/abs/2606.20910). Kang et al. Tells web agents apart by network and browser traces.
16. [Who Is Behind the Harness? (LIDAR)](https://arxiv.org/abs/2609.28559v2). Wang et al., November 2026 revision. Gives coding agents pairs of small tasks, in three harnesses, and also tests models that it does not know.
17. [AgenTag: Attribution of AI Coding Agents](https://arxiv.org/abs/2608.00966). Ghaleb. Names coding agents from their pull requests, with unknown agents and people among them.
18. [agent-attribution-eval: independent implementation](https://github.com/calvinm7/agent-attribution-eval). Public repository by calvinm7. Notes on repeating such studies, with limits and tests in other settings.
19. [NIST / SEMATECH: Mirror-image foldover designs](https://itl.nist.gov/div898/handbook/pri/section3/pri3381.htm). Handbook §5.3.3.8.1. Which runs to add so that two mixed-up effects can be told apart.
20. [Assessing and Remedying Coverage for a Given Dataset](https://arxiv.org/abs/1810.06742). Asudeh, Jin, and Jagadish. Finds combinations that a dataset lacks, and plans what to collect.
21. [Active Learning with Combinatorial Coverage](https://arxiv.org/abs/2302.14567). Katragadda et al. Chooses new data by the combinations that are missing, whatever the model.
22. [Learning Certifiably Optimal Rule Lists: CORELS](https://www.seltzer.com/assets/publications/corels-kdd-2017.pdf#page=7). Angelino et al., §3.10. If the same input has different labels, some errors cannot be avoided. This gives a lower limit for them.
23. [Evaluating Models' Local Decision Boundaries via Contrast Sets](https://aclanthology.org/2020.findings-emnlp.117/). Gardner et al. Counts a set of similar examples only if the model gets all of them right.
24. [SCOD: From Heuristics to Theory](https://arxiv.org/abs/2403.16916). Franc, Paplham, and Prusa. When to stay silent if some samples come from elsewhere.
25. [Fair Classifiers that Abstain without Harm](https://arxiv.org/abs/2310.06205). Yin et al. Decides where a model stays silent so that no group is harmed, and whether that is possible at all.
26. [The Densest k-Subhypergraph Problem](https://arxiv.org/abs/1605.04284). Chlamtáč et al. Describes the problem called Minimum *p*-Union, which the audit solves.
27. [Classifiers With a Reject Option for Early Time-Series Classification](https://arxiv.org/abs/1312.3989). Hatami and Chira. Decides early, or waits for more data.
28. [TEASER: Early and accurate time series classification](https://link.springer.com/article/10.1007/s10618-020-00690-z). Schäfer and Leser. Weighs an early answer against a right one.
29. [Symbolic synthesis of observability requirements](https://es-static.fbk.eu/people/bozzano/publications/astra2011.pdf). Which sensors a system needs, at which cost, to tell its hidden states apart.
30. [Classifier-independent Lower-Bounds for Adversarial Robustness](https://arxiv.org/abs/2006.09989). Dohmatob. Limits on the error that hold for every classifier.
31. [Gurobi: Infeasibility analysis](https://docs.gurobi.com/projects/optimizer/en/current/features/infeasibility.html). Finds the demands that contradict each other, and how far to loosen them.
32. [UK NCSC: Measuring biometric performance](https://www.ncsc.gov.uk/collection/biometrics/measuring-performance). How to count wrong matches, wrong refusals and the effort for users.
33. [US12147526B2: Cross-device biometric verification](https://patents.google.com/patent/US12147526B2/en). A patent on carrying features from one device to another. We read it only to compare the methods.
34. [Reject option models comprising out-of-distribution detection](https://arxiv.org/abs/2307.05199). Franc, Prusa, and Paplham. One rule for when to answer, when to stay silent, and when a sample comes from elsewhere.
35. [Say Shibboleth: Fingerprinting the LLMs and Harnesses Behind Agentic Attacks](https://arxiv.org/abs/2611.12386v2). Pasquini et al., November 2026, v2. Honeypot traps that name the attacker's model (15 candidates) and harness (four). Accuracy is also reported with one harness or one task family held out of training. The authors note that one of their models ran in only one harness, so the two are confounded there, which is the overlap `halbrand check` looks for.
36. [On the Internet, Nobody Knows You're an LLM Bot](https://arxiv.org/abs/2606.30119). Fayolle et al., June 2026. Tells six web agents apart from people and from each other using network, TLS, and browser traces of their visits. It identifies the tool rather than the model: changing the model had no significant effect on the TLS fingerprint. Behaviour is left to future work, and no agent or environment is held out of training.
37. [Stop Comparing LLM Agents Without Disclosing the Harness](https://arxiv.org/abs/2605.23950). Zhang et al., May 2026. Position paper that asks authors to publish a "Harness Card" and to test at least two models in two harnesses. In its own test of three models in three harness configurations on 100 SWE-bench Verified tasks, six of nine comparisons between two models changed order with the harness.
38. [The Scaffold Effect in Coding Agents](https://arxiv.org/abs/2607.22585). Vats and Golev, June 2026, preliminary work. Runs two models in three harnesses on 50 Terminal-Bench Pro tasks. Solve rates differ little and mostly within chance, but tokens per solved task differ by up to about 40 times, and the kind of failure follows the harness rather than the model.
39. [Agent Evaluation Reliability: More Tasks Won't (Always) Fix An Agent Leaderboard](https://arxiv.org/abs/2610.00651). Hardy et al., September 2026. Measures on 22 benchmarks how well a ranking of models would hold up with other harnesses. Rankings of model and harness together are reliable, rankings of models alone much less so, and adding tasks does not repair that when there are only a few harnesses.
40. [Holistic Agent Leaderboard](https://arxiv.org/abs/2510.11977). Kapoor et al., October 2025. Runs nine models on nine benchmarks, 21,730 runs in all, and reports cases where the better harness depends on the model. It also searches 1,634 transcripts for behaviours such as shortcuts, with a language model and Docent [48].
41. [Model or Scaffold? Decomposing the Ability of AI Coding Agents with Explanatory Item Response Theory](https://arxiv.org/abs/2611.41619). Bulut, November 2026. Estimates ability from solved and unsolved tasks on two public leaderboards and splits it into model, harness and combination. Where models and harnesses overlap enough on SWE-bench Verified, the shares are 81%, 14% and 5%, with wide intervals. The effect of the combination is small but real. It uses no traces.
42. [Coding Agents Have Converged](https://arxiv.org/abs/2609.17394). Liu et al., September 2026, v2 December 2026. Section 4.2 asks whether the effect of the harness on the score depends on the model, which is the same as asking whether the gap between two models changes with the harness. On the same 500 SWE-bench Verified tasks, with a bootstrap over tasks and Holm's correction for several tests, it does in six of nine cases.
43. [Agent psychometrics](https://arxiv.org/abs/2604.00594). Ge et al., April 2026, v2 July 2026. Predicts whether an agent solves a task from separate abilities for the model and the harness. It assumes that the two add up. [41] tests that assumption and finds a small but real departure from it.
44. [What Resolve Rate Hides: Trajectory Structure Diagnostics for Coding Agents](https://arxiv.org/abs/2607.06184). Shu et al., July 2026. Turns 2,500 SWE-bench Verified traces into nine action types and compares runs of the same task by fixed rules. With the harness changed and the model kept, the choice of files differed in 93.0% of comparisons for GPT-5.4 and in 18.6% for Opus 4.6. It does not test whether a difference between two models carries over to another harness.
45. [Agent trajectories as programs](https://arxiv.org/abs/2606.16988). Oderinwale, June 2026, v2 November 2026. Names which of ten agents made a trace with 85.7% accuracy, and comes with a library, `procgrep`. Most of its models ran in one harness only. For one model in two harnesses, it measures how far the actions differ. It does not test whether a classifier, or a difference between two agents, carries over to another harness. The library measures how much runs of one unchanged agent differ, so that a small difference is not mistaken for a real one.
46. [Interpreting Coding Agents Through Their Behavioral Trajectories](https://arxiv.org/abs/2611.17440). Badertdinov and Golubev, November 2026. Describes 125 agents by their actions in 143,209 traces. Agents in the same harness with nearly equal solve rates still act differently. A model in another harness counts as another agent, and transfer between harnesses is not tested.
47. [Failure is a Process: The Anatomy of CLI Coding Agent Trajectories](https://arxiv.org/abs/2607.09510). Zhao et al., July 2026, v2 December 2026. Labels where and why runs fail, for seven models in each of three harnesses on Terminal-Bench. The 1,794 labelled traces are public. It compares failure types and does not test transfer between harnesses.
48. [Docent](https://docs.transluce.org/introduction). Transluce. Lets a language model read, search and group agent traces, and compares models by database query or by reading. The pages we read describe no test across harnesses.
49. [Inspect Scout](https://meridianlabs-ai.github.io/inspect_scout/). Meridian Labs. Runs scanners, by language model or by pattern, over agent transcripts from many sources. The pages we read describe no test across harnesses.
50. [agent-regress-cli](https://pypi.org/project/agent-regress-cli/). Paul and Nandy, 2026, version 0.1.9. Compares the scores of two versions of an agent, with a significance test, an interval and an exit code for pipelines. It reads scores and not traces. It does not ask whether a difference depends on the harness.
