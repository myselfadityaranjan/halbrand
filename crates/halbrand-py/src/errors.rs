//! What Python sees when something goes wrong, and how it can stop work that is going on.

use std::any::Any;
use std::fmt::Display;
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::process;
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use halbrand::Error;
use halbrand_anor::{printable_lines, AnorError};
use halbrand_bundle::BundleError;
use halbrand_hollin::HollinError;
use halbrand_traces::ImportError;
use halbrand_westfold::WestfoldError;
use pyo3::exceptions::PyOSError;
use pyo3::prelude::*;
use rayon::ThreadPoolBuilder;

use classes::*;

/// The exceptions of the package. Each is a `ValueError` too.
mod classes {
    use pyo3::import_exception;

    import_exception!(halbrand.errors, HalbrandError);
    import_exception!(halbrand.errors, InternalError);
    import_exception!(halbrand.errors, NotReadyError);
    import_exception!(halbrand.errors, StudyNotFoundError);
    import_exception!(halbrand.errors, TracesError);
    import_exception!(halbrand.errors, UnknownToolsError);
    import_exception!(halbrand.errors, UnreadableStudyError);
    import_exception!(halbrand.errors, WithdrawnError);
    import_exception!(halbrand.errors, WrongTypeError);
}

/// How long Ctrl-C can take to be noticed.
const PATIENCE: Duration = Duration::from_millis(10);

/// The text of an error, which can hold names from someone else's files.
fn shown(error: &impl Display) -> String {
    printable_lines(&error.to_string())
}

/// An error that callers have no reason to tell apart from others.
pub(crate) fn to_py_err(error: impl Display) -> PyErr {
    HalbrandError::new_err(shown(&error))
}

/// An argument is of a type that cannot be used.
pub(crate) fn wrong_type(problem: String) -> PyErr {
    WrongTypeError::new_err(problem)
}

/// Something is wrong with the text of a trace.
pub(crate) fn broken_trace(problem: impl Display) -> PyErr {
    TracesError::new_err(shown(&problem))
}

/// An error of the core as the exception that fits it.
pub(crate) fn raise(error: impl Into<Error>) -> PyErr {
    let error = error.into();
    let text = shown(&error);
    match error {
        Error::Study(error) => of_study(error, text),
        Error::Import(ImportError::UnknownTools(_)) => UnknownToolsError::new_err(text),
        Error::Import(_) => TracesError::new_err(text),
        Error::Models(error) => of_models(&error, text),
        Error::Revoked { .. } => WithdrawnError::new_err(text),
        Error::Design(WestfoldError::NotSplit | WestfoldError::NotPlaced { .. })
        | Error::StepFirst { .. }
        | Error::NotTested(_)
        | Error::UnknownOrigin(_)
        | Error::Outdated(_)
        | Error::Stale { .. } => NotReadyError::new_err(text),
        _ => HalbrandError::new_err(text),
    }
}

fn of_study(error: BundleError, text: String) -> PyErr {
    use BundleError as E;
    match error {
        E::NotAStudy(_) => StudyNotFoundError::new_err(text),
        // Python has a class of its own for each common problem with a file.
        E::Io { error, .. } => io::Error::new(error.kind(), text).into(),
        E::OldFileLeft { .. } => PyOSError::new_err(text),
        E::OtherFormat { .. }
        | E::NotRecorded(_)
        | E::Missing(_)
        | E::Changed(_)
        | E::Unreadable { .. }
        | E::Row { .. } => UnreadableStudyError::new_err(text),
        E::NotWritten(_) | E::Conflict | E::ChangedMeanwhile | E::StudyChanged => {
            NotReadyError::new_err(text)
        }
        E::Rule(AnorError::WithdrawnRecord { .. }) => WithdrawnError::new_err(text),
        _ => HalbrandError::new_err(text),
    }
}

fn of_models(error: &HollinError, text: String) -> PyErr {
    use HollinError as E;
    match error {
        E::SettingChanged { .. }
        | E::OtherModel { .. }
        | E::TrainingDataChanged
        | E::TestTrialsReused { .. }
        | E::NotTrained { .. }
        | E::MalformedEvaluation { .. } => NotReadyError::new_err(text),
        _ => HalbrandError::new_err(text),
    }
}

/// Does work of the core while other Python threads go on.
pub(crate) fn detached<T: Send>(
    py: Python<'_>,
    work: impl FnOnce() -> PyResult<T> + Send,
) -> PyResult<T> {
    py.detach(|| caught(|| on_living_threads(work)))
}

/// Like [`detached`], but Ctrl-C calls `stop`, which has to make the work end early.
pub(crate) fn interruptible<T: Send>(
    py: Python<'_>,
    stop: impl Fn() + Sync,
    work: impl FnOnce() -> PyResult<T> + Send,
) -> PyResult<T> {
    // A channel would not do: on a Mac, a process that is forked after it waited for one crashes
    // when it waits for another.
    let (ended, end) = (Mutex::new(false), Condvar::new());
    let has_ended = || ended.lock().unwrap_or_else(PoisonError::into_inner);
    let ends_soon = || {
        let waited = end.wait_timeout_while(has_ended(), PATIENCE, |ended| !*ended);
        *waited.unwrap_or_else(PoisonError::into_inner).0
    };
    py.detach(|| {
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                let result = on_living_threads(work);
                *has_ended() = true;
                end.notify_one();
                result
            });
            let mut signals = Ok(());
            // After a panic, nobody says that the work has ended.
            while signals.is_ok() && !ends_soon() && !worker.is_finished() {
                signals = Python::attach(|py| py.check_signals());
            }
            if signals.is_err() {
                stop();
            }
            // If the worker still ran, the end of the scope would wait in the same way as a channel.
            let result = worker.join().unwrap_or_else(|panic| Err(bug(&*panic)));
            signals.and(result)
        })
    })
}

/// Rayon starts the threads that all calls share only once, and a fork does not copy them. Work in
/// the new process would wait for them for ever, so it gets threads of its own.
fn on_living_threads<T: Send>(work: impl FnOnce() -> PyResult<T> + Send) -> PyResult<T> {
    static FIRST_PROCESS: OnceLock<u32> = OnceLock::new();
    if *FIRST_PROCESS.get_or_init(process::id) == process::id() {
        return work();
    }
    // Each call has its own. A thread that waits takes up other work, and if that was another call,
    // it could wait for a lock that the first call holds.
    let threads = ThreadPoolBuilder::new().build().map_err(to_py_err)?;
    threads.install(work)
}

/// Turns a panic into an exception, because `except Exception` would not notice it.
fn caught<T>(work: impl FnOnce() -> PyResult<T>) -> PyResult<T> {
    // The work owns or only reads what it uses, so nobody sees a value that is half changed.
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| Err(bug(&*panic)))
}

fn bug(panic: &(dyn Any + Send)) -> PyErr {
    let text = panic.downcast_ref::<String>().map(String::as_str);
    let text = text.or_else(|| panic.downcast_ref::<&str>().copied());
    InternalError::new_err(format!(
        "Halbrand has a bug and could not go on: {}. Please report it at {}/issues",
        text.unwrap_or("it did not say why"),
        env!("CARGO_PKG_REPOSITORY")
    ))
}
