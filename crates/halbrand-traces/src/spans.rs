//! What the spans of OpenTelemetry say about a run besides its actions, and what the report of an
//! import says about that.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::shortened;
use halbrand_anor::text::{list_some, listed};
use serde::{Deserialize, Serialize};

use crate::folder::Run;
use crate::study::Cell;
use crate::trace::Origin;

/// How many characters of a value are shown.
pub(crate) const SHOWN: usize = 60;
/// How many names of one sort are shown. A file can hold any number of them.
pub(crate) const NAMES_SHOWN: usize = 5;

/// What the spans of one run say, and what they leave out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spans {
    /// Attributes and their values that can name the run. Only the user knows which of them do.
    pub names: Vec<(String, String)>,
    /// The conversation that the run belongs to.
    pub conversation: Option<String>,
    /// The libraries that wrote the calls.
    pub written_by: BTreeSet<String>,
    /// Kinds of work in the file that Halbrand does not know. Only its first run names them.
    pub unknown_operations: BTreeSet<String>,
    /// Whether one span of an agent stands around the run. Otherwise, it is all that a trace holds.
    pub has_agent: bool,
    /// Whether spans are missing that others name as their parent.
    pub lacks_spans: bool,
    /// Whether the agent or one of its calls has no end.
    pub lacks_ends: bool,
    /// Whether a span lost attributes, because there were too many. Those of a question to a model
    /// do not matter.
    pub lacks_attributes: bool,
    /// The calls that the agent made itself.
    pub calls: usize,
    /// Calls whose arguments are not there, were cut or cannot be read.
    pub calls_without_arguments: usize,
    /// Calls that ran at the same time as another one.
    pub overlapping_calls: usize,
    /// Calls below another one, which a subagent can have made.
    pub nested_calls: usize,
    /// Calls that the agent asked for, but that never ran.
    pub calls_not_run: usize,
    /// Calls of agents that this one started. If such an agent has a trace of its own, the first run
    /// of the file counts its calls.
    pub calls_of_subagents: usize,
    /// Calls in the file that belong to no agent. Only its first run counts them.
    pub calls_outside: usize,
    /// Lines of the file with logs or metrics. Only its first run counts them.
    pub skipped_lines: usize,
    /// Traces of the file that hold only one question to a model that a server passed on. Only its
    /// first run counts them.
    pub skipped_questions: usize,
}

/// What the spans of one agent in one harness leave open. What belongs to a whole file, and calls
/// that are left out, are counted in all runs, and everything else in runs with a usable trace.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpanCounts {
    pub calls: usize,
    /// Calls whose arguments are not there, were cut or cannot be read.
    pub calls_without_arguments: usize,
    /// Calls that ran at the same time as another one.
    pub overlapping_calls: usize,
    /// Calls below another one, which a subagent can have made.
    pub nested_calls: usize,
    /// Calls that the agent asked for, but that never ran.
    pub calls_not_run: usize,
    /// Calls of agents that another one started.
    pub calls_of_subagents: usize,
    /// Calls that belong to no agent.
    pub calls_outside: usize,
    /// Kinds of work that Halbrand does not know.
    pub unknown_operations: BTreeSet<String>,
    /// The libraries that wrote the calls of a run, such as `one and other`.
    pub written_by: BTreeSet<String>,
    /// Runs that lack spans, the end of a span or attributes, and the file of one of them.
    pub lacking_spans: usize,
    pub lacking_ends: usize,
    pub lacking_attributes: usize,
    pub incomplete_example: Option<String>,
    /// Runs without one span of an agent around them, and the file of one of them.
    pub without_agent: usize,
    pub without_agent_example: Option<String>,
    /// Files with several runs, and one of them.
    pub files_of_several: usize,
    pub several_example: Option<String>,
    /// How many of these files hold runs of the same conversation.
    pub files_of_parts: usize,
}

impl Origin {
    /// What the spans say that can name the run, as a part of a sentence.
    pub(crate) fn offer(&self) -> Option<String> {
        let names = self.spans.as_ref()?.names.iter();
        let names = names.map(|(name, value)| format!("{name} '{value}'"));
        let model = self.model.iter();
        let model = model.map(|model| format!("the model '{}'", shortened(model, SHOWN)));
        let names: Vec<String> = names.chain(model).collect();
        (!names.is_empty()).then(|| listed(&names))
    }
}

impl SpanCounts {
    /// Counts in the runs of one agent in one harness, if some of them were read from spans.
    pub(crate) fn of<'a>(runs: impl Iterator<Item = &'a Run>) -> Option<Self> {
        let runs: Vec<_> = runs
            .filter_map(|run| Some((run, run.spans.as_ref()?)))
            .collect();
        if runs.is_empty() {
            return None;
        }
        let which = |is: fn(&Spans) -> bool| {
            let usable = runs.iter().filter(|(run, _)| run.trace.is_ok());
            usable.filter(move |(_, spans)| is(spans))
        };
        let count = |is| which(is).count();
        let example = |is| which(is).next().map(|(run, _)| run.file.clone());
        let usable = || which(|_| true).map(|(_, spans)| *spans);
        let sum = |part: fn(&Spans) -> usize| usable().map(part).sum();
        // The run that counts these for its file can be one that failed.
        let sum_of_all =
            |part: fn(&Spans) -> usize| runs.iter().map(|(_, spans)| part(spans)).sum();
        let written_by = usable().map(|spans| Vec::from_iter(&spans.written_by));
        let files = files_of_several(&runs);
        Some(Self {
            calls: sum(|spans| spans.calls),
            calls_without_arguments: sum(|spans| spans.calls_without_arguments),
            overlapping_calls: sum(|spans| spans.overlapping_calls),
            nested_calls: sum(|spans| spans.nested_calls),
            calls_not_run: sum(|spans| spans.calls_not_run),
            calls_of_subagents: sum_of_all(|spans| spans.calls_of_subagents),
            calls_outside: sum_of_all(|spans| spans.calls_outside),
            unknown_operations: runs
                .iter()
                .flat_map(|(_, spans)| spans.unknown_operations.clone())
                .collect(),
            written_by: written_by
                .filter(|libraries| !libraries.is_empty())
                .map(|libraries| list_some(&libraries, NAMES_SHOWN))
                .collect(),
            lacking_spans: count(|spans| spans.lacks_spans),
            lacking_ends: count(|spans| spans.lacks_ends),
            lacking_attributes: count(|spans| spans.lacks_attributes),
            incomplete_example: example(|spans| {
                spans.lacks_spans || spans.lacks_ends || spans.lacks_attributes
            }),
            without_agent: count(|spans| !spans.has_agent),
            without_agent_example: example(|spans| !spans.has_agent),
            files_of_several: files.len(),
            several_example: files.keys().next().map(|file| (*file).to_owned()),
            files_of_parts: files.values().filter(|runs| are_parts(runs)).count(),
        })
    }
}

/// The files that hold more than one of these runs.
fn files_of_several<'a>(runs: &[(&'a Run, &'a Spans)]) -> BTreeMap<&'a str, Vec<&'a Spans>> {
    let mut files: BTreeMap<&str, Vec<&Spans>> = BTreeMap::new();
    for (run, spans) in runs {
        files.entry(&run.file).or_default().push(spans);
    }
    files.retain(|_, runs| runs.len() > 1);
    files
}

/// Whether two of these runs belong to the same conversation.
fn are_parts(runs: &[&Spans]) -> bool {
    let mut seen = BTreeSet::new();
    let mut conversations = runs.iter().filter_map(|spans| spans.conversation.as_ref());
    conversations.any(|id| !seen.insert(id))
}

/// The counts of some cells, each with its harness.
type Counts<'a> = [(&'a str, &'a SpanCounts)];

fn sum(counts: &Counts, part: fn(&SpanCounts) -> usize) -> usize {
    counts.iter().map(|(_, counts)| part(counts)).sum()
}

fn example<'a>(
    counts: &Counts<'a>,
    part: fn(&SpanCounts) -> Option<&String>,
) -> Option<&'a String> {
    counts.iter().find_map(|(_, counts)| part(counts))
}

/// What could make a study say something else than it seems to.
pub(crate) fn warnings(cells: &[&Cell]) -> Vec<String> {
    let counts = cells.iter();
    let counts = counts.filter_map(|cell| Some((&*cell.harness, cell.spans.as_ref()?)));
    let counts: &Counts = &Vec::from_iter(counts);
    let own = |counts: &SpanCounts| counts.calls;
    let mut warnings = Vec::new();
    warnings.extend(incomplete(counts));
    warnings.extend(without_agent(counts));
    warnings.extend(several_runs(counts));
    if let Some(shares) = shares(counts, |counts| counts.calls_without_arguments, own) {
        warnings.push(format!(
            "Some tool calls in OpenTelemetry traces have no arguments that can be read: \
             {shares}. Only the name of the tool says what these did. Many programs record \
             arguments only if a setting says so."
        ));
    }
    if let Some(shares) = shares(counts, |counts| counts.overlapping_calls, own) {
        warnings.push(format!(
            "Some tool calls in OpenTelemetry traces ran at the same time as another one: \
             {shares}. They count in the order in which they started, which may not be the order \
             in which the agent asked for them."
        ));
    }
    if let Some(shares) = shares(counts, |counts| counts.nested_calls, own) {
        warnings.push(format!(
            "Some tool calls in OpenTelemetry traces stand below another tool call: {shares}. They \
             count as steps of the agent, but a subagent can have made them. Nothing in these \
             traces tells the two apart."
        ));
    }
    let of_subagents = |counts: &SpanCounts| counts.calls_of_subagents;
    if let Some(shares) = shares(counts, of_subagents, |counts| {
        counts.calls + counts.calls_of_subagents
    }) {
        warnings.push(format!(
            "Tool calls of subagents in OpenTelemetry traces are left out, and only the call that \
             started the subagent counts: {shares}. If one harness loses more of its calls than \
             another, the two can look different although the agents did the same."
        ));
    }
    let not_run = sum(counts, |counts| counts.calls_not_run);
    if not_run > 0 {
        warnings.push(format!(
            "Tool calls that the agent asked for but that never ran, because their arguments were \
             not valid: {not_run}. They do not count as steps."
        ));
    }
    let outside = sum(counts, |counts| counts.calls_outside);
    if outside > 0 {
        warnings.push(format!(
            "Tool calls in OpenTelemetry traces that stand below no agent: {outside}. They are \
             left out. A server or a gateway of MCP writes such calls if its spans are not linked \
             to those of the agent. Nothing is missing if the agent recorded the same calls."
        ));
    }
    let unknown = counts.iter().flat_map(|(_, c)| &c.unknown_operations);
    let unknown: BTreeSet<&str> = unknown.map(String::as_str).collect();
    if !unknown.is_empty() {
        warnings.push(format!(
            "Halbrand does not know these values of gen_ai.operation.name: {}. If one of them is \
             the call of a tool, that call is missing in the study. Please report it.",
            list_some(&Vec::from_iter(unknown), NAMES_SHOWN)
        ));
    }
    warnings.extend(several_libraries(counts));
    warnings
}

/// How much was skipped that says nothing about the runs.
pub(crate) fn notes(runs: &[Run]) -> impl Iterator<Item = String> {
    let sum = |part: fn(&Spans) -> usize| -> usize {
        let spans = runs.iter().filter_map(|run| run.spans.as_ref());
        spans.map(part).sum()
    };
    let skipped = [
        (
            sum(|spans| spans.skipped_lines),
            "Lines with logs or metrics of OpenTelemetry that were skipped",
        ),
        (
            sum(|spans| spans.skipped_questions),
            "OpenTelemetry traces that were skipped, because a server only passed on one question \
             to a model",
        ),
    ];
    let skipped = skipped.into_iter().filter(|(count, _)| *count > 0);
    skipped.map(|(count, what)| format!("{what}: {count}."))
}

/// Compares some calls with all of them, as `3 of 10 in one, 1 of 5 in other`.
fn shares(
    counts: &Counts,
    part: fn(&SpanCounts) -> usize,
    whole: fn(&SpanCounts) -> usize,
) -> Option<String> {
    let mut shares: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for (harness, counts) in counts {
        let (some, all) = shares.entry(harness).or_default();
        *some += part(counts);
        *all += whole(counts);
    }
    let shares = shares.iter().filter(|(_, (some, _))| *some > 0);
    let shares = shares.map(|(harness, (some, all))| format!("{some} of {all} in {harness}"));
    let shares: Vec<String> = shares.collect();
    (!shares.is_empty()).then(|| shares.join(", "))
}

/// Counts the runs in which steps can be missing.
fn incomplete(counts: &Counts) -> Option<String> {
    let example = example(counts, |counts| counts.incomplete_example.as_ref())?;
    let lacking = [
        (
            sum(counts, |counts| counts.lacking_spans),
            "lack spans that others name as their parent",
        ),
        (
            sum(counts, |counts| counts.lacking_ends),
            "have a span without an end",
        ),
        (
            sum(counts, |counts| counts.lacking_attributes),
            "lost attributes of a span",
        ),
    ];
    let lacking = lacking.iter().filter(|(count, _)| *count > 0);
    let lacking: Vec<String> = lacking
        .map(|(count, what)| format!("{count} {what}"))
        .collect();
    Some(format!(
        "Some runs from OpenTelemetry traces may be incomplete, for example {example}: {}.",
        lacking.join(", ")
    ))
}

/// Counts the runs of which no span says what belongs to them.
fn without_agent(counts: &Counts) -> Option<String> {
    let example = example(counts, |counts| counts.without_agent_example.as_ref())?;
    Some(format!(
        "OpenTelemetry traces without one span of an agent around all of their tool calls: {}, for \
         example {example}. All tool calls in such a trace count as one run, or as one for each \
         conversation in it. Some programs never write that span. Others write it when the agent \
         ends, and then the run may be incomplete.",
        sum(counts, |counts| counts.without_agent)
    ))
}

/// Counts the files that hold more than one run.
fn several_runs(counts: &Counts) -> Option<String> {
    let example = example(counts, |counts| counts.several_example.as_ref())?;
    let parts = match sum(counts, |counts| counts.files_of_parts) {
        0 => String::new(),
        count => format!(
            " In {count} of these files, runs belong to the same conversation, so they may be \
             parts of one run."
        ),
    };
    Some(format!(
        "OpenTelemetry files with several runs: {}, for example {example}. Each topmost span of an \
         agent is a run, or each conversation without one, and the runs of a file count as \
         repeats of the task that its path names.{parts}",
        sum(counts, |counts| counts.files_of_several)
    ))
}

/// Points out runs whose spans come from different libraries.
fn several_libraries(counts: &Counts) -> Option<String> {
    let mut harnesses: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (harness, counts) in counts {
        for libraries in &counts.written_by {
            harnesses.entry(libraries).or_default().insert(harness);
        }
    }
    let libraries = harnesses.iter().map(|(libraries, harnesses)| {
        let harnesses = Vec::from_iter(harnesses.iter().copied()).join(", ");
        format!("{libraries} ({harnesses})")
    });
    let libraries: Vec<String> = libraries.collect();
    (libraries.len() > 1).then(|| {
        format!(
            "The spans of these runs were written by different libraries: {}. Each names and nests \
             them in its own way, so a difference may come from the tracing and not from the \
             agents.",
            list_some(&libraries, NAMES_SHOWN)
        )
    })
}
