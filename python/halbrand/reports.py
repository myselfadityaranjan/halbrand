"""Types of everything that Halbrand returns as a dict, for editors and type checkers.

The report of a step is also stored in the `report/` folder of its study.

    from halbrand.reports import CheckReport

    def is_safe(report: CheckReport) -> bool:
        return report["answer"] == "no"
"""

from typing import Any, Literal, NotRequired, TypedDict

Answer = Literal["yes", "cannot_tell", "no"]
Verdict = Literal[
    "confounded",
    "confounded_by_version",
    "depends_on_harness",
    "no_runs",
    "one_harness",
    "too_few_tasks",
    "versions_differ",
    "mixed_versions",
    "runs_go_on",
    "unclear",
    "no_difference",
    "holds",
]
ScoreVerdict = Literal["changes_with_harness", "unclear", "units_differ", "missing_scores", "holds"]
CoverageStatus = Literal["crossed", "collect", "confounded_no_overlap"]
FactorStatus = Literal["not_recorded", "constant", "crossed", "not_crossed"]
SplitRole = Literal[
    "fit",
    "selection",
    "calibration",
    "test",
    "outsider_dev",
    "outsider_calibration",
    "outsider_test",
]
WarningCode = Literal[
    "no_shared_runner",
    "setup_names_agent",
    "factor_not_crossed",
    "agent_never_ran",
    "empty_part",
    "record_missing",
    "setting_of_one_task",
    "factor_unused",
    "outsiders",
    "events_missing",
    "labels_not_verified",
    "retention",
    "test_tasks_seen",
]
ReasonLeftOut = Literal["no_label", "labelled_after_test", "agent_in_other_part", "by_split_table"]
LimitedStep = Literal["audit", "fit", "evaluation"]
EstimatorName = Literal["majority", "single_feature", "cell_purity", "logistic", "white_tree"]
InputKind = Literal["feature_vector", "exact_key"]
FrontierStatus = Literal["exact", "unresolved"]
FrontierPointStatus = Literal["exact", "impossible", "unresolved"]
FrontierMethod = Literal[
    "group_unions", "key_subsets", "exact_branch_and_bound", "enumeration_limit"
]
StopReason = Literal["enumeration_limit", "work_limit", "time_limit"]
GateStatus = Literal[
    "open",
    "not_calibrated",
    "no_calibration_trials",
    "no_calibration_outsiders",
    "no_threshold_met_outsider_limit",
    "no_threshold_beats_silence",
    "not_used",
]
SelectedBecause = Literal[
    "best_on_selection", "tied", "only_model", "no_selection_trials", "chosen_for_test"
]
TrainingData = Literal["same", "different", "unknown"]
ClaimLevel = Literal[
    "operator_mode", "runner", "model_family", "model_release", "enrolled_continuity"
]
AssessmentState = Literal["issued", "abstain", "insufficient", "unsupported", "degraded"]

# --- halbrand import -----------------------------------------------------------------------------


class SpanCounts(TypedDict):
    """What traces of OpenTelemetry leave open about the runs of one agent in one harness.

    `written_by` names the libraries that wrote the tool calls. The examples are files.
    """

    calls: int
    calls_without_arguments: int
    overlapping_calls: int
    calls_not_run: int
    calls_of_subagents: int
    calls_outside: int
    traces_without_calls: int
    unknown_operations: list[str]
    written_by: list[str]
    lacking_spans: int
    lacking_ends: int
    incomplete_example: str | None
    without_agent: int
    without_agent_example: str | None
    files_of_several: int
    several_example: str | None
    files_of_parts: int


class ImportedRuns(TypedDict):
    """What was read of one agent in one harness.

    `runs_per_task` holds the fewest and the most runs of a task. `copy_example` names two files
    that hold the same, and `other_model` a model that does not look like the agent. `spans` is only
    there for traces of OpenTelemetry.
    """

    harness: str
    agent: str
    traces: int
    unreadable: int
    missing: int
    runs_per_task: list[int]
    versions: dict[str, int]
    unknown_versions: int
    unknown_ends: int
    copies: int
    copy_example: list[str] | None
    other_model: str | None
    steps: int
    other_steps: int
    commands: int
    unclear_commands: int
    unknown_programs: dict[str, int]
    spans: SpanCounts | None


class UnreadableTraces(TypedDict):
    """Traces that could not be used, all for the same reason."""

    harness: str
    agent: str
    reason: str
    traces: int
    examples: list[str]


class ToolUse(TypedDict):
    """One tool of a harness, and how the runs used it.

    `known` says where its meaning comes from: "nowhere", "from_trace", or the rule under the key
    "built_in" or "from_user". `incomplete` counts calls without the argument that the rule needs.
    """

    harness: str
    tool: str
    calls: int
    runs: int
    known: str | dict[str, str]
    incomplete: int
    problem: str | None
    arguments: list[str]


class ImportReport(TypedDict):
    """What `import_traces` found. `halbrand check` reads traces without a `bundle`."""

    bundle: NotRequired[str]
    tasks: int
    runs: list[ImportedRuns]
    unreadable: list[UnreadableTraces]
    tools: list[ToolUse]
    ignored_files: int
    ignored_examples: list[str]
    notes: list[str]
    warnings: list[str]


# --- halbrand plan -------------------------------------------------------------------------------


class MissingSlot(TypedDict):
    """A run that every agent was expected to have, and one does not."""

    block_id: str
    candidate: str
    runner: str
    condition: str


class RepairRecommendation(TypedDict):
    """One or two runs to collect next, and how many comparisons they complete."""

    slots: list[MissingSlot]
    newly_completed_agent_contrasts: int
    newly_completed_runner_contrasts: int
    total_new_contrasts: int
    estimated_cost: float
    contrasts_per_unit_cost: float
    completes_missing_factor_overlap: bool


class CollectionPlan(TypedDict):
    """Which runs of a crossed design are there."""

    status: CoverageStatus
    blocks: int
    complete_blocks: int
    missing_count: int
    has_cross_runner_overlap: bool
    missing_slots: list[MissingSlot]
    next_block_missing: list[MissingSlot]
    recommendations: list[RepairRecommendation]
    warning: str | None


class Part(TypedDict):
    """The trials that are kept for one purpose. Outsiders are not expected on every task."""

    groups: int
    tasks: int
    agents: int
    trials: int
    usable_trials: int
    missing_trials: int | None


class Outsiders(TypedDict):
    """The trials of unknown agents, and how many are left out for which reason."""

    trials: int
    agents: int
    excluded_trials: int
    excluded: dict[ReasonLeftOut, int]


class FactorUse(TypedDict):
    """How the runs used one factor, and which agents never ran under one of its values."""

    status: FactorStatus
    values: int
    missing: dict[str, list[str]]


class SplitOrigin(TypedDict):
    """Who made the splits, and how many trials joined after the first plan."""

    made_by_halbrand: bool
    rule: int | None
    added_trials: int


class DesignProblem(TypedDict):
    """A problem of the design, and the steps whose results it limits."""

    code: WarningCode
    text: str
    limits: list[LimitedStep]


class PlanReport(TypedDict):
    """What `Study.plan` returns.

    `complete` says that the agents can be compared and that no part lacks a run.
    """

    scope: str
    status: CoverageStatus
    complete: bool
    assigned_trials: int
    withdrawn_trials: int
    coverage: CollectionPlan
    sealed_missing_slots: list[MissingSlot]
    unrecorded_trials: int
    runners: list[str]
    conditions: list[str]
    context_shortcut_accuracy: float | None
    context_shortcut_chance: float | None
    context_shortcut_fields: list[str]
    context_shortcut_pairs: list[list[str]]
    context_shortcut_pairs_need_tasks: int | None
    parts: dict[SplitRole, Part]
    outsiders: Outsiders
    factors: dict[str, FactorUse]
    splits: SplitOrigin
    training_refused: str | None
    warnings: list[str]
    design_problems: list[DesignProblem]
    splits_materialized: bool


# --- halbrand check ------------------------------------------------------------------------------


class Estimate(TypedDict):
    """A number, its standard error, and the ends of its 95% interval."""

    value: float
    error: float
    low: float
    high: float


class LengthAlone(TypedDict):
    """The same numbers for a classifier that only sees how many actions each run had done."""

    within: list[Estimate]
    across: list[Estimate]
    drop: Estimate


class AtCutoff(TypedDict):
    """How often two agents were told apart, looking at the start of each run.

    `within` and `across` have one number for each harness of the comparison. `carries_over` says
    whether what sets the agents apart here is the same in both harnesses, or None if the tasks do
    not settle it. `length_alone` is None if some run does not say how long it was.
    """

    cutoff: int
    views: list[str]
    within: list[Estimate]
    across: list[Estimate]
    drop: Estimate
    p: float
    real: bool
    carries_over: bool | None
    length_alone: LengthAlone | None


class WholeRuns(TypedDict):
    """The whole runs of two agents, of which many go on after the last cutoff.

    `mean_actions` is the mean number of actions of a run, by harness and then by agent. Nine of ten
    runs have at most `nine_in_ten` actions.
    """

    mean_actions: list[list[float]]
    nine_in_ten: int
    length_alone: LengthAlone


class HarnessComparison(TypedDict):
    """Whether the harness could explain the difference between two agents.

    `versions_apart` says for each harness how much of the comparison is between runs in different
    versions of it, from 0 to 1, or None if that is not known. `tasks_needed` is about how many
    tasks both agents have to run to settle an unclear answer if the harness does not matter. It
    counts the ones that they do not finish and the ones that a plan keeps for later tests, and the
    study may already have that many. `enough_with_held_back` says that the kept ones should settle
    an unclear answer, or would be enough to check at all where there are too few. `whole_runs` is
    None if one of the two runs goes on after the last cutoff in at most a tenth of the comparisons
    of two runs, or if `lengths_known` is False. That is so if too many runs do not say how long
    they were.
    """

    agents: list[str]
    harnesses: list[str]
    ran_in: list[list[str]]
    versions_apart: list[float | None]
    answer: Answer
    verdict: Verdict
    finding: str
    advice: str | None
    tasks: int
    tasks_needed: int | None
    enough_with_held_back: bool
    runs: int
    runs_left_out: NotRequired[list[int]]
    steps: list[AtCutoff]
    lengths_known: bool
    whole_runs: WholeRuns | None


class ScoreComparison(TypedDict):
    """Whether the gap between the scores of two agents depends on the harness.

    `change_with_lost_runs` holds the lowest and the highest that the change could be if every run
    that failed, has no score or is missing had the lowest or the highest score of these agents in
    these harnesses. `range` says how far their scores are apart, without a few odd ones. `sizes`
    says for each harness and agent how far nine of ten scores that are not 0 are from it at most.
    """

    agents: list[str]
    harnesses: list[str]
    tasks: int
    means: list[list[Estimate]]
    gaps: list[Estimate]
    change: Estimate
    change_with_lost_runs: list[Estimate]
    range: float
    sizes: list[list[float]]
    p: float
    verdict: ScoreVerdict


class HarnessEffect(TypedDict):
    """How often the runs of one agent in two harnesses were told apart."""

    agent: str
    harnesses: list[str]
    tasks: int
    cutoffs: list[int]
    told_apart: list[Estimate]


class NotCompared(TypedDict):
    """Runs of two agents on the same tasks that were not compared.

    Too few of these tasks ran in the same versions of the harnesses. `runs` says how many runs
    there are in each version.
    """

    agents: list[str]
    harnesses: list[str]
    runs: dict[str, int]


class LostRuns(TypedDict):
    """Runs of one agent in one harness that say less than its others, or nothing.

    Of all `runs` there, `failed` ones failed or are incomplete, and `unscored` ones are completed
    and have no score, although another run of the task has one. `missing` ones are not among them:
    the agent ran the same tasks more often in another harness or version, and another agent did in
    this one.
    """

    agent: str
    harness: str
    runs: int
    failed: int
    unscored: int
    missing: int


class OutlyingScore(TypedDict):
    """A score that lies so far from the others that it alone could decide an answer."""

    agent: str
    harness: str
    score: float


class TooFewScores(TypedDict):
    """Two agents whose scores in two harnesses were not compared, although some runs have one.

    The two can also be versions of one harness, which `harnesses` then names with it. `tasks` says
    on how many tasks both agents have a score in both harnesses. A comparison takes 10.
    """

    agents: list[str]
    harnesses: list[str]
    tasks: int


class CheckReport(TypedDict):
    """What `Study.check` returns.

    If the study names groups of related tasks, each group counts as one task in `tasks` and
    everywhere else, and `tasks_in_groups` is the number of tasks in these groups.
    `why_without_actions` is the most common reason why completed runs have no usable actions. It is
    None if there are no such runs, or if most of them have no recorded actions.
    """

    scope: Literal["all_tasks", "development_tasks"]
    answer: Answer
    comparisons: list[HarnessComparison]
    scores: list[ScoreComparison]
    harness_effects: list[HarnessEffect]
    versions: dict[str, dict[str, list[str | None]]]
    not_compared: list[NotCompared]
    tests: int
    without_actions: int
    why_without_actions: str | None
    lost_runs: list[LostRuns]
    outlying_scores: list[OutlyingScore]
    too_few_scores: list[TooFewScores]
    cutoff_unit: str
    tasks: int
    tasks_held_back: int
    tasks_in_groups: int | None
    warnings: list[str]


# --- halbrand audit ------------------------------------------------------------------------------


class AuditRequest(TypedDict):
    """What a rule had to manage."""

    target: int
    budget: int
    max_known_errors: int


class ShuffleCheck(TypedDict):
    """How often a rule managed as much after the agents were shuffled."""

    shuffles: int
    passed: int
    undecided: int
    stopped_by: StopReason | None


class AuditPass(TypedDict):
    """What a pass is based on."""

    minimum: int | None
    at_most: int
    outsiders_usable: int
    outsiders_assigned: int
    keys: int
    repeated_keys: int
    shuffle: ShuffleCheck | None


class AuditAnswer(TypedDict):
    """Whether a rule can do what was asked. The numbers are there if it can.

    An `unresolved` answer says in `stopped_by` which limit ended the search. It has an
    `unconfirmed_pass` if only the tables with shuffled names are open. If there is
    `no_usable_evidence`, the answer has a `reason`.
    """

    status: Literal[
        "test_on_fresh_data",
        "bound_is_uninformative",
        "outsiders_not_assessed",
        "unresolved",
        "does_not_pass",
        "no_usable_evidence",
    ]
    stopped_by: NotRequired[StopReason]
    unconfirmed_pass: NotRequired[AuditPass | None]
    reason: NotRequired[str]
    minimum: NotRequired[int | None]
    at_most: NotRequired[int]
    outsiders_usable: NotRequired[int]
    outsiders_assigned: NotRequired[int]
    keys: NotRequired[int]
    repeated_keys: NotRequired[int]
    shuffle: NotRequired[ShuffleCheck | None]


class BlocksInReach(TypedDict):
    at_least: int
    at_most: int


class CeilingReport(TypedDict):
    """The most trials that any rule can name correctly if it must name them all."""

    n: int
    distinct_keys: int
    singleton_keys: int
    best_forced_correct: int
    unavoidable_errors: int
    conflicting_keys: list[str]


class FrontierPoint(TypedDict):
    """The fewest outsiders that a rule must name to complete `target` blocks.

    The last three keys are there for the `target` that was asked for. They show one such rule, and
    are empty if none is known.
    """

    target: int
    status: FrontierPointStatus
    minimum: int | None
    known_errors: int | None
    at_least: int | None
    at_most: int | None
    groups_met: NotRequired[list[str]]
    outside_rows_named: NotRequired[list[str]]
    required_keys: NotRequired[list[str]]


class FrontierReport(TypedDict):
    status: FrontierStatus
    method: FrontierMethod
    reason: StopReason | None
    width: int
    subsets_examined: int
    groups: int
    negative_rows: int
    max_known_errors: int
    conflicting_keys: list[str]
    blocked_groups: list[str]
    incomplete_groups: list[str]
    curve: list[FrontierPoint]


class ZeroBudgetReport(TypedDict):
    """The blocks that a rule can complete without naming any outsider."""

    total_groups: int
    safe_keys: list[str]
    safe_groups: list[str]
    conflicting_keys: list[str]


class KeyReport(TypedDict):
    """What is possible for models that read one kind of input."""

    answer: AuditAnswer
    blocks_in_reach: BlocksInReach
    ceiling: CeilingReport | None
    frontier: FrontierReport
    zero_budget_intersection: ZeroBudgetReport
    safe_by_runner: dict[str, list[str]]


class VocabularyCoverage(TypedDict):
    """How many of the recorded events the study counts by name."""

    listed_events: int
    unlisted_events: int
    unlisted_kinds: list[str]


class EvidenceReport(TypedDict):
    """The trials that an answer rests on."""

    blocks: int
    incomplete_blocks: dict[str, list[str]]
    failed_repeats: NotRequired[list[str]]
    known_assigned: int
    known_usable: int
    outsiders_assigned: int
    outsiders_usable: int
    vocabulary: NotRequired[VocabularyCoverage]


class ViewReport(TypedDict):
    """What one view of the trials allows.

    An `unsupported` view has a `reason` and nothing else. An `assessed` one has all other keys.
    Those of `KeyReport` are about models that read the exact key.
    """

    status: Literal["assessed", "unsupported"]
    reason: NotRequired[str]
    answer: NotRequired[AuditAnswer]
    blocks_in_reach: NotRequired[BlocksInReach]
    ceiling: NotRequired[CeilingReport | None]
    frontier: NotRequired[FrontierReport]
    zero_budget_intersection: NotRequired[ZeroBudgetReport]
    safe_by_runner: NotRequired[dict[str, list[str]]]
    feature_vector: NotRequired[KeyReport]
    evidence: NotRequired[EvidenceReport]


class AuditRecommendation(TypedDict):
    """What to do next. It names a view, its input and models if one is worth a test."""

    status: Literal[
        "test_on_fresh_data",
        "bound_is_uninformative",
        "outsiders_not_assessed",
        "unresolved",
        "no_listed_view_passes",
        "unsupported",
    ]
    target: int
    budget: int
    max_known_errors: int
    views_without_evidence: list[str]
    views: NotRequired[list[str]]
    view: NotRequired[str]
    input: NotRequired[InputKind]
    estimators: NotRequired[list[EstimatorName]]
    minimum: NotRequired[int | None]
    at_most: NotRequired[int]
    outsiders_usable: NotRequired[int]
    outsiders_assigned: NotRequired[int]
    keys: NotRequired[int]
    repeated_keys: NotRequired[int]
    shuffle: NotRequired[ShuffleCheck | None]


class AuditReport(TypedDict):
    """What `Study.audit` returns."""

    scope: str
    primary: str
    cutoff_unit: str
    dev_blocks: int
    dev_known_trials: int
    dev_outsider_trials: int
    request: AuditRequest
    views: dict[str, ViewReport]
    recommendation: AuditRecommendation
    warnings: list[str]


# --- halbrand fit --------------------------------------------------------------------------------


class GateSettings(TypedDict):
    max_outsider_naming_rate: float


class ModelSettings(TypedDict):
    """The settings that a model depends on."""

    candidates: list[str]
    extract: dict[str, Any]
    gate: GateSettings
    group_by: list[str]
    outside_candidate_test: bool
    primary: str
    seed: int


class GateCalibration(TypedDict):
    """The trials that set the limits of a gate. The last three are there if limits were tried."""

    known_trials: int
    outsider_trials: int
    outsider_agents: NotRequired[int]
    correct: NotRequired[int]
    wrong: NotRequired[int]
    outsiders_named: NotRequired[int]


class GateReport(TypedDict):
    """When a model names an agent, and when it stays silent.

    The limits depend on the model: the first three are for models with scores, and the last two
    for `cell_purity`.
    """

    status: GateStatus
    min_top_score: NotRequired[float]
    min_margin_gap: NotRequired[float]
    max_ood_z_distance: NotRequired[float]
    min_support: NotRequired[int]
    min_purity: NotRequired[float]
    calibration: GateCalibration


class OutsiderAgent(TypedDict):
    """How often an agent was named that the model does not know."""

    agent: str | None
    trials: int
    named: int


class SelectionResult(TypedDict):
    """What a model did with the trials that were used to choose between models."""

    known_trials: int
    correct: int
    wrong: int
    silent: int
    outsider_trials: int
    outsiders_named: int
    outsider_agents: list[OutsiderAgent]


class FittedModel(TypedDict):
    artifact: str
    sha256: str | None
    fit_trials: int
    fit_trials_unusable: int
    calibration_trials: int
    gate: GateReport


class FitReport(TypedDict):
    """What `Study.train` returns."""

    scope: str
    negative_control: bool
    primary_model: EstimatorName
    challenger_model: EstimatorName | None
    selected_model: EstimatorName
    selected_because: SelectedBecause | None
    selection: dict[EstimatorName, SelectionResult]
    view: str
    cutoff_ms: int
    cutoff_unit: str
    settings: ModelSettings
    models: dict[EstimatorName, FittedModel]
    training_records_sha256: str | None
    design_problems: list[DesignProblem]
    unlabelled_trials: dict[SplitRole, int]
    warnings: list[str]


# --- halbrand test -------------------------------------------------------------------------------


class GroupedInterval(TypedDict):
    """A share with an interval that allows for related trials."""

    estimate: float
    lower: float
    upper: float
    alpha: float
    method: Literal["korn_graubard"]
    n_groups: int
    n_trials: int
    effective_trials: float


class AgentScore(TypedDict):
    assigned: int
    correct: int
    wrong: int
    recall: float
    times_named: int


class KnownScore(TypedDict):
    """What a model did with the trials of the agents that it knows."""

    assigned: int
    withdrawn: int
    unlabelled: int
    issued: int
    correct: int
    wrong: int
    abstain: int
    insufficient: int
    unsupported: int
    degraded: int
    coverage: float
    selective_error: float | None
    passes_coverage_gate: bool
    per_candidate: dict[str, AgentScore]


class JointSuccess(TypedDict):
    """The blocks in which every known trial was named correctly.

    A trial without usable evidence is not missed if a repeat of the same run has some.
    """

    scheduled_blocks: int
    passed_blocks: int
    rate: float
    blocks: list[str]


class OutsiderScore(TypedDict):
    """What a model did with the trials of agents that it does not know."""

    assigned: int
    withdrawn: int
    agents: int
    eligible: int
    named_wrongly: int
    abstain: int
    insufficient: int
    unsupported: int
    degraded: int
    naming_rate_assigned: float | None
    naming_rate_eligible: float | None
    by_agent: list[OutsiderAgent]


class PairedSensitivity(TypedDict):
    """How often the answer changed when only the runner, or only the agent, was another one."""

    runner_pairs: int
    change_runner_all_state: int
    change_runner_both_issued: int
    agent_pairs: int
    change_agent_all_state: int
    change_agent_both_issued: int


class Uncertainty(TypedDict):
    blocks: int
    blocks_with_answers: int
    independent_groups: int
    groups_with_answers: int
    accuracy: GroupedInterval | None
    selective_error: GroupedInterval | None
    outsider_naming: GroupedInterval | None
    zero_error_95_upper_limit: float | None


class ReliabilityBin(TypedDict):
    lower_edge: float
    upper_edge: float
    trials: int
    mean_predicted: float | None
    observed_frequency: float | None


class Reliability(TypedDict):
    """How well the scores of a model match how often it is right."""

    trials: int
    brier_loss: float
    expected_calibration_error: float
    bins: list[ReliabilityBin]


class ScoreCalibration(TypedDict):
    all_scored: Reliability
    named_only: Reliability | None
    invalid_scores: int


class Scorecard(TypedDict):
    """What `compute_agent_scorecard` counts."""

    known: KnownScore
    joint_task_success: JointSuccess
    outsider: OutsiderScore
    paired_sensitivity: PairedSensitivity
    uncertainty: Uncertainty
    calibration: ScoreCalibration | None


class KnownCounts(TypedDict):
    assigned: int
    correct: int
    wrong: int
    silent: int
    unlabelled: int


class OutsiderCounts(TypedDict):
    assigned: int
    named: int


class Slice(TypedDict):
    """The test trials that ran under one condition."""

    seen_in_fit: bool
    seen_in_calibration: bool
    groups: int
    known: KnownCounts
    outsiders: OutsiderCounts


class WideField(TypedDict):
    """A field with too many values for a slice each."""

    test_values: int
    seen_in_fit: Slice | None
    not_seen_in_fit: Slice | None


class Prediction(TypedDict):
    """What a model said about one test trial. `factors` holds the fields listed in `vary`."""

    trial_id: str
    block_id: str
    group_id: str | None
    true_label: str | None
    runner: str | None
    condition: str | None
    factors: NotRequired[dict[str, str]]
    state: AssessmentState
    pred_label: str | None
    best_guess: str | None
    raw_score: float | None
    claim: ClaimLevel
    reason: str
    recording_sha256: str


class ModelResult(TypedDict):
    sha256: str
    gate: GateReport
    scorecard: Scorecard
    slices: dict[str, dict[str, Slice]]
    wide_fields: dict[str, WideField]
    known_predictions: list[Prediction]
    outsider_predictions: list[Prediction]


class LeftOutTrial(TypedDict):
    """A trial of the first test that a later one leaves out."""

    trial_id: str
    block_id: str
    outsider: bool


class TestSet(TypedDict):
    """How the test trials were used before, and whether they are still the same."""

    times_opened: int
    other_models_tested_before: int
    excluded: int
    left_out: list[LeftOutTrial]
    added: list[str]


class EvaluationReport(TypedDict):
    """What `Study.evaluate` returns."""

    scope: str
    claim: ClaimLevel
    vary: list[str]
    negative_control: bool
    view: str
    cutoff_ms: int
    cutoff_unit: str
    candidates: list[str]
    settings: ModelSettings
    training_records_sha256: str | None
    test_records_sha256: str
    selected_model: EstimatorName
    selected_because: SelectedBecause | None
    models: dict[EstimatorName, ModelResult]
    test_set: TestSet
    warnings: list[str]


# --- halbrand compare ----------------------------------------------------------------------------


class Change(TypedDict):
    a: Any
    b: Any


class LeftOut(TypedDict):
    """Shared trials that cannot be compared, by reason."""

    different_recordings: int
    different_labels: int
    unlabelled: int
    known_in_one_run_only: int


class Counts(TypedDict):
    correct: int
    wrong: int
    silent: int


class PairedTest(TypedDict):
    groups_that_differ: int
    p_value: float


class OutsiderComparison(TypedDict):
    compared_trials: int
    agents: int
    named_a: int
    named_b: int


class ComparisonReport(TypedDict):
    """What `compare_runs` returns."""

    run_a: str
    run_b: str
    model_a: EstimatorName
    model_b: EstimatorName
    changed_settings: dict[str, Change]
    training_data: TrainingData
    negative_control_a: bool
    negative_control_b: bool
    common_assigned_trials: int
    only_in_a: int
    only_in_b: int
    left_out: LeftOut
    compared_trials: int
    independent_groups: int
    counts_a: Counts
    counts_b: Counts
    both_correct: int
    only_a_correct: int
    only_b_correct: int
    neither_correct: int
    right_names: PairedTest
    wrong_names: PairedTest
    outsiders: OutsiderComparison
    disagreement_count: int
    disagreement_trials: list[str]


# --- The study itself ----------------------------------------------------------------------------


class TestOpening(TypedDict):
    """One look at the test trials, with the checksum of every model that was scored.

    The first one also lists the trials.
    """

    opened_at: str
    models: dict[str, str]
    trials: NotRequired[list[str]]


class TestUse(TypedDict):
    """What `RunBundle.record_test_opening` returns.

    `left_out` and `added` say which trials are different from the first test.
    """

    times_opened: int
    other_models_tested_before: int
    left_out: list[str]
    added: list[str]


class ImportedWith(TypedDict):
    """How the traces of an imported study were read."""

    halbrand: str
    layout: str
    tools: dict[str, Any]
    warnings: int


class ViewDescriptor(TypedDict):
    """What a view measures."""

    name: str
    revision: str
    feature_names: list[str]
    units: list[str]
    feature_meanings: list[str]
    requires_adjacency: bool
    supported_input_modes: list[str]


class Manifest(TypedDict):
    """What a study says about itself, from its `manifest.json`."""

    schema_version: int
    study_revision: str
    study_sha256: str
    input_snapshot_sha256: str
    extractor_versions: dict[str, str]
    seed: int
    scope: str
    owner: str
    created_at: str | None
    retention_days: int
    allowed_outputs: list[str]
    view_descriptors: dict[str, ViewDescriptor]
    artifact_checksums: dict[str, str]
    splits_made_with: dict[str, Any] | None
    test_set_openings: list[TestOpening]
    changes: int
    written_by: NotRequired[dict[str, str]]
    checked_before_split: NotRequired[bool]
    imported_with: NotRequired[ImportedWith]


class StudyReport(TypedDict):
    """What `Study.report` returns. A step that did not run yet, or whose result may no longer be
    used, is None. `withheld` says why."""

    manifest: Manifest
    plan: PlanReport | None
    check: CheckReport | None
    audit: AuditReport | None
    fit: FitReport | None
    evaluation: EvaluationReport | None
    withheld: list[str]


class WithdrawalRecord(TypedDict):
    record_id: str
    reason: str
    affected_artifacts: list[str]
    action: str


class Withdrawal(TypedDict):
    """What `Study.withdraw` returns: the models and reports that may no longer be used, and for a
    participant also their trials.

    `not_searched` lists the tables that could not be read. Without `assignments.parquet`, trials of
    a participant can be missing here. Repair it and withdraw the participant again."""

    record_id: str
    tainted_artifacts: list[str]
    requires_retraining: bool
    audit_entry: WithdrawalRecord
    not_searched: list[str]


class Deletion(TypedDict):
    """What `Study.delete_withdrawn` deleted: how many trials, and which models and reports.

    `kept` says in sentences what the study still holds about these trials."""

    trials: int
    artifacts: list[str]
    kept: list[str]


# --- Single calculations -------------------------------------------------------------------------


class ProfileGapRow(TypedDict):
    """The best distance threshold and the best rule of any kind, for one number of pairs."""

    target: int
    best_lookup: int | None
    best_lookup_at_least: int
    best_lookup_at_most: int
    smallest_threshold: int
    threshold_pairs: int
    threshold_false_matches: int
    threshold_penalty: int | None


class ProfileGapReport(TypedDict):
    """What `profile_threshold_gap` returns."""

    development_only: bool
    eligible_pairs: int
    assigned_pairs: int
    eligible_nonmates: int
    assigned_nonmates: int
    comparison: list[ProfileGapRow]


class ConfidenceInterval(TypedDict):
    """What `clopper_pearson_ci` returns."""

    estimate: float
    lower: float
    upper: float
    alpha: float
    n_units: int


class BootstrapInterval(TypedDict):
    """What `grouped_bootstrap_ci` returns."""

    mean: float
    lower: float
    upper: float
    alpha: float
    n_clusters: int
    n_resamples: int
    seed: int


class CalibrationBin(TypedDict):
    bin_index: int
    lower_edge: float
    upper_edge: float
    support: int
    mean_predicted: float | None
    observed_frequency: float | None


class CalibrationReport(TypedDict):
    """What `brier_calibration` returns."""

    n: int
    brier_loss: float
    expected_calibration_error: float
    bins: list[CalibrationBin]


class SplitRow(TypedDict):
    """What one trial may be used for."""

    trial_id: str
    group_id: str
    role: SplitRole
    excluded_reason: str | None


class FeatureRow(TypedDict):
    """What one view measured in one trial, in the order of the table's `feature_names`."""

    trial_id: str
    values: list[float]
    validity_mask: list[bool]
    coverage: float
    state: str
    reason: str | None
    exact_key: str | None
    input_key: str | None
    available_at_ms: int


class FeatureTable(TypedDict):
    """One view at one cutoff, with a row per trial."""

    view_name: str
    view_revision: str
    cutoff_ms: int
    feature_names: list[str]
    units: list[str]
    rows: list[FeatureRow]
