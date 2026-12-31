//! The steps of a study. Reports go to Python as JSON text.

use std::path::{Path, PathBuf};

use halbrand::{
    AuditOptions, AuditReport, CheckReport, ComparisonReport, EstimatorName, EvaluationReport,
    FitOptions, FitReport, ImportOptions, ImportReport, PlanReport, StopSignal, Study, TestOptions,
};
use pyo3::prelude::*;
use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::convert::{argument, count_from, to_json};
use crate::errors::{detached, interruptible, raise, to_py_err};
use crate::traces::tool_map;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyStudy>()?;
    m.add_function(wrap_pyfunction!(import_study, m)?)?;
    m.add_function(wrap_pyfunction!(compare_studies, m)?)?;
    m.add_function(wrap_pyfunction!(report_text, m)?)?;
    Ok(())
}

/// The steps of the study in a folder.
#[pyclass(name = "Study", module = "halbrand._core", frozen)]
struct PyStudy(PathBuf);

impl PyStudy {
    fn step<T: Serialize>(
        &self,
        py: Python<'_>,
        step: impl FnOnce(&Study) -> halbrand::Result<T> + Send,
    ) -> PyResult<String> {
        on_study(py, &self.0, |study| to_json(&step(study).map_err(raise)?))
    }
}

/// Works on a study while other Python threads go on, until it is done or Ctrl-C stops it.
pub(crate) fn on_study<T: Send>(
    py: Python<'_>,
    folder: &Path,
    work: impl FnOnce(&Study) -> PyResult<T> + Send,
) -> PyResult<T> {
    // A signal stops a study for good, so each piece of work has its own.
    let study = Study::open(folder).on_wait(log);
    let signal = study.stop_signal();
    interruptible(py, move || signal.stop(), || work(&study))
}

/// Tells the user why nothing happens. Python prints this on stderr, unless the program has set
/// up its logs in another way.
fn log(text: &str) {
    Python::attach(|py| {
        let logger = py
            .import("logging")
            .and_then(|logging| logging.call_method1("getLogger", ("halbrand",)));
        let logged = logger.and_then(|logger| logger.call_method1("warning", (text,)));
        if let Err(problem) = logged {
            problem.write_unraisable(py, None);
        }
    });
}

#[pymethods]
impl PyStudy {
    #[new]
    fn new(folder: PathBuf) -> Self {
        Self(folder)
    }

    /// Lets Python copy it, and send it to another process.
    fn __getnewargs__(&self) -> (&Path,) {
        (&self.0,)
    }

    fn plan(&self, py: Python<'_>) -> PyResult<String> {
        self.step(py, Study::plan)
    }

    fn check(&self, py: Python<'_>) -> PyResult<String> {
        self.step(py, Study::check)
    }

    #[pyo3(signature = (target, budget, max_known_errors))]
    fn audit(
        &self,
        py: Python<'_>,
        target: Option<&Bound<'_, PyAny>>,
        budget: Option<&Bound<'_, PyAny>>,
        max_known_errors: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<String> {
        let options = AuditOptions {
            target: count("target", 1, target)?,
            budget: count("budget", 0, budget)?,
            max_known_errors: count("max_known_errors", 0, max_known_errors)?,
        };
        self.step(py, |study| study.audit(&options))
    }

    #[pyo3(signature = (estimator, challenger, allow_negative_control))]
    fn fit(
        &self,
        py: Python<'_>,
        estimator: &Bound<'_, PyAny>,
        challenger: &Bound<'_, PyAny>,
        allow_negative_control: &Bound<'_, PyAny>,
    ) -> PyResult<String> {
        let challenger: Option<String> = argument("challenger", challenger)?;
        let options = FitOptions {
            estimator: named(&argument::<String>("estimator", estimator)?)?,
            challenger: challenger.as_deref().map(named).transpose()?,
            allow_negative_control: argument("allow_negative_control", allow_negative_control)?,
        };
        self.step(py, |study| study.fit(&options))
    }

    #[pyo3(signature = (model))]
    fn test(&self, py: Python<'_>, model: &Bound<'_, PyAny>) -> PyResult<String> {
        let model: Option<String> = argument("model_name", model)?;
        let options = TestOptions {
            model: model.as_deref().map(named).transpose()?,
        };
        self.step(py, |study| study.test(&options))
    }

    fn report(&self, py: Python<'_>) -> PyResult<String> {
        self.step(py, Study::report)
    }

    fn report_markdown(&self, py: Python<'_>) -> PyResult<String> {
        on_study(py, &self.0, |study| {
            Ok(study.report().map_err(raise)?.to_string())
        })
    }
}

/// Creates a study from a folder of traces. `tools` is the path of a tool map.
#[pyfunction]
fn import_study(
    py: Python<'_>,
    folder: &Bound<'_, PyAny>,
    out: &Bound<'_, PyAny>,
    layout: &Bound<'_, PyAny>,
    outsiders: &Bound<'_, PyAny>,
    cutoffs: &Bound<'_, PyAny>,
    tools: Option<PathBuf>,
) -> PyResult<String> {
    let folder: PathBuf = argument("folder", folder)?;
    let out: PathBuf = argument("out", out)?;
    let layout: String = argument("layout", layout)?;
    let options = ImportOptions {
        layout: layout.parse().map_err(raise)?,
        outsiders: argument("outsiders", outsiders)?,
        cutoffs: argument("cutoffs", cutoffs)?,
        tools: tool_map(tools.as_deref())?,
        stop: StopSignal::default(),
    };
    let import = || {
        let (_, report) = Study::import(&folder, &out, &options).map_err(raise)?;
        to_json(&report)
    };
    interruptible(py, || options.stop.stop(), import)
}

/// Compares two tested studies.
#[pyfunction]
fn compare_studies(py: Python<'_>, a: &Bound<'_, PyAny>, b: &Bound<'_, PyAny>) -> PyResult<String> {
    let (a, b): (PathBuf, PathBuf) = (argument("run_a", a)?, argument("run_b", b)?);
    detached(py, || to_json(&halbrand::compare(&a, &b).map_err(raise)?))
}

/// The report of a step as text for a reader.
#[pyfunction]
fn report_text(py: Python<'_>, step: &Bound<'_, PyAny>, report: &str) -> PyResult<String> {
    let step: String = argument("step", step)?;
    let step = step.as_str();
    detached(py, || match step {
        "import" => text::<ImportReport>(step, report),
        "plan" => text::<PlanReport>(step, report),
        "check" => text::<CheckReport>(step, report),
        "audit" => text::<AuditReport>(step, report),
        "fit" => text::<FitReport>(step, report),
        "test" => text::<EvaluationReport>(step, report),
        "compare" => text::<ComparisonReport>(step, report),
        _ => Err(to_py_err(format!(
            "there is no step '{step}'; expected one of: import, plan, check, audit, fit, test, \
             compare"
        ))),
    })
}

fn text<R: DeserializeOwned + ToString>(step: &str, report: &str) -> PyResult<String> {
    let report: R = serde_json::from_str(report).map_err(|problem| {
        to_py_err(format!(
            "this is not a report of {step}, or it is from another version of Halbrand; run \
             {step} again ({problem})"
        ))
    })?;
    Ok(report.to_string())
}

fn named(estimator: &str) -> PyResult<EstimatorName> {
    estimator.parse().map_err(raise)
}

/// Reads how many there are of something, if Python says so.
fn count(name: &str, least: usize, value: Option<&Bound<'_, PyAny>>) -> PyResult<Option<usize>> {
    let value = value.map(|value| count_from(least, name, value));
    value.transpose()
}
