//! What `study.toml` says, and whether Halbrand can run it.

use std::fmt::Display;

use halbrand_anor::{
    parse_study_toml, sha256_hex, ClaimLevel, ClockDomain, ObservationRecord, RecipeKind,
    StudyConfig,
};
use halbrand_gil::ViewKind;

use crate::error::{BundleError, Result};
use crate::names::Named;

fn unsupported(why: impl ToString) -> BundleError {
    BundleError::UnsupportedStudy(why.to_string())
}

/// The same for something that `study.toml` asks for.
fn not_possible(why: impl Display) -> BundleError {
    unsupported(format!("study.toml: {why}"))
}

/// Reads `study.toml` and checks that every view in it exists.
pub fn parse_study(text: &str) -> Result<StudyConfig> {
    let study = parse_study_toml(text)?;
    if let Some(i) = study.views.iter().position(|v| ViewKind::parse(v).is_err()) {
        let known = ViewKind::ALL.map(ViewKind::canonical_name).join(", ");
        return Err(not_possible(format!("views[{i}] must be one of {known}")));
    }
    Ok(study)
}

/// Reads `study.toml` and refuses what parses but could not run.
pub(crate) fn parse_supported(text: &str) -> Result<StudyConfig> {
    let study = parse_study(text)?;
    if study.recipe == RecipeKind::EnrolledContinuity {
        return Err(not_possible(
            "recipe = 'enrolled_continuity' cannot run as a study yet; in Python, \
             halbrand.hollin.RobustContinuityComparator compares enrolled profiles directly",
        ));
    }
    if study.claim == ClaimLevel::OperatorMode {
        return Err(not_possible(
            "claim = 'operator_mode' is not supported: no model of Halbrand tells people from \
             automation. If the study compares agents, the claim is 'model_family' or \
             'model_release'",
        ));
    }
    if study.claim == ClaimLevel::Runner {
        return Err(not_possible(
            "claim = 'runner' is not supported: coverage and training assume that every listed \
             candidate runs on several runners",
        ));
    }
    if study.in_steps() {
        for view in &study.views {
            if ViewKind::parse(view).is_ok_and(ViewKind::measures_time) {
                return Err(not_possible(format!(
                    "{view} measures time, so it needs cutoffs_ms, not cutoffs_steps"
                )));
            }
        }
    }
    Ok(study)
}

/// The clock of events that do not name one.
pub(crate) fn usual_clock(study: &StudyConfig) -> ClockDomain {
    if study.in_steps() {
        ClockDomain::StepOrder
    } else {
        ClockDomain::ServiceAvailability
    }
}

/// Keeps step numbers from being read as milliseconds, and the reverse.
pub(crate) fn check_clocks<'a>(
    clocks: impl IntoIterator<Item = Option<&'a str>>,
    study: &StudyConfig,
) -> Result<()> {
    let in_steps = study.in_steps();
    let is_step = |clock: Option<&str>| clock == Some(ClockDomain::StepOrder.name());
    if clocks.into_iter().any(|clock| is_step(clock) != in_steps) {
        return Err(unsupported(
            "events with clock_domain = 'step_order' go with cutoffs_steps in study.toml, and \
             events with real times go with cutoffs_ms",
        ));
    }
    Ok(())
}

pub(crate) fn check_new_clocks(events: &[ObservationRecord], study: &StudyConfig) -> Result<()> {
    if events
        .iter()
        .any(|e| e.clock_domain == ClockDomain::DeviceMonotonic)
    {
        return Err(unsupported(
            "device_monotonic times cannot be compared with a server cutoff; convert each batch \
             with to_server_clock, which marks it as 'mapped_cross_clock' (in Rust, it is in the \
             crate halbrand-ithil)",
        ));
    }
    check_clocks(events.iter().map(|e| Some(e.clock_domain.name())), study)
}

/// The checksum of `study.toml`, which is the same however the file ends its lines.
pub(crate) fn checksum(text: &str) -> String {
    sha256_hex(text.replace("\r\n", "\n").replace('\r', "\n").as_bytes())
}
