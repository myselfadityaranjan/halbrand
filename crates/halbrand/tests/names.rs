//! A program that depends only on `halbrand` can name every type that it gets or gives, and can
//! match on every error. So nothing here comes from another crate of Halbrand.

use std::collections::BTreeSet;
use std::fmt::Debug;
use std::panic::{RefUnwindSafe, UnwindSafe};

use halbrand::errors::{
    AnorError, BundleError, CheckError, EstelError, GilError, HollinError, ImportError, IthilError,
    Stale, ToolMapError, UnknownTools, WestfoldError,
};
use halbrand::records::{Manifest, Record, Tables, WithdrawalLedger};
use halbrand::{Error, Layout, Study, ToolMap};

/// Fails to compile if one of these types has no such name.
macro_rules! names {
    ($($name:ident)*) => {{
        $(let _ = std::any::type_name::<$name>();)*
        [$(stringify!($name)),*]
    }};
}

fn at_the_top() -> impl IntoIterator<Item = &'static str> {
    use halbrand::*;
    names! {
        Answer AuditOptions AuditReport Bundle CheckReport CheckScope ComparisonReport Deletion
        DiffAnswer DiffOptions DiffReport Error EstimatorName EvaluationReport FitOptions FitReport
        ImportOptions ImportReport Layout NewStudy PlanReport Selection StopSignal Study StudyReport
        TestOptions ToolMap Verdict Withdrawal
    }
}

fn in_reports() -> impl IntoIterator<Item = &'static str> {
    use halbrand::reports::*;
    names! {
        AgentScore Answer AssessmentState Assessment AtCutoff AuditAnswer AuditPass
        AuditRecommendation AuditRequest BlocksInReach CeilingReport Change CheckFindings Choice
        ClaimLevel CollectionPlan Counts CoverageStatus Cutoff Decision DesignProblem Estimate
        EstimatorName EvidenceReport FactorStatus FactorUse FittedModel FrontierMethod FrontierPoint
        FrontierPointStatus FrontierReport FrontierStatus GateCalibration GateReport GateRules
        GateSettings GateStatus GroupedInterval GroupedMethod HarnessComparison HarnessEffect
        ImportedRuns ImportedWith InputKind JointSuccess KeyReport Known KnownCounts KnownScore
        LeftOut LeftOutTrial LengthAlone LimitCheck LimitedStep LostRuns Manifest MissingSlot
        ModelInput ModelResult ModelSettings Named NotCompared Outcome OutlyingScore OutsiderAgent
        OutsiderComparison OutsiderCounts OutsiderScore Outsiders PairedSensitivity PairedTest Part
        Prediction ReasonLeftOut Reliability ReliabilityBin RepairRecommendation RuleReport
        ScoreCalibration ScoreComparison ScoreLimits ScoreVerdict Scorecard Scored ScoredTrial
        SelectedBecause SelectionResult ShuffleCheck Slice Slices SpanCounts SplitOrigin SplitRole
        StopReason TestOpening TestSet TooFewScores ToolUse TrainingData Uncertainty
        UnreadableTraces Verdict ViewDescriptor ViewReport VocabularyCoverage WarningCode WholeRuns
        WideField WithdrawalImpact WithdrawalRecord WithdrawnTrial Witness ZeroBudgetReport
    }
}

#[test]
fn every_type_on_the_page_of_the_reports_has_the_same_name_here() {
    let named: BTreeSet<&str> = at_the_top().into_iter().chain(in_reports()).collect();
    let page = include_str!("../../../docs/reports.md");
    let titles = page.lines().filter_map(|line| line.strip_prefix("### `"));
    let titles: BTreeSet<&str> = titles.filter_map(|title| title.strip_suffix('`')).collect();
    assert!(titles.len() > 80, "{titles:?}");
    let missing: Vec<_> = titles.difference(&named).collect();
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn every_type_in_the_report_of_a_diff_has_a_name() {
    use halbrand::reports::diff::*;
    names! {
        Answer Behaviour BehaviourVerdict Change ChangedTask Comparison HarnessRuns Outcome Range
        Report Results ToldApart Unfair Unknown Verdict Version
    };
}

#[test]
fn every_type_in_a_study_has_a_name() {
    use halbrand::records::*;
    names! {
        ArtifactLineageGraph ArtifactNode AssignmentRecord ClockDomain ContextRecord Factor
        ImportedWith IncompleteTrials InputMode LabelRecord LabelSource Manifest ObservationRecord
        Observations OutcomeRecord PhysicalUnit PlannedRole QualityFlag SourceGranularity SplitRole
        Tables TerminalStatus TestOpening TestUse TrialSplitRow Trust ViewDescriptor
        WithdrawalLedger WithdrawalRecord
    };
}

#[test]
fn every_type_in_the_settings_has_a_name() {
    use halbrand::settings::*;
    names! {
        AuditConfig ClaimLevel ExtractConfig GateConfig Pattern PrivacyConfig
        RecipeKind StudyConfig
    };
}

/// The rows of any table of a study.
fn rows<R: Record>(study: &Study) -> Result<Vec<R>, BundleError> {
    study.bundle().records()
}

/// The most exact error that a program can react to.
fn kind(error: &Error) -> &'static str {
    match error {
        Error::Study(BundleError::Rule(AnorError::MalformedStudy { .. })) => "settings",
        Error::Study(BundleError::NotAStudy(_)) => "no study",
        Error::Import(ImportError::NoFolder { .. }) => "no folder",
        Error::Import(ImportError::UnknownTools(tools)) => tools_of(tools),
        Error::Tools(ToolMapError::File { .. }) => "no file with tools",
        Error::Design(WestfoldError::NoTrials) => "no runs",
        Error::Features(GilError::Replay(IthilError::NegativeCutoff { .. })) => "cutoff",
        Error::Check(CheckError::NoRuns) => "nothing to check",
        Error::Audit(EstelError::TargetAboveBlocks { .. }) => "target",
        Error::Models(HollinError::NoFitTrials) => "nothing to learn from",
        Error::Stale {
            why: Stale::NoTraining,
            ..
        } => "not trained",
        _ => "another",
    }
}

fn tools_of(_: &UnknownTools) -> &'static str {
    "unknown tools"
}

#[test]
fn a_program_can_match_on_the_error_inside_an_error() {
    let folder = tempfile::tempdir().unwrap();
    let nowhere = folder.path().join("nowhere");
    let error = Study::open(&nowhere).check().unwrap_err();
    assert_eq!(kind(&error), "no study");
    let error = Study::import(&nowhere, folder.path().join("s.hb"), &Default::default());
    assert_eq!(kind(&error.unwrap_err()), "no folder");
    let error = rows::<halbrand::records::LabelRecord>(&Study::open(&nowhere)).unwrap_err();
    assert_eq!(kind(&error.into()), "no study");
}

#[test]
fn the_exact_error_of_a_call_becomes_the_error_of_every_step() {
    let files: Result<Tables, BundleError> = Study::open("nowhere").bundle().tables();
    assert!(matches!(files.unwrap_err().into(), Error::Study(_)));
    let layout: Result<Layout, ImportError> = "{nobody}".parse();
    assert!(matches!(layout.unwrap_err().into(), Error::Import(_)));
    let tools: Result<ToolMap, ToolMapError> = "no table".parse();
    assert!(matches!(tools.unwrap_err().into(), Error::Tools(_)));
    let manifest: Result<Manifest, AnorError> = Manifest::from_json("no manifest");
    assert!(matches!(manifest.unwrap_err().into(), Error::Study(_)));
    let mut ledger = WithdrawalLedger::new();
    ledger.revoke("report/fit.json", "asked");
    let withdrawn: Result<(), AnorError> = ledger.ensure_permitted("report/fit.json");
    let error = withdrawn.unwrap_err().into();
    assert!(matches!(error, Error::Revoked { step: "fit", .. }));
}

#[test]
fn a_study_can_go_to_other_threads_and_through_a_panic() {
    fn can<T: Send + Sync + Clone + Debug + UnwindSafe + RefUnwindSafe + 'static>() {}
    can::<Study>();
}
