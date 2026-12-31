# Halbrand

A **harness** is the program around a model, such as OpenHands or mini-swe-agent. It gives the model its tools and runs what the model asks for. An **agent** is what you compare. Most often this is the model, such as GPT-5, without its harness. While an agent works on a task, the harness writes what happens into a file, the **trace**.

Two AI agents behave differently in your traces. Could the harness explain the difference? Halbrand reads the traces and answers YES, NO or CAN'T TELL. Try it on made-up agents:

<!-- run -->
```sh
halbrand demo
```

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

[Get started](start.md) installs Halbrand, explains this screen and ends with an answer about your own traces.

## What do you want to know?

- **Is my result about the agents or the harness?** Read [Is it the agent or the harness?](harness-check.md)
- **Is the new version of my agent worse?** Read [Is the new version worse?](compare-versions.md)
- **Can I recognise an agent by its behaviour?** Read [Recognise an agent](recognise.md)

## Before you rely on it

Halbrand is alpha software. Its error rates are measured, for [the harness check](method-check.md) and for [the comparison of versions](method-diff.md). The [known issues](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md) say what does not work.
