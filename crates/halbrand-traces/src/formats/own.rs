//! The format of Halbrand itself: one object on each line, for a step or for the end of a run.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::{Line, Traces};
use crate::action::Action;
use crate::recorder::Recorder;
use crate::time::millis;
use crate::tools::Meaning;
use crate::trace::{Context, Origin, Outcome, Trace, TraceError};

/// The fields that every line needs, because they say which run it belongs to.
const RUN: [&str; 3] = ["harness", "agent", "task"];
const STEP: [&str; 5] = ["action", "tool", "arguments", "step", "time"];
const END: [&str; 5] = ["status", "reason", "score", "solved", "cost_usd"];

/// Whether a file was meant for this format, even if something in its first line is wrong. That
/// line must have all names of a run, or `some` of them and say what happened. If it does not, one
/// of the `others` must have all names.
pub(crate) fn is_own<'a>(
    first: &Value,
    others: impl IntoIterator<Item = &'a Value>,
    some: usize,
) -> bool {
    let has = |data: &Value, name: &str| data.get(name).is_some();
    let names = |data: &Value| RUN.iter().filter(|name| has(data, name)).count();
    let says = ["action", "tool", "status"]
        .iter()
        .any(|name| has(first, name));
    let is_step = names(first) >= some && says && !has(first, "history");
    is_step || names(first) == 3 || others.into_iter().any(|line| names(line) == 3)
}

/// Names one run: harness, agent, task and the number or name of the repeat.
type Key = (String, String, String, Option<String>);

#[derive(Default)]
struct Run {
    first_line: usize,
    group: Option<String>,
    version: Option<String>,
    steps: Vec<Step>,
    end: Option<End>,
}

struct Step {
    line: usize,
    number: Option<u64>,
    at: Option<i64>,
    what: What,
}

enum What {
    Action(Action, Option<String>),
    Tool(String, Value),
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
                ..Run::default()
            };
            runs.push((key, run));
            runs.len() - 1
        });
        fields.add_to(&mut runs[place].1)?;
    }
    let traces = runs.into_iter().map(|(key, run)| trace(key, run, context));
    traces.collect()
}

fn trace(key: Key, mut run: Run, context: Context) -> Result<Trace, TraceError> {
    in_order(&mut run)?;
    let (harness, agent, task, repeat) = key;
    let mut recorder = Recorder::new(context.tools.of(None, &harness));
    for step in &run.steps {
        match &step.what {
            What::Tool(tool, arguments) => recorder.call(tool, arguments, step.at),
            What::Action(action, tool) => {
                let tool = tool.as_deref().unwrap_or(action.as_str());
                recorder.explained_call(tool, Meaning::Does(*action), step.at);
            }
        }
    }
    if run.steps.is_empty() {
        // The run is known to have ended, so its agent was idle.
        recorder.request();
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
            harness: Some(harness),
            harness_version: run.version,
            agent: Some(agent),
            task: Some(task),
            group: run.group,
            repeat,
            model: None,
            complete: true,
            says_end: run.end.is_some(),
        },
        actions,
        outcome: run.end.map(|end| end.outcome).unwrap_or_default(),
    })
}

/// Sorts the steps by their numbers, if they have any.
fn in_order(run: &mut Run) -> Result<(), TraceError> {
    let numbered = run
        .steps
        .iter()
        .filter(|step| step.number.is_some())
        .count();
    if numbered == 0 {
        return Ok(());
    }
    if let Some(step) = run.steps.iter().find(|step| step.number.is_none()) {
        return Err(problem(
            step.line,
            "this step has no 'step', but others of the same run do. Number all of them or none",
        ));
    }
    run.steps.sort_by_key(|step| step.number);
    let twice = run
        .steps
        .windows(2)
        .find(|two| two[0].number == two[1].number);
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
        Ok((harness?, agent?, task?, repeat))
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
        for (name, known) in [
            ("group", &mut run.group),
            ("harness_version", &mut run.version),
        ] {
            let Some(text) = self.text(name)? else {
                continue;
            };
            if known.get_or_insert_with(|| text.to_owned()) != text {
                let should = format!(
                    "the same in the whole run, which started on line {}",
                    run.first_line
                );
                return Err(self.wrong(name, &should));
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
            run.steps.push(self.step()?);
        } else {
            run.end = Some(self.end()?);
        }
        Ok(())
    }

    fn step(&self) -> Result<Step, TraceError> {
        let tool = self.text("tool")?.map(str::to_owned);
        let what = match (self.text("action")?, tool) {
            (Some(action), tool) => {
                let known = Action::parse(action);
                let action = known.ok_or_else(|| {
                    let names = Action::ALL.map(Action::as_str).join(", ");
                    self.wrong("action", &format!("one of {names}"))
                })?;
                What::Action(action, tool)
            }
            (None, Some(tool)) => {
                What::Tool(tool, self.get("arguments").cloned().unwrap_or_default())
            }
            (None, None) => return Err(self.wrong("action", "there")),
        };
        if self
            .get("arguments")
            .is_some_and(|value| !value.is_object())
        {
            return Err(self.wrong("arguments", "an object"));
        }
        let number = self.get("step").map(|value| {
            let number = value.as_u64().filter(|n| *n > 0);
            number.ok_or_else(|| self.wrong("step", "a whole number above zero"))
        });
        let at = self.get("time").map(|value| {
            let should = "a time such as 2026-01-31T12:00:00Z, or a number of seconds since 1970";
            millis(value).ok_or_else(|| self.wrong("time", should))
        });
        Ok(Step {
            line: self.line,
            number: number.transpose()?,
            at: at.transpose()?,
            what,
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
