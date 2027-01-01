//! What can be typed after `halbrand`.

use std::path::PathBuf;

use clap::builder::{PossibleValuesParser, TypedValueParser};
use clap::{Args, Parser, Subcommand, ValueEnum};
use halbrand_anor::text::WIDTH;
use halbrand_anor::BUNDLE_FORMAT;
use halbrand_hollin::EstimatorName;
use halbrand_traces::Layout;

use crate::demo;

const VERSION: &str = concat!(
    env!("CARGO_PKG_VERSION"),
    " (reads and writes studies of format 2)"
);
const _: () = assert!(BUNDLE_FORMAT == 2, "VERSION names another format");

/// The whole program at a glance. Clap cannot sort commands into groups.
pub const HELP: &str = "\
Find out whether your agent comparison is about the agents or about the harness they ran in.

Usage: halbrand <COMMAND> [OPTIONS]

Compare agents:
  check     Ask whether the harness could explain the differences between agents
  diff      Ask whether the new version of an agent is worse than the old one
  import    Make a study from a folder of traces
  report    Show what is known about a study so far
  demo      Make a study whose answers are known, and check it

Recognition studies, which train a model to name agents:
  new       Make an empty study from a study.toml
  plan      Say which runs are missing, and split the tasks into parts
  audit     Say whether any model could name the agents, before training one
  fit       Train models and choose one, without looking at the test tasks
  test      Score the trained models on the test tasks
  compare     Compare two tested studies on the runs that they share
  withdraw    Stop using the records of a run or a participant
  continuity  Check whether later sessions match one enrolled profile (Protocol B)

Options:
  -h, --help     Show this help, or the help of a command: halbrand check --help
  -V, --version  Show the version

Examples:
  halbrand demo           Try it without traces of your own
  halbrand check traces   Traces are expected at harness/agent/task.json

Exit codes:
  0    Done. For check: every answer is NO. For diff: the new version is not worse
  2    Something is wrong with the command, the files or the study
  3    check: the harness matters. diff: the new version is worse. plan: runs are missing
  4    check and diff cannot tell yet
  130  Stopped by Ctrl-C";

#[derive(Debug, Parser)]
#[command(
    name = "halbrand",
    version = VERSION,
    override_help = HELP,
    // The size of the terminal would make help look different everywhere.
    term_width = WIDTH,
    disable_help_subcommand = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    Check(Check),
    Diff(Diff),
    Import(Import),
    Report(Report),
    Demo(Demo),
    New(New),
    Plan(Plan),
    Audit(Audit),
    Fit(Fit),
    Test(Test),
    Compare(Compare),
    Withdraw(Withdraw),
    Continuity(Continuity),
}

// How to read a folder of traces. With three slashes, this would replace the help of each command.
#[derive(Debug, Args)]
pub struct Reading {
    /// Where the path of a file names the harness, the agent and the task. {run}, {version},
    /// {group} for related tasks, and * can be used too. `harbor` stands for a jobs folder of
    /// Harbor [default: {harness}/{agent}/{task}.json]
    #[arg(long)]
    pub layout: Option<Layout>,
    /// A TOML file that says what tools do that Halbrand does not know
    #[arg(long, value_name = "FILE")]
    pub tools: Option<PathBuf>,
    /// Look at each run after this many steps [default: 5,10,20,40]
    #[arg(
        long,
        value_name = "N,N",
        value_delimiter = ',',
        allow_negative_numbers = true
    )]
    pub cutoffs: Option<Vec<i64>>,
}

/// Ask whether the harness could explain the differences between agents
#[derive(Debug, Args)]
#[command(after_help = "\
A folder of traces is checked without writing anything. A study keeps the report.

Exit codes: 0 if every answer is NO, 3 if any is YES, 4 if none is YES but some are CAN'T TELL.

Example: halbrand check traces --agents gpt-5,sonnet-4")]
pub struct Check {
    /// A folder of traces, or a study
    #[arg(value_name = "TRACES|STUDY")]
    pub target: PathBuf,
    /// Look at these agents only
    #[arg(long, value_name = "A,B", value_delimiter = ',')]
    pub agents: Vec<String>,
    /// Look at these harnesses only, and at the agents that ran there
    #[arg(long, value_name = "X,Y", value_delimiter = ',')]
    pub harnesses: Vec<String>,
    #[command(flatten)]
    pub reading: Reading,
    /// Print all numbers as JSON
    #[arg(long)]
    pub json: bool,
}

/// Ask whether the new version of an agent is worse than the old one
#[derive(Debug, Args)]
#[command(after_help = "\
Both versions must have run on the same tasks in the same harness. Nothing is written.
Tasks that a study keeps for its sealed test are left out. A study without a plan keeps none,
so run halbrand plan first if you want to test a model on it later.

Exit codes: 0 if the new version is better or no worse, 3 if it is worse, 4 for CAN'T TELL.
With fewer than about 100 tasks, 4 is common. To stop a script only if it is worse:
  halbrand diff old new || [ $? -eq 4 ]

Example: halbrand diff traces-main traces-new --margin 5")]
pub struct Diff {
    /// The runs of the old version: a folder of traces, or a study
    pub old: PathBuf,
    /// The runs of the new version: a folder of traces, or a study
    pub new: PathBuf,
    /// The agent to look at on each side, if there are several. One name stands for both sides
    #[arg(long, value_name = "OLD,NEW", value_delimiter = ',')]
    pub agents: Vec<String>,
    /// The largest loss that you accept, in points of 100
    #[arg(long, value_name = "POINTS", default_value = "5", value_parser = points, allow_negative_numbers = true)]
    pub margin: f64,
    /// The lowest and the highest score that a run can get, if that is not from 0 to 1
    #[arg(long, num_args = 2, value_names = ["LOWEST", "HIGHEST"], allow_negative_numbers = true)]
    pub scores: Vec<f64>,
    /// Tasks were left out on purpose, so compare only the ones that both versions ran
    #[arg(long)]
    pub partial: bool,
    /// The harness changed as well, so judge the agent and its harness together
    #[arg(long)]
    pub with_harness: bool,
    #[command(flatten)]
    pub reading: Reading,
    /// Print a report for a pull request
    #[arg(long, conflicts_with = "json")]
    pub markdown: bool,
    /// Print all numbers as JSON
    #[arg(long)]
    pub json: bool,
}

/// Make a study from a folder of traces
#[derive(Debug, Args)]
#[command(after_help = "\
Example: halbrand import traces --out study.hb")]
pub struct Import {
    /// A folder of traces, or one file
    #[arg(value_name = "TRACES")]
    pub folder: PathBuf,
    /// The new study
    #[arg(long, value_name = "STUDY", required_unless_present = "list_tools")]
    pub out: Option<PathBuf>,
    /// Only print the tools in the traces and what each counts as, as a file for --tools
    #[arg(long, conflicts_with_all = ["out", "json", "outsiders"])]
    pub list_tools: bool,
    #[command(flatten)]
    pub reading: Reading,
    /// An agent that a model must not name, to test for outsiders. Can be repeated
    #[arg(long = "outsider", value_name = "AGENT")]
    pub outsiders: Vec<String>,
    /// Print all that was found as JSON
    #[arg(long)]
    pub json: bool,
}

/// Show what is known about a study so far
#[derive(Debug, Args)]
#[command(after_help = "\
Example: halbrand report study.hb --format md > report.md")]
pub struct Report {
    /// The folder of the study
    pub study: PathBuf,
    /// A short text, a page in Markdown, or all numbers
    #[arg(long, value_enum, default_value = "text")]
    pub format: Format,
    /// The same as --format json
    #[arg(long, conflicts_with = "format")]
    pub json: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    Text,
    Md,
    Json,
}

/// Make a study whose answers are known, and check it
#[derive(Debug, Args)]
#[command(after_help = "\
Example: halbrand demo --out demo.hb")]
pub struct Demo {
    /// `harness` shows how to check a comparison. The others show how to train a model that names
    /// agents
    #[arg(long, value_enum, default_value = "harness")]
    pub preset: Preset,
    /// The new study
    #[arg(long, value_name = "STUDY", default_value = "demo.hb")]
    pub out: PathBuf,
    /// Write a folder of traces instead of a study, to try `check` and `import`
    #[arg(long, value_name = "FOLDER", conflicts_with_all = ["out", "preset", "json"])]
    pub traces: Option<PathBuf>,
    /// Another number makes another study
    #[arg(long, value_name = "N", value_parser = seed, allow_negative_numbers = true)]
    pub seed: Option<u64>,
    /// Print what is known about the study as JSON
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(super) enum Preset {
    Harness,
    Companion,
    #[value(alias = "nine_agents")]
    NineAgents,
}

impl From<Preset> for demo::Preset {
    fn from(preset: Preset) -> Self {
        match preset {
            Preset::Harness => Self::Harness,
            Preset::Companion => Self::Companion,
            Preset::NineAgents => Self::NineAgents,
        }
    }
}

/// Make an empty study from a study.toml
#[derive(Debug, Args)]
#[command(after_help = "\
Example: halbrand new study.toml --out study.hb")]
pub struct New {
    /// The description of the study, as docs/settings.md explains it
    #[arg(value_name = "STUDY.TOML")]
    pub toml: PathBuf,
    /// The new study [default: the name of the file, with .hb]
    #[arg(long, value_name = "STUDY")]
    pub out: Option<PathBuf>,
    /// Print the result as JSON
    #[arg(long)]
    pub json: bool,
}

/// Say which runs are missing, and split the tasks into parts
#[derive(Debug, Args)]
#[command(after_help = "\
Exit codes: 0 if the plan is complete, 3 if anything is missing.

Example: halbrand plan study.hb")]
pub struct Plan {
    /// The folder of the study
    pub study: PathBuf,
    /// Only for a study.toml, as `halbrand new` has it
    #[arg(long, hide = true)]
    pub out: Option<PathBuf>,
    /// Print the full plan as JSON
    #[arg(long)]
    pub json: bool,
}

/// Say whether any model could name the agents, before training one
#[derive(Debug, Args)]
#[command(after_help = "\
What is not given comes from [audit] in study.toml.

Example: halbrand audit study.hb --target 20 --budget 2")]
pub struct Audit {
    /// The folder of the study
    pub study: PathBuf,
    /// Blocks in which every known run must get its right name (at least 1)
    #[arg(long, value_name = "N", value_parser = number::<1>, allow_negative_numbers = true)]
    pub target: Option<usize>,
    /// Outsiders that may be given a name
    #[arg(long, value_name = "N", value_parser = number::<0>, allow_negative_numbers = true)]
    pub budget: Option<usize>,
    /// Known runs that may be given a wrong name
    #[arg(long, value_name = "N", value_parser = number::<0>, allow_negative_numbers = true)]
    pub max_known_errors: Option<usize>,
    /// Print the full report as JSON
    #[arg(long)]
    pub json: bool,
}

/// Train models and choose one, without looking at the test tasks
#[derive(Debug, Args)]
#[command(after_help = "\
Example: halbrand fit study.hb --model white_tree --challenger none")]
pub struct Fit {
    /// The folder of the study
    pub study: PathBuf,
    /// The model to use unless the challenger does better
    #[arg(long, default_value = "logistic", value_parser = model())]
    pub model: EstimatorName,
    /// A second model to compare it with, or `none`
    #[arg(long, value_name = "MODEL", default_value = "white_tree", value_parser = model_or_none())]
    pub challenger: Challenger,
    /// Train even if a model could learn the harness instead of the agent. The result is labelled
    /// as such
    #[arg(long)]
    pub allow_negative_control: bool,
    /// Print the full report as JSON
    #[arg(long)]
    pub json: bool,
}

/// Score the trained models on the test tasks
#[derive(Debug, Args)]
#[command(after_help = "\
The study counts how often its test tasks were looked at, and every report says so.

Example: halbrand test study.hb")]
pub struct Test {
    /// The folder of the study
    pub study: PathBuf,
    /// Score this model alone, not all that were trained
    #[arg(long, value_parser = model())]
    pub model: Option<EstimatorName>,
    /// Print the full report as JSON
    #[arg(long)]
    pub json: bool,
}

/// Compare two tested studies on the runs that they share
#[derive(Debug, Args)]
#[command(after_help = "\
To compare two versions of an agent, use `halbrand diff`.

Example: halbrand compare first.hb second.hb")]
pub struct Compare {
    /// A study, after `halbrand test`
    pub first: PathBuf,
    /// Another one
    pub second: PathBuf,
    /// Print the full comparison as JSON
    #[arg(long)]
    pub json: bool,
}

/// Stop using the records of a run or a participant
#[derive(Debug, Args)]
#[command(after_help = "\
Reports and models that were made from the records cannot be used any more. Run their steps again.

Example: halbrand withdraw study.hb task-7/terminal/agent-a --reason \"asked to\"")]
pub struct Withdraw {
    /// The folder of the study
    pub study: PathBuf,
    /// The id of a run (trial_id) or of a participant (participant_id)
    pub record: String,
    /// Why, for the list of withdrawals in the study
    #[arg(long)]
    pub reason: String,
    /// Also delete the records, and the models and reports made from them, permanently
    #[arg(long)]
    pub delete: bool,
    /// Print what was withdrawn and deleted as JSON
    #[arg(long)]
    pub json: bool,
}

/// Run Protocol B 1-to-1 continuity checks (enroll, calibrate, evaluate, or lookup-vs-threshold gap)
#[derive(Debug, Args)]
#[command(
    after_help = "Example: halbrand continuity cohort.json --action evaluate --shift-normalize"
)]
pub struct Continuity {
    /// JSON file describing features, population samples, enrolled profiles, and probes
    pub input: PathBuf,
    /// Step to run: enroll profiles, calibrate a threshold, evaluate probes, or compute gap
    #[arg(long, value_enum, default_value_t = ContinuityAction::Evaluate)]
    pub action: ContinuityAction,
    /// Subtract per-probe median feature offset to cancel additive cross-device latency shifts
    #[arg(long)]
    pub shift_normalize: bool,
    /// Divide each sample row by its positive median to cancel multiplicative speed shifts
    #[arg(long)]
    pub ratio_normalize: bool,
    /// Maximum false-match rate allowed when choosing a distance threshold
    #[arg(long, value_name = "RATE", default_value_t = 0.05, value_parser = share)]
    pub max_false_match: f64,
    /// Print the full report as JSON
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ContinuityAction {
    Enroll,
    Calibrate,
    Evaluate,
    Gap,
}

/// The second model of `halbrand fit`, if there is one.
#[derive(Debug, Clone, Copy)]
pub struct Challenger(pub Option<EstimatorName>);

fn model() -> impl TypedValueParser<Value = EstimatorName> {
    let names = EstimatorName::ALL.map(EstimatorName::as_str);
    PossibleValuesParser::new(names).try_map(|name| name.parse())
}

fn model_or_none() -> impl TypedValueParser<Value = Challenger> {
    let names = EstimatorName::ALL.map(EstimatorName::as_str);
    PossibleValuesParser::new(names.into_iter().chain(["none"])).try_map(|name| match &*name {
        "none" => Ok(Challenger(None)),
        name => name.parse().map(|name| Challenger(Some(name))),
    })
}

/// A number of runs or tasks. No study comes near the largest one.
fn number<const LEAST: usize>(text: &str) -> Result<usize, String> {
    const MOST: usize = 1_000_000_000;
    let number = text.parse().ok().filter(|n| (LEAST..=MOST).contains(n));
    number.ok_or_else(|| format!("give a whole number from {LEAST} to {MOST}"))
}

fn seed(text: &str) -> Result<u64, String> {
    let seed = text.parse().ok().filter(|seed| *seed <= demo::LARGEST_SEED);
    seed.ok_or_else(|| format!("give a whole number from 0 to {}", demo::LARGEST_SEED))
}

fn points(text: &str) -> Result<f64, String> {
    let points = text.parse().ok().filter(|p| *p > 0.0 && *p < 100.0);
    points.ok_or_else(|| "give a number of points above 0 and below 100".to_owned())
}

fn share(text: &str) -> Result<f64, String> {
    let value = text.parse().ok().filter(|v| *v >= 0.0 && *v <= 1.0);
    value.ok_or_else(|| "give a share from 0 to 1".to_owned())
}
