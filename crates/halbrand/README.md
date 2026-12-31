# halbrand

Find out whether a comparison between AI agents is about the agents or about the harness they ran in.

Put the traces of your agents in a folder as `harness/agent/task.json`. This reads them and asks:

```rust,no_run
use halbrand::{ImportOptions, Study};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (study, _) = Study::import("traces", "from-rust.hb", &ImportOptions::default())?;
    println!("{}", study.check()?);
    Ok(())
}
```

This is the answer for two agents that worked on the 500 tasks of SWE-bench Verified in two harnesses:

```text
YES. What sets these agents apart in one harness does not fully carry over to the other.
  Agents                Harness          Tasks          5 steps  10 steps  20 steps  40 steps
  gpt-5 vs qwen3-coder  mini, openhands    500  within      91%       96%       98%       99%
                                                across      40%       31%       49%       90%
  gpt-5 vs qwen3-coder: lost at 5, 10 and 20 steps; not settled at 40 steps.
  The number of actions alone shows this for gpt-5 vs qwen3-coder. A step limit in one harness
  can do that, or several actions in one step.
  -> Compare them within one harness at a time, and say which.
```

A `Study` can do more: `plan` splits its tasks, `audit` says what a model could reach at best, `fit` trains models that recognise the agents, and `test` scores them on tasks that were kept for it. `halbrand::demo` makes studies to try, with agents whose differences are known.

The same steps are available from Python. [The documentation](https://github.com/myselfadityaranjan/halbrand/tree/main/docs) explains what each answer means and how often it is wrong. Halbrand is young: read the [known issues](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md) before you rely on a result.
