# Responsible use

Halbrand studies how agents behave. The same methods can be used on people, or used for claims that the evidence does not support. Please keep to these limits.

## Do not treat a name as proof

A model that names agents can be wrong. In [the first study on real traces](https://github.com/myselfadityaranjan/halbrand/tree/main/studies/swe_bench_harness), no model could name coding agents reliably. Most of what told two models apart in one harness failed in the other.

Do not accuse, block or punish anyone because of a result from Halbrand.

## Do not identify people without their agreement

- Ask people before you record them. Tell them what you record, why, and for how long.
- Check the law first. How someone types, points and scrolls can be personal data. In some places it is biometric data, with rules of its own.
- Set `retention_days` in the study, and delete the data in time.
- If someone changes their mind, use `halbrand withdraw --delete`.
- The functions that [compare a person with their own earlier sessions](continuity.md) are experimental. Use them only for research, with people who agreed to take part.

## Say what a result covers

- `halbrand check` looks at the type, order and number of actions, up to the last cutoff. It does not say which agent is better.
- Name the harnesses, their versions and the tasks when you publish a result. Other harnesses, versions or tasks can give another answer.
- An import takes the name of the agent from the trace or its path. Halbrand warns if a trace names another model than the agent. If the trace itself is wrong or names no model, Halbrand cannot notice it.

## Check that you may use the traces

Public traces are not always free to share again. Check their licence, and look for private text in them. `halbrand import` stores no messages and no code, but it leaves the original files as they are. Read `report/import.json` before you share a study: it names files, tools and programs from the traces.
