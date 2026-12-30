# Halbrand Prior Art & Research Notes

Research cutoff: 29 December 2026. Each numbered entry links to the public source informing Halbrand's architecture and novelty boundaries.

## Scope of Contribution

Halbrand's candidate contribution is a unified, reusable pre-training development audit for one precisely defined question: given a permitted observation view and a service-availability cutoff, what is the fewest number of unfamiliar (outsider) trials that must be named to complete at least `k` matched task blocks correctly across runners, when no known trial may receive a wrong name?

Individual building blocks—agent attribution, cross-runner transfer checks, active coverage repair, contrast consistency, selective classification with OOD rejection, equivalent-point bounds, Minimum *p*-Union optimization, and 1-to-1 biometric enrollment protocols—each have established prior art credited below.

Recognising agents, even in a harness the classifier has never seen, is not a Halbrand contribution. Say Shibboleth [35] trains on two harnesses, tests on a third, and still names the model almost as well. This does not contradict [Halbrand's study on real traces](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/swe_bench_harness/REPORT.md), where telling two models apart fell to about chance in the other harness. That study trained on one harness and read only the type and order of actions, while [35] sets traps that draw out the model's name and its writing. What carries over depends on the evidence recorded, which is the question Halbrand asks before training.

## Annotated Reference Index

1. [Known By Their Actions · project results](https://github.com/KabakaWilliam/known_actions#results) — Lugoloobi et al. Project repository supplying task and site comparisons. See also the revised paper [13].
2. [AgentLab, ServiceNow](https://github.com/ServiceNow/AgentLab) — Browser experiment orchestration, benchmarks, and reproducibility considerations.
3. [Bob · Pipeline Simple](https://www.idiap.ch/software/bob/docs/bob/bob.bio.base/v7.1.0/pipeline_simple_intro.html) — Idiap Research Institute. Training, reference enrollment, and probe comparisons.
4. [Keystroke Verification Challenge](https://arxiv.org/abs/2311.06000) — Stragapede et al. Benchmark protocols and fairness evaluation in keystroke verification.
5. [Feast · Feature retrieval](https://docs.feast.dev/v0.60-branch/getting-started/concepts/feature-retrieval) — Historical feature retrieval and event timestamps; Halbrand adds strict two-clock service-availability cutoffs.
6. [WILDS · A Benchmark of in-the-Wild Distribution Shifts](https://proceedings.mlr.press/v139/koh21a.html) — Koh et al., ICML 2021. Evaluation across environments and distribution shifts.
7. [Selective Classification for Deep Neural Networks](https://arxiv.org/abs/1705.08500) — Geifman and El-Yaniv, NeurIPS 2017. Coverage and error under rejection.
8. [Towards Open Set Deep Networks](https://arxiv.org/abs/1511.06233) — Bendale and Boult, CVPR 2016. Precedent for rejecting unknown classes.
9. [Insights from BB-MAS](https://arxiv.org/abs/1912.02736) — Belman et al. Cross-device behavior across desktop, tablet, and phone.
10. [Apache Parquet · Overview](https://parquet.apache.org/docs/overview/) — Apache Software Foundation. Open column-oriented storage used in `.hb` bundles.
11. [scikit-learn · Probability calibration](https://scikit-learn.org/stable/modules/calibration.html) — Reliability diagrams and independent calibration partitions.
12. [NIST SP 800-63B-4 · Session monitoring](https://pages.nist.gov/800-63-4/sp800-63b/session/) — Privacy implications of collecting and processing behavioral characteristics.
13. [Known By Their Actions · revised paper](https://arxiv.org/html/2605.14786v2) — Lugoloobi et al., 2026, v2. Tables 15 and 16 cover task and cross-runner transfer and withheld models.
14. [FP-Agent · Fingerprinting AI Browsing Agents](https://arxiv.org/abs/2605.01247) — Wang, Shafiq, and Vekaria. Controlled study of browsing agents and human users.
15. [Whose Agent Are You?](https://arxiv.org/abs/2606.20910) — Kang et al. Network and browser evidence for distinguishing configured web agents.
16. [Who Is Behind the Harness? · LIDAR](https://arxiv.org/abs/2609.28559v2) — Wang et al., November 2026 revision. Paired coding probes, three harnesses, and unregistered models.
17. [AgenTag · Attribution of AI Coding Agents](https://arxiv.org/abs/2608.00966) — Ghaleb. Open-world attribution, human comparisons, and enrollment using pull-request evidence.
18. [agent-attribution-eval · independent implementation](https://github.com/calvinm7/agent-attribution-eval) — Public repository by calvinm7. Reproduction notes, thresholds, transfer checks, and limitations.
19. [NIST / SEMATECH · Mirror-image foldover designs](https://itl.nist.gov/div898/handbook/pri/section3/pri3381.htm) — Handbook §5.3.3.8.1. Adding runs to separate confounded effects in fractional designs.
20. [Assessing and Remedying Coverage for a Given Dataset](https://arxiv.org/abs/1810.06742) — Asudeh, Jin, and Jagadish. Finding gaps and planning additional records for categorical coverage.
21. [Active Learning with Combinatorial Coverage](https://arxiv.org/abs/2302.14567) — Katragadda et al. Classifier-independent data selection using combinatorial coverage.
22. [Learning Certifiably Optimal Rule Lists · CORELS](https://www.seltzer.com/assets/publications/corels-kdd-2017.pdf#page=7) — Angelino et al., §3.10. Equivalent-point unavoidable error lower bounds.
23. [Evaluating Models' Local Decision Boundaries via Contrast Sets](https://aclanthology.org/2020.findings-emnlp.117/) — Gardner et al. Contrast consistency requiring all members of a matched set to pass.
24. [SCOD · From Heuristics to Theory](https://arxiv.org/abs/2403.16916) — Franc, Paplham, and Prusa. Selective classification in the presence of out-of-distribution samples.
25. [Fair Classifiers that Abstain without Harm](https://arxiv.org/abs/2310.06205) — Yin et al. Integer programming, constrained abstention, and group feasibility analysis.
26. [The Densest k-Subhypergraph Problem](https://arxiv.org/abs/1605.04284) — Chlamtáč et al. Formalizes the Minimum *p*-Union combinatorial optimization problem underlying `estel`.
27. [Classifiers With a Reject Option for Early Time-Series Classification](https://arxiv.org/abs/1312.3989) — Hatami and Chira. Early classification with deferral to later evidence.
28. [TEASER · Early and accurate time series classification](https://link.springer.com/article/10.1007/s10618-020-00690-z) — Schäfer and Leser. Trading decision latency against classification accuracy.
29. [Symbolic synthesis of observability requirements](https://es-static.fbk.eu/people/bozzano/publications/astra2011.pdf) — Sensor selection and cost for distinguishing ambiguous hidden system states.
30. [Classifier-independent Lower-Bounds for Adversarial Robustness](https://arxiv.org/abs/2006.09989) — Dohmatob. Classifier-independent error bounds in a formal setting.
31. [Gurobi · Infeasibility analysis](https://docs.gurobi.com/projects/optimizer/en/current/features/infeasibility.html) — Conflict extraction and feasibility relaxation concepts.
32. [UK NCSC · Measuring biometric performance](https://www.ncsc.gov.uk/collection/biometrics/measuring-performance) — False matches, false nonmatches, and user-burden accounting.
33. [US12147526B2 · Cross-device biometric verification](https://patents.google.com/patent/US12147526B2/en) — Published technical disclosure of cross-device feature transfer (reviewed for method overlap only).
34. [Reject option models comprising out-of-distribution detection](https://arxiv.org/abs/2307.05199) — Franc, Prusa, and Paplham. Joint acceptance, rejection, and OOD criteria.
35. [Say Shibboleth · Fingerprinting the LLMs and Harnesses Behind Agentic Attacks](https://arxiv.org/abs/2611.12386v2) — Pasquini et al., November 2026, v2. Honeypot traps that name the attacker's model (15 candidates) and harness (four). Accuracy is also reported with one harness or one task family held out of training. The authors note that one of their models ran in only one harness, so the two are confounded there, which is the overlap `halbrand check` looks for.
36. [On the Internet, Nobody Knows You're an LLM Bot](https://arxiv.org/abs/2606.30119) — Fayolle et al., June 2026. Tells six web agents apart from people and from each other using network, TLS, and browser traces of their visits. It identifies the tool rather than the model: changing the model had no significant effect on the TLS fingerprint. Behaviour is left to future work, and no agent or environment is held out of training.
