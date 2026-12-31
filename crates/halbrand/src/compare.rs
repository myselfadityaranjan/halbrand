//! Compares two tested studies.

use std::path::Path;

use halbrand_bundle::{Bundle, BundleError};
use halbrand_hollin::{compare_runs, ComparisonReport, EvaluationReport, Run};

use crate::error::{Error, Result};
use crate::report::{latest_test, EVALUATION, FIT};
use crate::stop::StopSignal;

/// Compares the selected models of two tested studies on the trials that they share.
pub fn compare(a: impl AsRef<Path>, b: impl AsRef<Path>) -> Result<ComparisonReport> {
    compare_until(a.as_ref(), b.as_ref(), &StopSignal::default())
}

/// Like [`compare`], but can be stopped.
pub(crate) fn compare_until(a: &Path, b: &Path, stop: &StopSignal) -> Result<ComparisonReport> {
    let (report_a, report_b) = (tested(a, stop)?, tested(b, stop)?);
    let (name_a, name_b) = (a.display().to_string(), b.display().to_string());
    Ok(compare_runs(
        &Run {
            name: &name_a,
            report: &report_a,
        },
        &Run {
            name: &name_b,
            report: &report_b,
        },
    )?)
}

/// The report of the last test of a study.
fn tested(folder: &Path, stop: &StopSignal) -> Result<EvaluationReport> {
    let bundle = Bundle::at(folder);
    let run = || folder.display().to_string();
    // Says why there is no report, if there is none.
    bundle
        .read_report(EVALUATION)
        .map_err(|error| match error {
            BundleError::NotWritten(_) => Error::NotTested(run()),
            other => other.into(),
        })?;
    let (contents, stored) = bundle.load_newest_with_reports(&[FIT, EVALUATION])?;
    let test = latest_test(&contents, &stored, stop)?;
    test.map_err(|why| Error::Stale { run: run(), why })
}
