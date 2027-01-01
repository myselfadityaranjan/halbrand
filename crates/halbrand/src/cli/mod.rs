//! The command line. The program `halbrand` and Python's command of that name both call [`run`].

mod args;
mod commands;
mod overview;
mod progress;

use std::ffi::OsString;
use std::io::{self, Write};
use std::panic::{catch_unwind, set_hook, take_hook, AssertUnwindSafe};
use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::{CommandFactory, Parser};
use halbrand_anor::text::{printable, printable_lines};
use halbrand_traces::ImportError;
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::flag::{register, register_conditional_shutdown};
use signal_hook::low_level::exit;

use crate::demo::DemoError;
use crate::error::Error;
use crate::stop::StopSignal;
use args::Cli;

const DONE: u8 = 0;
const FAILED: u8 = 2;
/// The answer is one that a script should stop on.
const YES: u8 = 3;
const CANNOT_TELL: u8 = 4;
/// The command was stopped. Shells use this number for Ctrl-C.
const STOPPED: u8 = 130;

/// Runs the command that the program was started with. Ctrl-C stops it, and a second one ends it
/// at once.
pub fn main() -> ExitCode {
    let stop = StopSignal::default();
    if let Err(error) = stop_on_signals(&stop) {
        complain(&format!("warning: Ctrl-C may leave files behind: {error}"));
    }
    ExitCode::from(run(std::env::args_os().skip(1), &stop))
}

fn stop_on_signals(stop: &StopSignal) -> io::Result<()> {
    for signal in [SIGINT, SIGTERM] {
        // They run in this order, so the first signal finds nothing to end yet.
        register_conditional_shutdown(signal, STOPPED.into(), stop.shared())?;
        register(signal, stop.shared())?;
    }
    Ok(())
}

/// What Ctrl-C does while [`run`] works, for programs that get signals in another way than [`main`].
pub fn on_signal(stop: &StopSignal) {
    if stop.check().is_err() {
        exit(STOPPED.into());
    }
    stop.stop();
}

/// Runs one command, prints what it has to say, and returns the exit code. `args` are the words
/// after the name of the program.
pub fn run(args: impl IntoIterator<Item = OsString>, stop: &StopSignal) -> u8 {
    let words = [OsString::from("halbrand")].into_iter().chain(args);
    let words: Vec<OsString> = words.collect();
    let done = without_panic(|| match Cli::try_parse_from(&words) {
        Ok(cli) => commands::run(cli.command, stop),
        Err(other) => match other.kind() {
            ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => Ok(Done::new(other.to_string())),
            _ if words.len() == 1 => Err(Problem::NoCommand),
            _ => Err(misunderstood(&other, &words)),
        },
    });
    let said = done.and_then(|done| say(&done.text).map(|()| done.code));
    match said {
        Ok(code) => code,
        Err(Problem::Stopped) => {
            complain("stopped");
            STOPPED
        }
        Err(Problem::Failed(why)) => {
            complain(&format!("error: {}", printable(why.trim_end())));
            FAILED
        }
        Err(Problem::UnknownTools(list)) => {
            complain(&format!("error: {}", printable_lines(&list)));
            FAILED
        }
        Err(Problem::NoCommand) => {
            complain(args::HELP);
            FAILED
        }
    }
}

/// What a command prints, and its exit code.
struct Done {
    text: String,
    code: u8,
}

impl Done {
    fn new(text: String) -> Self {
        Self { text, code: DONE }
    }

    fn with_code(self, code: u8) -> Self {
        Self { code, ..self }
    }
}

/// Why a command has nothing to say.
#[derive(Debug)]
enum Problem {
    Stopped,
    /// It is printed on one line, because names in it could hold line breaks.
    Failed(String),
    /// Ends with lines to put into a file.
    UnknownTools(String),
    NoCommand,
}

impl From<Error> for Problem {
    fn from(error: Error) -> Self {
        match error {
            Error::Stopped => Self::Stopped,
            Error::Import(ImportError::UnknownTools(tools)) => {
                Self::UnknownTools(tools.to_string())
            }
            other => Self::Failed(other.to_string()),
        }
    }
}

impl From<DemoError> for Problem {
    fn from(error: DemoError) -> Self {
        Self::Failed(error.to_string())
    }
}

/// Puts on one line what clap says in several paragraphs.
fn misunderstood(error: &clap::Error, words: &[OsString]) -> Problem {
    let text = error.to_string();
    let mut parts = text.trim_start_matches("error: ").split("\n\n");
    let mut line = printable(&on_one_line(parts.next().unwrap_or_default()));
    for tip in parts.filter_map(|part| part.trim().strip_prefix("tip: ")) {
        line += &format!("; {}", printable(&on_one_line(tip)));
    }
    let mut help = "halbrand".to_owned();
    let command = words.get(1).and_then(|word| word.to_str());
    if let Some(command) = command.filter(|name| Cli::command().find_subcommand(name).is_some()) {
        help += &format!(" {command}");
    }
    Problem::Failed(format!("{line}; see {help} --help"))
}

fn on_one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Prints a text. A reader such as `head` may stop before its end.
fn say(text: &str) -> Result<(), Problem> {
    let mut out = io::stdout().lock();
    let said = writeln!(out, "{}", text.trim_end()).and_then(|()| out.flush());
    match said {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => Err(Problem::Failed(format!(
            "the output cannot be written: {error}"
        ))),
        _ => Ok(()),
    }
}

fn complain(text: &str) {
    // There is no place left to say that this went wrong.
    let _ = writeln!(io::stderr(), "{text}");
}

/// Turns a bug into an error on one line.
fn without_panic<T>(work: impl FnOnce() -> Result<T, Problem>) -> Result<T, Problem> {
    let usual = take_hook();
    set_hook(Box::new(|_| ()));
    let done = catch_unwind(AssertUnwindSafe(work));
    set_hook(usual);
    done.unwrap_or_else(|panic| {
        let text = panic.downcast_ref::<String>().map(String::as_str);
        let text = text.or_else(|| panic.downcast_ref::<&str>().copied());
        Err(Problem::Failed(format!(
            "Halbrand has a bug and could not go on: {}. Please report it at {}/issues",
            printable(text.unwrap_or("it did not say why")),
            env!("CARGO_PKG_REPOSITORY")
        )))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bug_is_an_error_on_one_line() {
        let found = without_panic(|| -> Result<(), Problem> { panic!("no\nrow {}", 7) });
        let Err(Problem::Failed(why)) = found else {
            panic!("the bug was not noticed");
        };
        assert!(why.starts_with("Halbrand has a bug and could not go on: no\\nrow 7. Please"));
        assert!(!why.contains('\n'));
    }

    /// Only a whole process shows what reaches its error output, so the test starts itself again.
    #[test]
    fn a_bug_prints_nothing_else() {
        const AGAIN: &str = "HALBRAND_TEST_WITH_A_BUG";
        if std::env::var_os(AGAIN).is_some() {
            assert!(without_panic(|| -> Result<(), Problem> { panic!("oh no") }).is_err());
            return;
        }
        let mut again = std::process::Command::new(std::env::current_exe().unwrap());
        again.args(["--exact", "cli::tests::a_bug_prints_nothing_else"]);
        let done = again.arg("--nocapture").env(AGAIN, "1").output().unwrap();
        let said = String::from_utf8(done.stdout).unwrap();
        assert!(said.contains("1 passed"), "{said}");
        assert_eq!(String::from_utf8(done.stderr).unwrap(), "");
    }

    #[test]
    fn help_lists_every_command_with_its_own_words() {
        for command in Cli::command().get_subcommands() {
            let about = command.get_about().unwrap();
            let line = format!("\n  {:<11} {about}\n", command.get_name());
            assert!(args::HELP.contains(&line), "{line}");
        }
    }

    #[test]
    fn every_option_has_a_line_of_help() {
        for command in Cli::command().get_subcommands() {
            for arg in command.get_arguments() {
                assert!(arg.get_help().is_some(), "{} {arg}", command.get_name());
            }
        }
    }
}
