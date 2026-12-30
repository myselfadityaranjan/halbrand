//! Sorts a shell command into one shared action, without keeping any of its text.

mod launchers;
mod programs;
mod python;
mod script;

use std::collections::BTreeSet;

use crate::action::Action;
use launchers::{inside, launched, starts_container, without_options, Inside, RUNNERS, WRAPPERS};
use programs::Usual;
use script::Command;

pub use python::python_action;

/// A step that does several things counts as the first of these that it does.
const STRONGEST_FIRST: [Action; 5] = [
    Action::Test,
    Action::Edit,
    Action::Run,
    Action::Search,
    Action::Read,
];

/// How many scripts inside scripts are read, as in `bash -c "bash -c ..."`.
const DEEPEST: usize = 8;

/// What a shell script does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    /// The strongest thing any of its commands does.
    pub action: Action,
    /// The programs it starts that Halbrand does not know, and that therefore did not count.
    pub unknown: BTreeSet<String>,
}

/// Reads a shell script.
#[must_use]
pub fn read_script(script: &str) -> Script {
    let mut reader = Reader::default();
    let action = reader.script(script, None, 0).unwrap_or(Action::Other);
    let unknown = &reader.unknown - &reader.functions;
    Script { action, unknown }
}

/// Reads one command whose words are already split, as in `["bash", "-lc", "ls"]`.
#[must_use]
pub fn read_words(words: &[String]) -> Script {
    let mut reader = Reader::default();
    let action = match reader.program(words, None, 0) {
        Usual::Does(action) => action,
        Usual::Nothing | Usual::Unknown => Action::Other,
    };
    Script {
        action,
        unknown: &reader.unknown - &reader.functions,
    }
}

/// What a shell script does, judged by the strongest thing any of its commands does.
#[must_use]
pub fn shell_action(script: &str) -> Action {
    read_script(script).action
}

#[derive(Default)]
struct Reader {
    unknown: BTreeSet<String>,
    /// Functions that the script defines itself.
    functions: BTreeSet<String>,
}

impl Reader {
    /// `None` means that nothing in the script is worth counting.
    fn script(&mut self, text: &str, outer: Option<&str>, depth: usize) -> Option<Action> {
        if depth > DEEPEST {
            return Some(Action::Run);
        }
        let commands = script::commands(text);
        let mut strongest = None;
        for (at, command) in commands.iter().enumerate() {
            let input = input(command, &commands).or(outer.filter(|_| at == 0));
            let action = self.command(command, input, depth);
            strongest = stronger(strongest, action);
        }
        strongest
    }

    fn command(&mut self, command: &Command, input: Option<&str>, depth: usize) -> Option<Action> {
        let does = self.program(&command.words, input, depth);
        let writes = command.writes
            && matches!(
                does,
                Usual::Nothing | Usual::Does(Action::Read | Action::Search)
            );
        match does {
            _ if writes => Some(Action::Edit),
            Usual::Does(action) => Some(action),
            Usual::Nothing | Usual::Unknown => None,
        }
    }

    fn program(&mut self, words: &[String], input: Option<&str>, depth: usize) -> Usual {
        let mut words = words;
        let mut in_project = false;
        while let Some((first, rest)) = words.split_first() {
            let name = file_name(first);
            words = if sets_variable(first) {
                rest
            } else if let Some(inner) = launched(&RUNNERS, name, rest) {
                in_project = true;
                inner
            } else if let Some(inner) = launched(&WRAPPERS, name, rest) {
                let looks_up = rest.first().is_some_and(|w| w == "-v" || w == "-V");
                if name == "command" && looks_up {
                    return Usual::Does(Action::Read);
                }
                inner
            } else {
                break;
            };
        }
        let Some((path, arguments)) = words.split_first() else {
            return Usual::Nothing;
        };
        if in_project && programs::is_test_target(path) {
            return Usual::Does(Action::Test);
        }
        if let Some(does) = self.elsewhere(file_name(path), arguments, input, depth) {
            return does;
        }
        match self.known_program(path, arguments, input, depth) {
            Usual::Unknown if in_project => Usual::Does(Action::Run),
            Usual::Unknown => {
                self.unknown.insert(file_name(path).to_owned());
                Usual::Unknown
            }
            does => does,
        }
    }

    /// What a program does that only starts another one, in a container for example.
    fn elsewhere(
        &mut self,
        name: &str,
        arguments: &[String],
        input: Option<&str>,
        depth: usize,
    ) -> Option<Usual> {
        let does = match (inside(name, arguments), input) {
            _ if depth > DEEPEST => return None,
            (Some(inner), _) => self.inside(inner, input, depth),
            // Their shell reads the text.
            (None, Some(text)) if matches!(name, "ssh" | "su") => self.nested(text, None, depth),
            (None, _) => return None,
        };
        Some(match does {
            Usual::Nothing if starts_container(name, arguments) => Usual::Does(Action::Run),
            does => does,
        })
    }

    fn inside(&mut self, inner: Inside, input: Option<&str>, depth: usize) -> Usual {
        match inner {
            Inside::Program(words) => self.program(&words, input, depth + 1),
            Inside::Script(text) => self.nested(&text, input, depth),
            Inside::Several(all) => {
                let mut strongest = None;
                for one in all {
                    if let Usual::Does(action) = self.inside(one, input, depth) {
                        strongest = stronger(strongest, Some(action));
                    }
                }
                strongest.map_or(Usual::Nothing, Usual::Does)
            }
        }
    }

    fn known_program(
        &mut self,
        path: &str,
        arguments: &[String],
        input: Option<&str>,
        depth: usize,
    ) -> Usual {
        let name = file_name(path);
        if programs::is_test_script(path) || programs::runs_tests(name, arguments) {
            return Usual::Does(Action::Test);
        }
        let action = match name {
            "function" => {
                self.functions.extend(arguments.first().cloned());
                return Usual::Nothing;
            }
            "eval" => return self.nested(&arguments.join(" "), input, depth),
            "git" => programs::git_action(arguments),
            "sed" | "perl" | "ruby" if programs::edits_in_place(name, arguments) => Action::Edit,
            "awk" | "gawk" if arguments.iter().any(|a| a == "inplace") => Action::Edit,
            "tmux" if programs::reads_terminal(arguments) => Action::Read,
            "find" | "fd" | "fdfind" => return self.find(arguments, depth),
            "coverage" => started(name, arguments).map_or(Action::Run, |inner| python(inner, None)),
            _ if programs::is_shell(name) => return self.shell(arguments, input, depth),
            _ if programs::is_python(name) => python(arguments, input),
            // A program of the project can have the name of another one, as `./test` and `./split`.
            _ if path.starts_with("./") || path.starts_with("../") => Action::Run,
            _ => match programs::usual(name) {
                Usual::Unknown if is_script(path) => Action::Run,
                Usual::Nothing if is_script(path) && !is_installed(path) => Action::Run,
                usual => return usual,
            },
        };
        Usual::Does(action)
    }

    /// A script inside this one. Its first command can read what this one gets.
    fn nested(&mut self, text: &str, input: Option<&str>, depth: usize) -> Usual {
        self.script(text, input, depth + 1)
            .map_or(Usual::Nothing, Usual::Does)
    }

    fn shell(&mut self, arguments: &[String], input: Option<&str>, depth: usize) -> Usual {
        let mut takes_script = false;
        let mut words = arguments;
        while let Some((first, after)) = words.split_first() {
            if !first.starts_with(['-', '+']) || first == "-" {
                break;
            }
            let is_short = !first.starts_with("--");
            takes_script |= is_short && first.contains('c');
            let takes_value = is_short && first.ends_with(['o', 'O'])
                || matches!(first.as_str(), "--init-file" | "--rcfile");
            words = after.get(usize::from(takes_value)..).unwrap_or_default();
        }
        match (words.first(), input) {
            (Some(text), _) if takes_script => self.nested(text, input, depth),
            (Some(path), _) if path != "-" && programs::is_test_script(path) => {
                Usual::Does(Action::Test)
            }
            (None, Some(text)) => self.nested(text, None, depth),
            _ => Usual::Does(Action::Run),
        }
    }

    /// A search, and what it does with the files that it finds.
    fn find(&mut self, arguments: &[String], depth: usize) -> Usual {
        let mut strongest = Some(Action::Search);
        let mut rest = arguments;
        while let Some((first, after)) = rest.split_first() {
            rest = after;
            match first.as_str() {
                "-delete" | "-fprint" | "-fprintf" | "-fls" => {
                    strongest = stronger(strongest, Some(Action::Edit));
                }
                "-exec" | "-execdir" | "-ok" | "-okdir" | "-x" | "-X" | "--exec"
                | "--exec-batch"
                    if depth < DEEPEST =>
                {
                    let end = rest.iter().position(|w| w == ";" || w == "+");
                    let (inner, after) = rest.split_at(end.unwrap_or(rest.len()));
                    if let Usual::Does(action) = self.program(inner, None, depth + 1) {
                        strongest = stronger(strongest, Some(action));
                    }
                    rest = after;
                }
                _ => {}
            }
        }
        strongest.map_or(Usual::Nothing, Usual::Does)
    }
}

/// The text that a command reads, if the script holds it.
fn input<'a>(command: &'a Command, commands: &'a [Command]) -> Option<&'a str> {
    let own = command.input.as_deref();
    own.or_else(|| {
        let before = commands.get(command.reads_from?)?;
        let copies = before.words.first().is_some_and(|w| w == "cat") && before.words.len() == 1;
        before.input.as_deref().filter(|_| copies)
    })
}

/// What Python does with these arguments.
fn python(arguments: &[String], mut input: Option<&str>) -> Action {
    let mut rest = arguments;
    while let Some((first, after)) = rest.split_first() {
        let Some(options) = first.strip_prefix('-').filter(|o| !o.is_empty()) else {
            break;
        };
        rest = after;
        if options.starts_with('-') {
            continue;
        }
        // The first letter that takes a value ends the option. The value can follow at once.
        let Some(at) = options.find(['c', 'm', 'W', 'X']) else {
            continue;
        };
        let (letter, attached) = options[at..].split_at(1);
        let value = if attached.is_empty() {
            let Some((value, after)) = rest.split_first() else {
                return Action::Run;
            };
            rest = after;
            value
        } else {
            attached
        };
        match letter {
            "c" => return python_action(value),
            "m" => match started(value, rest) {
                Some(inner) => (rest, input) = (inner, None),
                None => return python_module(value, rest),
            },
            _ => {}
        }
    }
    match (rest.split_first(), input) {
        (Some((path, arguments)), _) if path != "-" => python_script(path, arguments),
        (_, Some(code)) => python_action(code),
        _ => Action::Run,
    }
}

fn python_module(module: &str, arguments: &[String]) -> Action {
    const TESTS: [&str; 4] = ["doctest", "nose", "test", "unittest"];
    let package = module.split('.').next().unwrap_or(module);
    if TESTS.contains(&package) || programs::runs_tests(package, arguments) {
        return Action::Test;
    }
    if package == "django" && programs::runs_tests("django-admin", arguments) {
        return Action::Test;
    }
    python_script(&(module.replace('.', "/") + ".py"), arguments)
}

fn python_script(path: &str, arguments: &[String]) -> Action {
    let name = file_name(path);
    let takes_verb = matches!(name, "manage.py" | "setup.py");
    let tests = programs::is_test_script(path)
        || (takes_verb && programs::runs_tests("manage.py", arguments));
    if tests {
        Action::Test
    } else {
        Action::Run
    }
}

/// What Python gets from a module that starts it, as `coverage run` and `python -m pdb` do. They
/// take a script or `-m` with a module, as Python does.
fn started<'a>(module: &str, arguments: &'a [String]) -> Option<&'a [String]> {
    let values = programs::python_starter(module)?;
    let arguments = match arguments.split_first() {
        Some((verb, rest)) if module == "coverage" && verb == "run" => rest,
        _ if module == "coverage" => return None,
        _ => arguments,
    };
    let inner = arguments.iter().position(|word| word == "-m");
    let inner = inner.unwrap_or(arguments.len());
    let script = without_options(&arguments[..inner], values);
    Some(&arguments[inner - script.len()..])
}

fn stronger(a: Option<Action>, b: Option<Action>) -> Option<Action> {
    let found = |action: &&Action| a == Some(**action) || b == Some(**action);
    STRONGEST_FIRST.iter().find(found).copied()
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn is_script(path: &str) -> bool {
    const ENDINGS: [&str; 8] = [".bash", ".js", ".php", ".pl", ".py", ".rb", ".sh", ".ts"];
    path.contains('/') && !path.ends_with('/') || ENDINGS.iter().any(|end| path.ends_with(end))
}

fn is_installed(path: &str) -> bool {
    path.starts_with("/bin/") || path.starts_with("/usr/")
}

fn sets_variable(word: &str) -> bool {
    let name = word.split_once('=').map(|(name, _)| name);
    name.is_some_and(|n| {
        let n = n.strip_suffix('+').unwrap_or(n);
        !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '_')
    })
}
