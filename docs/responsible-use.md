# Responsible Use

Halbrand studies how agents behave. The same methods can be pointed at people, or used to make claims the evidence does not support. Please keep to these limits.

## Do not treat a name as proof

In the [first study on real traces](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/swe_bench_harness/REPORT.md), no setup could name coding models reliably. Most of what told two models apart in one harness failed in another. Do not accuse someone of using an agent, or block or punish them, because of a result from Halbrand.

## Do not identify people without their agreement

- The enrolled-continuity functions compare a person with their own earlier recordings. They are experimental and meant for research with people who agreed to take part.
- How someone types, points and scrolls can be personal data, and in some places biometric data with its own legal rules. Check which rules apply before you record anything.
- Tell people what you record, why, and for how long. Set `retention_days`, and use `halbrand withdraw --delete` when someone changes their mind.

## Say what a result covers

- `halbrand check` looks at the type, order and number of actions. It does not say which agent is better.
- A label marked `self_declared` is only what the trace claimed. A renamed or swapped model would go unnoticed.
- Name the harnesses, their versions and the tasks when you publish a result. A different set can give a different answer.

## Check that you may use the traces

Public traces are not always free to share again. Check their licence, and look for private text in them. `halbrand import` keeps only action types and their order, but the original files stay as they are.
