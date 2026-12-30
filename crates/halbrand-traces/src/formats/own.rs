//! The format of Halbrand itself: one object on each line, for a step or for the end of a run.

use std::borrow::Borrow;
use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::{Line, Traces};
use crate::action::Action;
use crate::recorder::{Recorder, Step};
use crate::time::millis;
use crate::tools::Meaning;
use crate::trace::{Context, Origin, Outcome, Trace, TraceError};

/// The fields that every line needs, because they say which run it belongs to.
const RUN: [&str; 3] = ["harness", "agent", "task"];
const STEP: [&str; 5] = ["action", "tool", "arguments", "step", "time"];
const END: [&str; 5] = ["status", "reason", "score", "solved", "cost_usd"];

/// Whether a file was meant for this format, judged by its first lines, even if something in them
/// is wrong. One line must have all names of a run, or the first one `some` of them and say what
/// happened.
pub(crate) fn is_own<V: Borrow<Value>>(lines: impl IntoIterator<Item = V>, some: usize) -> bool {
    let mut is_first = true;
    lines.into_iter().any(|line| {
        let has = |name: &&str| line.borrow().get(name).is_some();
        let names = RUN.iter().filter(|name| has(name)).count();
        let says = std::mem::take(&mut is_first) && ["action", "tool", "status"].iter().any(has);
        names == 3 || names >= some && says && !has(&"history")
    })
}

/// What the lines of one run have in common.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    harness: String,
    agent: String,
    task: String,
    /// The number or name of the repeat.
    repeat: Option<String>,
    /// Tasks of two groups are different ones, even if they have the same name.
    group: Option<String>,
}

struct Run<'a> {
    first_line: usize,
    version: Option<String>,
    recorder: Recorder<'a>,
    steps: Vec<Numbered>,
    end: Option<End>,
}

/// A step that waits for the others, because its number says where it belongs.
struct Numbered {
    line: usize,
    number: Option<u64>,
    at: Option<i64>,
    tool: String,
    step: Step,
}

struct End {
    line: usize,
    cut_short: bool,
    reason: Option<String>,
    outcome: Outcome,
}

pub(super) fn read(
    lines: impl Iterator<Item = Result<Line, TraceError>>,
    context: Context,
) -> Traces {
    let mut runs: Vec<(Key, Run)> = Vec::new();
    let mut places: BTreeMap<Key, usize> = BTreeMap::new();
    for line in lines {
        let (line, data) = line?;
        let fields = Fields::new(line, &data)?;
        let key = fields.run()?;
        let place = *places.entry(key.clone()).or_insert_with(|| {
            let run = Run {
                first_line: line,
                version: None,
                recorder: Recorder::new(context.tools.of(None, &key.harness)),
                steps: Vec::new(),
                end: None,
            };
            runs.push((key, run));
            runs.len() - 1
        });
        fields.add_to(&mut runs[place].1)?;
    }
    all_say_the_group(&runs, &places)?;
    let traces = runs.into_iter().map(|(key, run)| trace(key, run));
    traces.collect()
}

/// Refuses a run of which only some lines name the group, because it would become two runs.
fn all_say_the_group(runs: &[(Key, Run)], places: &BTreeMap<Key, usize>) -> Result<(), TraceError> {
    // Those without a group come first, and right before the same run with one.
    let mut keys = places.iter().zip(places.iter().skip(1));
    let split = keys.find(|((without, _), (with, _))| {
        let same = Key {
            group: None,
            ..(*with).clone()
        };
        with.group.is_some() && **without == same
    });
    let Some(((_, without), (_, with))) = split else {
        return Ok(());
    };
    let (without, with) = (runs[*without].1.first_line, runs[*with].1.first_line);
    Err(problem(
        without,
        &format!(
            "this line has no 'group', but line {with} of the same run does. Name it on every line \
             of the run"
        ),
    ))
}

fn trace(key: Key, mut run: Run) -> Result<Trace, TraceError> {
    in_order(&mut run.steps)?;
    let mut recorder = run.recorder;
    if run.steps.is_empty() {
        // The run is known to have ended, so its agent was idle.
        recorder.request();
    }
    for step in run.steps {
        recorder.add(step.tool, step.step, step.at);
    }
    let cut_short = run.end.as_ref().filter(|end| end.cut_short);
    let actions = match cut_short {
        Some(end) => Err(TraceError::CutShort {
            reason: end.reason.clone(),
        }),
        None => Ok(recorder.finish(run.version.clone())),
    };
    Ok(Trace {
        origin: Origin {
            harness: Some(key.harness),
            harness_version: run.version,
            agent: Some(key.agent),
            task: Some(key.task),
            group: key.group,
            repeat: key.repeat,
            model: None,
            complete: true,
            says_end: run.end.is_some(),
        },
        actions,
        outcome: run.end.map(|end| end.outcome).unwrap_or_default(),
    })
}

/// Sorts the steps by their numbers, if they have any.
fn in_order(steps: &mut [Numbered]) -> Result<(), TraceError> {
    if steps.iter().all(|step| step.number.is_none()) {
        return Ok(());
    }
    if let Some(step) = steps.iter().find(|step| step.number.is_none()) {
        return Err(problem(
            step.line,
            "this step has no 'step', but others of the same run do. Number all of them or none",
        ));
    }
    steps.sort_by_key(|step| step.number);
    let twice = steps.windows(2).find(|two| two[0].number == two[1].number);
    match twice {
        Some([first, second]) => Err(problem(
            first.line.max(second.line),
            &format!(
                "the run has a second step {}. If this is another run of the same task, tell them \
                 apart with 'run'",
                second.number.unwrap_or_default()
            ),
        )),
        _ => Ok(()),
    }
}

fn problem(line: usize, problem: &str) -> TraceError {
    TraceError::Line {
        line,
        problem: problem.to_owned(),
    }
}

/// The fields of one line.
struct Fields<'a> {
    line: usize,
    fields: &'a Map<String, Value>,
}

impl<'a> Fields<'a> {
    fn new(line: usize, data: &'a Value) -> Result<Self, TraceError> {
        let Some(fields) = data.as_object() else {
            return Err(problem(line, "this is not an object"));
        };
        let known = || {
            RUN.iter()
                .chain(&["group", "run", "harness_version"])
                .chain(&STEP)
                .chain(&END)
        };
        if let Some(name) = fields.keys().find(|name| !known().any(|k| k == name)) {
            let known: Vec<&str> = known().copied().collect();
            let text = format!(
                "there is no field '{name}'. The fields are {}",
                known.join(", ")
            );
            return Err(problem(line, &text));
        }
        Ok(Self { line, fields })
    }

    fn wrong(&self, name: &str, should: &str) -> TraceError {
        problem(self.line, &format!("'{name}' must be {should}"))
    }

    /// A field that is there and not `null`.
    fn get(&self, name: &str) -> Option<&'a Value> {
        self.fields.get(name).filter(|value| !value.is_null())
    }

    fn text(&self, name: &str) -> Result<Option<&'a str>, TraceError> {
        let Some(value) = self.get(name) else {
            return Ok(None);
        };
        let text = value.as_str().filter(|text| !text.trim().is_empty());
        text.map(Some)
            .ok_or_else(|| self.wrong(name, "a text that is not empty"))
    }

    fn number(&self, name: &str) -> Result<Option<f64>, TraceError> {
        let Some(value) = self.get(name) else {
            return Ok(None);
        };
        let number = value.as_f64();
        number.map(Some).ok_or_else(|| self.wrong(name, "a number"))
    }

    fn run(&self) -> Result<Key, TraceError> {
        let name = |name| {
            let text = self.text(name)?.map(str::to_owned);
            text.ok_or_else(|| problem(self.line, &format!("'{name}' is missing")))
        };
        let repeat = match self.get("run") {
            None => None,
            Some(Value::String(name)) if !name.trim().is_empty() => Some(name.clone()),
            Some(Value::Number(number)) if number.is_u64() => Some(number.to_string()),
            Some(_) => return Err(self.wrong("run", "a whole number or a name")),
        };
        let [harness, agent, task] = RUN.map(name);
        Ok(Key {
            harness: harness?,
            agent: agent?,
            task: task?,
            repeat,
            group: self.text("group")?.map(str::to_owned),
        })
    }

    fn add_to(&self, run: &mut Run) -> Result<(), TraceError> {
        if let Some(end) = &run.end {
            return Err(problem(
                self.line,
                &format!(
                    "line {} already ended this run. If this is another run of the same task, tell \
                     them apart with 'run'",
                    end.line
                ),
            ));
        }
        if let Some(version) = self.text("harness_version")? {
            if run.version.get_or_insert_with(|| version.to_owned()) != version {
                let should = format!(
                    "the same in the whole run, which started on line {}",
                    run.first_line
                );
                return Err(self.wrong("harness_version", &should));
            }
        }
        let is_step = self.get("action").is_some() || self.get("tool").is_some();
        let is_end = self.get("status").is_some();
        let (others, kind) = match (is_step, is_end) {
            (true, true) => {
                let text = "a line is either a step or the end of the run, so it cannot have \
                            'status' and an action";
                return Err(problem(self.line, text));
            }
            (false, false) => {
                let text = "a step needs 'action' or 'tool', and the end of a run needs 'status'";
                return Err(problem(self.line, text));
            }
            (true, false) => (&END, "the end of a run"),
            (false, true) => (&STEP, "a step"),
        };
        if let Some(name) = others.iter().find(|name| self.get(name).is_some()) {
            return Err(problem(self.line, &format!("'{name}' belongs to {kind}")));
        }
        if is_step {
            let step = self.step(&mut run.recorder)?;
            run.steps.push(step);
        } else {
            run.end = Some(self.end()?);
        }
        Ok(())
    }

    fn step(&self, recorder: &mut Recorder) -> Result<Numbered, TraceError> {
        if self
            .get("arguments")
            .is_some_and(|value| !value.is_object())
        {
            return Err(self.wrong("arguments", "an object"));
        }
        let (tool, step) = match (self.text("action")?, self.text("tool")?) {
            (Some(action), tool) => {
                let known = Action::parse(action);
                let action = known.ok_or_else(|| {
                    let names = Action::ALL.map(Action::as_str).join(", ");
                    self.wrong("action", &format!("one of {names}"))
                })?;
                let tool = tool.unwrap_or(action.as_str());
                (tool, recorder.explain(tool, Meaning::Does(action)))
            }
            (None, Some(tool)) => {
                let arguments = self.get("arguments").unwrap_or(&Value::Null);
                (tool, recorder.read(tool, arguments))
            }
            (None, None) => return Err(self.wrong("action", "there")),
        };
        let number = self.get("step").map(|value| {
            let number = value.as_u64().filter(|n| *n > 0);
            number.ok_or_else(|| self.wrong("step", "a whole number above zero"))
        });
        let at = self.get("time").map(|value| {
            let should = "a time such as 2026-01-31T12:00:00Z, or a number of seconds since 1970";
            millis(value).ok_or_else(|| self.wrong("time", should))
        });
        Ok(Numbered {
            line: self.line,
            number: number.transpose()?,
            at: at.transpose()?,
            tool: tool.to_owned(),
            step,
        })
    }

    fn end(&self) -> Result<End, TraceError> {
        let cut_short = match self.text("status")? {
            Some("completed") => false,
            Some("failed") => true,
            _ => return Err(self.wrong("status", "completed or failed")),
        };
        let solved = self.get("solved").map(|value| {
            let solved = value.as_bool();
            solved.ok_or_else(|| self.wrong("solved", "true or false"))
        });
        let cost_usd = self.number("cost_usd")?;
        if cost_usd.is_some_and(|cost| cost < 0.0) {
            return Err(self.wrong("cost_usd", "zero or more"));
        }
        Ok(End {
            line: self.line,
            cut_short,
            reason: self.text("reason")?.map(str::to_owned),
            outcome: Outcome {
                score: self.number("score")?,
                solved: solved.transpose()?,
                cost_usd,
            },
        })
    }
}
