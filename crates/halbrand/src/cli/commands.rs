//! What each command does, and what it says about it.

use std::fs;
use std::path::{Path, MAIN_SEPARATOR};

use halbrand_anor::text::{count, listed, printable, with_examples, wrap, wrap_after};
use halbrand_anor::{AssignmentRecord, TRIAL};
use halbrand_bundle::{json_file, Bundle, NewStudy, Record};
use halbrand_check::diff::{Answer as DiffAnswer, Unfair};
use halbrand_check::Answer;
use halbrand_hollin::HollinError;
use halbrand_traces::ToolMap;
use serde::Serialize;
use serde_json::{json, Value};

use super::args::{self, Command, Format, Reading};
use super::overview::overview;
use super::progress::Progress;
use super::{Done, Problem, CANNOT_TELL, DONE, YES};
use crate::audit::AuditOptions;
use crate::check::{check_traces, CheckReport};
use crate::compare::compare_until;
use crate::demo::{self, Preset, DEFAULT_SEED};
use crate::diff::{diff, DiffOptions};
use crate::error::{writer_of, Error};
use crate::fit::FitOptions;
use crate::import::{ignored, read_traces, ImportOptions, ImportReport, Unfinished};
use crate::select::Selection;
use crate::stop::StopSignal;
use crate::study::{is_study, Study, NOT_STORED};
use crate::test::TestOptions;

/// The layout of `--json`. It changes when a script could trip over a change.
const JSON_FORMAT: u32 = 1;

type Result<T = Done> = std::result::Result<T, Problem>;

pub(super) fn run(command: Command, stop: &StopSignal) -> Result {
    match command {
        Command::Check(args) if is_study(&args.target) => check_study(args, stop),
        Command::Check(args) => check_folder(args, stop),
        Command::Diff(args) => compare_versions(args, stop),
        Command::Import(args) => import(args, stop),
        Command::Report(args) => report(&args, stop),
        Command::Demo(args) => make_demo(&args, stop),
        Command::New(args) => new(&args.toml, args.out.as_deref(), args.json),
        Command::Plan(args) => plan(&args, stop),
        Command::Audit(args) => audit(&args, stop),
        Command::Fit(args) => fit(&args, stop),
        Command::Test(args) => test(&args, stop),
        Command::Compare(args) => compare(&args, stop),
        Command::Withdraw(args) => withdraw(&args, stop),
        Command::Continuity(args) => continuity(&args, stop),
    }
}

/// A study that says so if it has to wait for another program.
fn opened(study: &Path, stop: &StopSignal) -> Study {
    Study::open_until(study, stop).on_wait(super::complain)
}

fn failed(why: impl Into<String>) -> Problem {
    Problem::Failed(why.into())
}

/// The report as JSON or as text.
fn show(
    json: bool,
    command: &str,
    report: &impl Serialize,
    text: impl FnOnce() -> String,
) -> Result {
    Ok(Done::new(match json {
        true => as_json(command, report)?,
        false => text(),
    }))
}

/// A report as one object that says which command it is from.
fn as_json(command: &str, report: &impl Serialize) -> Result<String> {
    let unprintable = |error| failed(format!("the report cannot be printed as JSON: {error}"));
    let mut object = json!({ "format": JSON_FORMAT, "command": command });
    let report = serde_json::to_value(report).map_err(unprintable)?;
    if let (Value::Object(object), Value::Object(report)) = (&mut object, report) {
        object.extend(report);
    }
    json_file(&object).map_err(unprintable)
}

/// A path as it has to be typed in a shell.
fn typed(path: &Path) -> String {
    let path = shown(path);
    // Shells take a backslash for something else, except where it separates folders.
    let is_plain =
        |c: char| c.is_ascii_alphanumeric() || "@%+=:,./_-".contains(c) || c == MAIN_SEPARATOR;
    if !path.is_empty() && path.chars().all(is_plain) {
        return path;
    }
    format!("'{}'", path.replace('\'', "'\"'\"'"))
}

fn shown(path: &Path) -> String {
    printable(&path.display().to_string())
}

fn how_to_read(reading: Reading, stop: &StopSignal) -> Result<ImportOptions> {
    let tools = reading.tools.map(|file| ToolMap::from_file(&file));
    let usual = ImportOptions::default();
    Ok(ImportOptions {
        layout: reading.layout.unwrap_or_default(),
        tools: tools.transpose().map_err(Error::from)?.unwrap_or_default(),
        cutoffs: reading.cutoffs.unwrap_or(usual.cutoffs),
        stop: stop.clone(),
        outsiders: usual.outsiders,
    })
}

/// Fails if someone says how to read traces, and there are none.
fn refuse_for_studies(reading: &Reading, what: &str) -> Result<()> {
    if reading.layout.is_none() && reading.tools.is_none() && reading.cutoffs.is_none() {
        return Ok(());
    }
    Err(failed(format!(
        "--layout, --tools and --cutoffs say how to read a folder of traces, but {what}; leave \
         them out"
    )))
}

fn check_study(args: args::Check, stop: &StopSignal) -> Result {
    refuse_for_studies(
        &args.reading,
        &format!("{} is a study", shown(&args.target)),
    )?;
    let only = Selection {
        agents: args.agents,
        harnesses: args.harnesses,
    };
    let progress = Progress::of("Checking");
    let study = opened(&args.target, stop);
    let report = study.check_some(&only, &|percent| progress.say(percent))?;
    let part = "This is about a part of the study, so the report was not stored in it.";
    let done = show(args.json, "check", &report, || {
        report.ending_with((!only.is_everything()).then_some(part))
    })?;
    Ok(done.with_code(code_of(&report)))
}

/// The report of a check, with what was found in the traces.
#[derive(Serialize)]
struct CheckedTraces {
    #[serde(flatten)]
    report: CheckReport,
    import: ImportReport,
}

fn check_folder(args: args::Check, stop: &StopSignal) -> Result {
    let only = Selection {
        agents: args.agents,
        harnesses: args.harnesses,
    };
    let options = how_to_read(args.reading, stop)?;
    let progress = Progress::of("Checking");
    let say = |percent| progress.say(percent);
    let (report, import) = check_traces(&args.target, &options, &only, &say)?;
    let code = code_of(&report);
    let found = CheckedTraces { report, import };
    let done = show(args.json, "check", &found, || {
        let unreadable = found.import.unreadable.iter();
        let unreadable = unreadable.filter(|some| only.has(&some.agent, &some.harness));
        let unreadable = unreadable.map(|some| some.traces).sum();
        let unreadable = (unreadable > 0).then(|| {
            format!(
                "{} failed or cannot be read; --json says why.",
                count(unreadable, "run")
            )
        });
        let end = "Nothing was written. To keep these runs as a study, use halbrand import.";
        let said = unreadable
            .into_iter()
            .chain(ignored(&args.target, &found.import));
        let said: Vec<String> = said.chain([end.to_owned()]).collect();
        found.report.ending_with(Some(&said.join(" ")))
    })?;
    Ok(done.with_code(code))
}

fn code_of(report: &CheckReport) -> u8 {
    match report.found.answer() {
        Answer::No => DONE,
        Answer::Yes => YES,
        Answer::CannotTell => CANNOT_TELL,
    }
}

fn compare_versions(args: args::Diff, stop: &StopSignal) -> Result {
    if is_study(&args.old) && is_study(&args.new) {
        refuse_for_studies(&args.reading, "both versions are studies")?;
    }
    let agents = match &args.agents[..] {
        [] => None,
        [both] => Some([both.clone(), both.clone()]),
        [old, new] => Some([old.clone(), new.clone()]),
        _ => {
            return Err(failed(
                "--agents takes one name, or the old and the new one",
            ))
        }
    };
    let chosen = agents.is_some();
    let options = DiffOptions {
        agents,
        margin: args.margin / 100.0,
        scores: <[f64; 2]>::try_from(args.scores).ok(),
        partial: args.partial,
        with_harness: args.with_harness,
        import: how_to_read(args.reading, stop)?,
    };
    let progress = Progress::of("Comparing");
    let say = |percent| progress.say(percent);
    let report = diff(&args.old, &args.new, &options, &say).map_err(|error| match error {
        Error::Check(error @ halbrand_check::CheckError::SeveralAgents { .. }) if !chosen => {
            failed(format!("{error} with --agents OLD,NEW"))
        }
        other => other.into(),
    })?;
    let done = match args.markdown {
        true => Done::new(report.to_markdown()),
        false => show(args.json, "diff", &report, || {
            let option = match &report.found.comparison {
                Err(Unfair::HarnessChanged { .. }) => {
                    "--with-harness if the new harness is part of the change"
                }
                Err(Unfair::DifferentTasks { .. }) => "--partial if tasks were left out on purpose",
                _ => return report.to_string(),
            };
            format!("{report}\nNext: add {option}")
        })?,
    };
    Ok(done.with_code(match report.found.answer() {
        DiffAnswer::Better | DiffAnswer::NoWorse => DONE,
        DiffAnswer::Worse => YES,
        DiffAnswer::CannotTell => CANNOT_TELL,
    }))
}

fn import(args: args::Import, stop: &StopSignal) -> Result {
    let mut options = how_to_read(args.reading, stop)?;
    options.outsiders = args.outsiders.into_iter().collect();
    // Without --out, the arguments make sure that the list was asked for.
    let Some(out) = args.out else {
        let found = read_traces(&args.folder, &options)?;
        return Ok(Done::new(found.tools().to_string()));
    };
    let (_, report) = Study::import(&args.folder, &out, &options)?;
    let mut fields = serde_json::to_value(&report).unwrap_or_default();
    fields["bundle"] = json!(out.display().to_string());
    show(args.json, "import", &fields, || {
        format!(
            "Imported {} into {}\n{report}\n\nNext: halbrand check {}",
            count(report.tasks, "task"),
            shown(&out),
            typed(&out)
        )
    })
}

fn report(args: &args::Report, stop: &StopSignal) -> Result {
    let report = opened(&args.study, stop).report()?;
    if args.format == Format::Md {
        return Ok(Done::new(report.to_string()));
    }
    let json = args.json || args.format == Format::Json;
    show(json, "report", &report, || {
        overview(&report, &shown(&args.study))
    })
}

fn make_demo(args: &args::Demo, stop: &StopSignal) -> Result {
    if let Some(folder) = &args.traces {
        let runs = demo::write_traces(args.seed.unwrap_or(DEFAULT_SEED), folder)?;
        return Ok(Done::new(format!(
            "Wrote the traces of {} by made-up agents into {}\n\nNext: halbrand check {}",
            count(runs, "run"),
            shown(folder),
            typed(folder)
        )));
    }
    let out = &args.out;
    Bundle::check_is_free(out).map_err(Error::from)?;
    let preset = Preset::from(args.preset);
    let made = preset.study(args.seed)?;
    let unfinished = Unfinished::start(out)?;
    made.write(unfinished.study()).map_err(Error::from)?;
    let study = opened(&unfinished.study(), stop);
    study.plan()?;
    let mut screen = String::new();
    if preset == Preset::Harness {
        let progress = Progress::of("Checking");
        let report = study.check_some(&Selection::default(), &|percent| progress.say(percent))?;
        screen = report.to_string();
    } else {
        study.audit(&AuditOptions::default())?;
        study.fit(&FitOptions::default())?;
        study.test(&TestOptions::default())?;
    }
    let report = study.report()?;
    unfinished.finish(out)?;
    show(args.json, "demo", &report, || {
        let out = typed(out);
        let (command, next) = match preset {
            Preset::Harness => (
                "check",
                "with traces of your own: halbrand check traces".into(),
            ),
            Preset::Companion | Preset::NineAgents => {
                screen = overview(&report, &out) + "\n";
                let page = format!("the same as a page: halbrand report {out} --format md");
                ("report", page)
            }
        };
        format!(
            "{screen}\nThese agents are made up. The text above is what halbrand {command} {out} \
             prints.\nNext, {next}"
        )
    })
}

fn new(toml: &Path, out: Option<&Path>, json: bool) -> Result {
    if !toml.is_file() {
        return Err(failed(format!("there is no file {}", shown(toml))));
    }
    let text = fs::read_to_string(toml).map_err(|e| failed(format!("{}: {e}", shown(toml))))?;
    let default = toml.with_extension("hb");
    let out = out.unwrap_or(&default);
    Study::create(out, &text, NewStudy::default())?;
    let records = "its records with halbrand.RunBundle, as docs/data-contract.md shows, then run";
    let report = json!({
        "status": "initialized",
        "bundle": out.display().to_string(),
        "next": format!("write {records} halbrand check"),
    });
    show(json, "new", &report, || {
        format!(
            "Created an empty study in {}\n\nNext: write {records}\n  halbrand check {}",
            shown(out),
            typed(out)
        )
    })
}

fn plan(args: &args::Plan, stop: &StopSignal) -> Result {
    if args.study.is_file() {
        super::complain(&format!(
            "note: the command for this is now: halbrand new {}",
            typed(&args.study)
        ));
        return new(&args.study, args.out.as_deref(), args.json);
    }
    if args.out.is_some() {
        return Err(failed("--out is for a new study; use it with halbrand new"));
    }
    let report = opened(&args.study, stop).plan()?;
    let done = show(args.json, "plan", &report, || report.to_string())?;
    Ok(done.with_code(if report.complete { DONE } else { YES }))
}

fn audit(args: &args::Audit, stop: &StopSignal) -> Result {
    let options = AuditOptions {
        target: args.target,
        budget: args.budget,
        max_known_errors: args.max_known_errors,
    };
    let report = opened(&args.study, stop).audit(&options)?;
    show(args.json, "audit", &report, || {
        let is_stored = !report.warnings.iter().any(|w| w.starts_with(NOT_STORED));
        let file = shown(&args.study);
        match is_stored {
            true => format!("{report}\n\nFull report: {file}/report/audit.json"),
            false => report.to_string(),
        }
    })
}

fn fit(args: &args::Fit, stop: &StopSignal) -> Result {
    let options = FitOptions {
        estimator: args.model,
        challenger: args.challenger.0,
        allow_negative_control: args.allow_negative_control,
    };
    let study = opened(&args.study, stop);
    let report = study.fit(&options).map_err(|error| match error {
        Error::Models(HollinError::Confounded { why }) => failed(format!(
            "refusing to train: {why}. Collect the missing trials, or add \
             --allow-negative-control to train a model that is labelled as a negative control"
        )),
        other => other.into(),
    })?;
    show(args.json, "fit", &report, || {
        format!("{report}\n\nNext: halbrand test {}", typed(&args.study))
    })
}

fn test(args: &args::Test, stop: &StopSignal) -> Result {
    let options = TestOptions { model: args.model };
    let report = opened(&args.study, stop).test(&options)?;
    show(args.json, "test", &report, || report.to_string())
}

fn compare(args: &args::Compare, stop: &StopSignal) -> Result {
    let report = compare_until(&args.first, &args.second, stop)?;
    show(args.json, "compare", &report, || report.to_string())
}

fn withdraw(args: &args::Withdraw, stop: &StopSignal) -> Result {
    let study = opened(&args.study, stop);
    let withdrawn = study.withdraw(&args.record, &args.reason)?;
    let graph = study.bundle().ledger().map_err(Error::from)?.graph;
    let is_run = |id: &&String| graph.get(id).is_some_and(|node| node.kind == TRIAL);
    let lost = withdrawn.impact.tainted_artifacts.iter();
    let (runs, files): (Vec<_>, Vec<_>) = lost.partition(is_run);
    let delete = || {
        // Ctrl-C does not stop this part. It is short, and half a withdrawal would help nobody.
        let deleted = opened(&args.study, &StopSignal::default()).delete_withdrawn();
        deleted.map_err(|error| {
            let record = printable(&args.record);
            failed(format!(
                "{record} is withdrawn, but not all of its data could be deleted: {error}"
            ))
        })
    };
    let deleted = args.delete.then(delete).transpose()?;
    let mut report = json!({ "impact": withdrawn });
    if let Some(deleted) = &deleted {
        report["deleted"] = json!({
            "trials": deleted.trials,
            "artifacts": deleted.artifacts,
            "kept": deleted.kept,
        });
    }
    show(args.json, "withdraw", &report, || {
        let record = printable(&args.record);
        let its_runs = match runs.len() {
            0 => String::new(),
            n => format!(" or its {}", count(n, "run")),
        };
        let mut said = format!("Withdrew {record}. No step uses it{its_runs} from now on.");
        if !files.is_empty() {
            let files = with_examples(&files, "file");
            said += &format!(" {files} made from it can no longer be used.");
        }
        let unread = &withdrawn.not_searched;
        if !unread.is_empty() {
            said += &format!(" Halbrand could not read {}.", listed(unread));
        }
        if unread.contains(&AssignmentRecord::FILE) {
            said += &format!(
                " It may not know every run of a participant without that. Repair the study and \
                 withdraw {record} again."
            );
        }
        said += &match &deleted {
            Some(deleted) => format!(
                " The data of {} and {} made from it are deleted permanently.",
                count(deleted.trials, "withdrawn run"),
                count(deleted.artifacts.len(), "file")
            ),
            None => " Its data is still in the study. The same command with --delete deletes it \
                     permanently."
                .to_owned(),
        };
        let steps = ["plan", "check", "audit", "fit", "test"].into_iter();
        let again = steps.filter(|step| files.iter().any(|file| writer_of(file) == Some(step)));
        let again = Vec::from_iter(again);
        let mut text = wrap(&said);
        for kept in deleted.iter().flat_map(|deleted| &deleted.kept) {
            text += &format!("\n{}", wrap_after("- ", "  ", kept));
        }
        if !again.is_empty() {
            let steps = listed(&again);
            text += &format!("\n\nNext: run {steps} again on {}", shown(&args.study));
        }
        text
    })
}

fn continuity(args: &args::Continuity, stop: &StopSignal) -> Result {
    use std::collections::{BTreeMap, BTreeSet};

    use halbrand_anor::{InputMode, PhysicalUnit};
    use halbrand_estel::{profile_threshold_gap, Limits};
    use halbrand_hollin::continuity::{
        choose_threshold, evaluate as eval_continuity, Comparison, Feature, Population, Rules,
        Samples,
    };
    use serde::Deserialize;

    stop.check()?;

    #[derive(Deserialize)]
    struct NamedSamples {
        person: String,
        #[serde(default = "default_mode")]
        input_mode: InputMode,
        rows: Vec<Vec<Option<f64>>>,
    }
    #[derive(Deserialize)]
    struct ProbeSpec {
        reference_id: String,
        is_genuine: bool,
        #[serde(default = "default_mode")]
        input_mode: InputMode,
        rows: Vec<Vec<Option<f64>>>,
    }
    #[derive(Deserialize)]
    struct CohortInput {
        features: Vec<String>,
        units: Vec<PhysicalUnit>,
        population: Vec<NamedSamples>,
        #[serde(default)]
        enroll: Vec<NamedSamples>,
        #[serde(default)]
        calibration_probes: Vec<ProbeSpec>,
        #[serde(default)]
        eval_probes: Vec<ProbeSpec>,
        #[serde(default)]
        threshold: Option<f64>,
    }
    fn default_mode() -> InputMode {
        InputMode::MouseKeyboard
    }

    let raw = fs::read_to_string(&args.input)
        .map_err(|e| failed(format!("cannot read {}: {e}", shown(&args.input))))?;
    let cohort: CohortInput = serde_json::from_str(&raw)
        .map_err(|e| failed(format!("cannot parse {}: {e}", shown(&args.input))))?;
    if cohort.features.len() != cohort.units.len() {
        return Err(failed(
            "features and units must have the same length in continuity input",
        ));
    }
    let feats: Vec<Feature> = cohort
        .features
        .into_iter()
        .zip(cohort.units)
        .map(|(name, unit)| Feature { name, unit })
        .collect();

    let mut pop_rows = Vec::new();
    let mut pop_people = Vec::new();
    for entry in &cohort.population {
        for row in &entry.rows {
            pop_rows.push(row.clone());
            pop_people.push(entry.person.clone());
        }
    }
    let mut pop_samples =
        Samples::new(feats.clone(), pop_rows).map_err(|e| failed(e.to_string()))?;
    if args.ratio_normalize {
        pop_samples = pop_samples.ratio_normalize();
    }
    let population = Population::learn(&pop_samples, &pop_people, Rules::default())
        .map_err(|e| failed(e.to_string()))?;

    let mut profiles = BTreeMap::new();
    for entry in &cohort.enroll {
        let mut s =
            Samples::new(feats.clone(), entry.rows.clone()).map_err(|e| failed(e.to_string()))?;
        if args.ratio_normalize {
            s = s.ratio_normalize();
        }
        let prof = population
            .enroll(&s, entry.input_mode)
            .map_err(|e| failed(e.to_string()))?;
        profiles.insert(entry.person.clone(), prof);
    }

    let score_probes = |specs: &[ProbeSpec]| -> Result<Vec<Comparison>> {
        let mut out = Vec::with_capacity(specs.len());
        for spec in specs {
            let profile = profiles.get(&spec.reference_id).ok_or_else(|| {
                failed(format!(
                    "probe references unknown enrolled profile '{}'",
                    spec.reference_id
                ))
            })?;
            let mut s = Samples::new(feats.clone(), spec.rows.clone())
                .map_err(|e| failed(e.to_string()))?;
            if args.ratio_normalize {
                s = s.ratio_normalize();
            }
            let dist = if args.shift_normalize {
                population.compare_shift_normalized(profile, &s, spec.input_mode)
            } else {
                population.compare(profile, &s, spec.input_mode)
            };
            let outcome = dist.map(|d| d.value).map_err(|why| why.kind());
            out.push(
                Comparison::new(spec.reference_id.clone(), spec.is_genuine, outcome)
                    .map_err(|e| failed(e.to_string()))?,
            );
        }
        Ok(out)
    };

    match args.action {
        args::ContinuityAction::Enroll => {
            let enrolled: Vec<Value> = profiles
                .iter()
                .map(|(id, p)| json!({ "reference_id": id, "medians": p.medians() }))
                .collect();
            let report = json!({
                "action": "enroll",
                "shift_normalize": args.shift_normalize,
                "ratio_normalize": args.ratio_normalize,
                "enrolled_count": enrolled.len(),
                "warnings": population.warnings(),
                "profiles": enrolled,
            });
            show(args.json, "continuity", &report, || {
                format!(
                    "Enrolled {} profiles ({} features, shift_normalize={}, ratio_normalize={}).",
                    profiles.len(),
                    feats.len(),
                    args.shift_normalize,
                    args.ratio_normalize
                )
            })
        }
        args::ContinuityAction::Calibrate => {
            let cal = score_probes(&cohort.calibration_probes)?;
            let chosen =
                choose_threshold(&cal, args.max_false_match).map_err(|e| failed(e.to_string()))?;
            let report = json!({
                "action": "calibrate",
                "max_false_match": args.max_false_match,
                "shift_normalize": args.shift_normalize,
                "ratio_normalize": args.ratio_normalize,
                "threshold": chosen.as_ref().map(|t| t.distance),
                "warning": chosen.as_ref().and_then(|t| t.warning.clone()),
                "calibration_probes": cal.len(),
            });
            show(args.json, "continuity", &report, || match chosen {
                Some(t) => format!(
                    "Calibrated continuity threshold: {:.4} (max false match {:.1}%).",
                    t.distance,
                    args.max_false_match * 100.0
                ),
                None => {
                    "No distance threshold matched any genuine probe within the false-match limit."
                        .to_owned()
                }
            })
        }
        args::ContinuityAction::Evaluate => {
            let cal = score_probes(&cohort.calibration_probes)?;
            let threshold = match cohort.threshold {
                Some(t) => t,
                None => choose_threshold(&cal, args.max_false_match)
                    .map_err(|e| failed(e.to_string()))?
                    .map(|t| t.distance)
                    .ok_or_else(|| {
                        failed("no threshold met the false-match limit on calibration_probes")
                    })?,
            };
            let eval_cmp = score_probes(&cohort.eval_probes)?;
            let evaluated =
                eval_continuity(&eval_cmp, threshold).map_err(|e| failed(e.to_string()))?;
            let report = json!({
                "action": "evaluate",
                "shift_normalize": args.shift_normalize,
                "ratio_normalize": args.ratio_normalize,
                "threshold": threshold,
                "evaluation": evaluated,
            });
            show(args.json, "continuity", &report, || {
                format!(
                    "Evaluated {} probes at threshold {:.4}: genuine accept {:.1}%, false match {:.1}%.",
                    eval_cmp.len(),
                    threshold,
                    evaluated.mate.rate.unwrap_or(0.0) * 100.0,
                    evaluated.false_match_rate.unwrap_or(0.0) * 100.0
                )
            })
        }
        args::ContinuityAction::Gap => {
            let mut genuine: BTreeMap<String, Vec<i64>> = BTreeMap::new();
            let mut nonmates: BTreeMap<String, i64> = BTreeMap::new();
            let mut assigned_pairs = BTreeSet::new();
            let mut assigned_nonmates = 0usize;
            for (idx, spec) in cohort.eval_probes.iter().enumerate() {
                let profile = profiles.get(&spec.reference_id).ok_or_else(|| {
                    failed(format!(
                        "probe references unknown enrolled profile '{}'",
                        spec.reference_id
                    ))
                })?;
                let mut s = Samples::new(feats.clone(), spec.rows.clone())
                    .map_err(|e| failed(e.to_string()))?;
                if args.ratio_normalize {
                    s = s.ratio_normalize();
                }
                let dist = if args.shift_normalize {
                    population.compare_shift_normalized(profile, &s, spec.input_mode)
                } else {
                    population.compare(profile, &s, spec.input_mode)
                };
                if spec.is_genuine {
                    assigned_pairs.insert(spec.reference_id.clone());
                    if let Ok(d) = dist {
                        genuine
                            .entry(spec.reference_id.clone())
                            .or_default()
                            .push((d.value * 100.0).round() as i64);
                    }
                } else {
                    assigned_nonmates += 1;
                    if let Ok(d) = dist {
                        nonmates.insert(format!("nm-{idx}"), (d.value * 100.0).round() as i64);
                    }
                }
            }
            let n_profiles = genuine.len();
            let targets: Vec<usize> = [n_profiles / 2, (n_profiles * 3) / 4, n_profiles]
                .into_iter()
                .filter(|&t| t >= 1 && t <= n_profiles)
                .collect();
            let gap = profile_threshold_gap(
                &genuine,
                &nonmates,
                assigned_pairs.len().max(n_profiles),
                assigned_nonmates.max(nonmates.len()),
                &targets,
                Limits::default(),
            )
            .map_err(|e| failed(e.to_string()))?;
            let report = json!({
                "action": "gap",
                "max_false_match": args.max_false_match,
                "shift_normalize": args.shift_normalize,
                "ratio_normalize": args.ratio_normalize,
                "gap": gap,
            });
            show(args.json, "continuity", &report, || {
                format!(
                    "Protocol B lookup-vs-threshold gap: {} eligible profiles, {} nonmates, {} targets compared.",
                    gap.eligible_pairs,
                    gap.eligible_nonmates,
                    gap.comparison.len()
                )
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use clap::Parser;
    use halbrand_hollin::EstimatorName;
    use tempfile::tempdir;

    use super::super::args::Cli;
    use super::*;
    use crate::demo::write_traces;

    #[test]
    fn a_command_that_was_stopped_does_nothing() {
        let folder = tempdir().unwrap();
        let at = |name: &str| folder.path().join(name).display().to_string();
        let [traces, study, out] = ["traces", "study.hb", "new.hb"].map(at);
        write_traces(1, Path::new(&traces)).unwrap();
        let (made, _) = Study::import(&traces, &study, &ImportOptions::default()).unwrap();
        // A test needs a model.
        let options = FitOptions {
            estimator: EstimatorName::Majority,
            challenger: None,
            ..FitOptions::default()
        };
        made.fit(&options).unwrap();
        let kept = fs::read(folder.path().join("study.hb/manifest.json")).unwrap();
        let stop = StopSignal::default();
        stop.stop();
        for words in [
            &["check", &traces][..],
            &["check", &study],
            &["diff", &traces, &traces, "--agents", "careful,quick"],
            &["import", &traces, "--out", &out],
            &["import", &traces, "--list-tools"],
            &["demo", "--out", &out],
            &["plan", &study],
            &["audit", &study],
            &["fit", &study],
            &["test", &study],
        ] {
            let cli = Cli::try_parse_from(["halbrand"].iter().chain(words)).unwrap();
            let done = run(cli.command, &stop);
            assert!(matches!(done, Err(Problem::Stopped)), "{words:?}");
        }
        assert!(!Path::new(&out).exists());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2);
        assert_eq!(
            fs::read(folder.path().join("study.hb/manifest.json")).unwrap(),
            kept
        );
    }

    #[test]
    fn a_path_can_be_typed_again() {
        for (path, expected) in [
            ("study.hb", "study.hb"),
            ("a/b-1_2/c.hb", "a/b-1_2/c.hb"),
            ("with space.hb", "'with space.hb'"),
            ("it's", "'it'\"'\"'s'"),
            ("a;rm", "'a;rm'"),
            ("$HOME", "'$HOME'"),
            ("", "''"),
        ] {
            assert_eq!(typed(Path::new(path)), expected);
        }
        let expected = if cfg!(windows) {
            r"a\b.hb"
        } else {
            r"'a\b.hb'"
        };
        assert_eq!(typed(Path::new(r"a\b.hb")), expected);
    }
}
