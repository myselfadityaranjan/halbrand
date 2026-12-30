//! Sorts a shell command into one shared action, without keeping any of its text.

use crate::action::Action;

/// A step that does several things counts as the first of these that it does.
const STRONGEST_FIRST: [Action; 5] = [
    Action::Test,
    Action::Edit,
    Action::Run,
    Action::Search,
    Action::Read,
];

const TEST_SCRIPTS: [&str; 3] = ["runtests.py", "bin/test", "bin/doctest"];
const TEST_MODULES: [&str; 4] = ["pytest", "unittest", "nose", "tox"];
const OPERATORS: [char; 6] = [';', '&', '|', '<', '>', '\n'];

/// What a shell script does, judged by the strongest thing any of its commands does.
#[must_use]
pub fn shell_action(script: &str) -> Action {
    let text = without_comments(&without_heredocs(script));
    let mut found = [false; STRONGEST_FIRST.len()];
    for command in simple_commands(&text) {
        if let Some(action) = simple_action(&command) {
            if let Some(i) = STRONGEST_FIRST.iter().position(|a| *a == action) {
                found[i] = true;
            }
        }
    }
    let strongest = STRONGEST_FIRST.iter().zip(found).find(|(_, seen)| *seen);
    strongest.map_or(Action::Other, |(action, _)| *action)
}

/// One command between operators, and whether its output goes to a file.
#[derive(Debug, Default, PartialEq)]
struct SimpleCommand {
    words: Vec<String>,
    writes: bool,
}

/// Drops the body and the end line of every here-document, which is data and not a command.
fn without_heredocs(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut from = 0;
    while let Some(found) = text[from..].find("<<") {
        let start = from + found;
        let Some((word, line_end)) = heredoc_opening(text, start) else {
            kept.push_str(&text[from..=start]);
            from = start + 1;
            continue;
        };
        kept.push_str(&text[from..line_end]);
        from = heredoc_end(text, line_end + 1, word);
    }
    kept.push_str(&text[from..]);
    kept
}

/// The end word of the here-document opened at `start`, and where its opening line ends.
fn heredoc_opening(text: &str, start: usize) -> Option<(&str, usize)> {
    let rest = &text[start + 2..];
    let rest = rest.strip_prefix('-').unwrap_or(rest).trim_start();
    let quote = rest.chars().next().filter(|c| matches!(c, '\'' | '"'));
    let rest = &rest[quote.map_or(0, char::len_utf8)..];
    let word = &rest[..rest.find(|c| !is_word(c)).unwrap_or(rest.len())];
    let after = &rest[word.len()..];
    if word.is_empty() || quote.is_some_and(|q| !after.starts_with(q)) {
        return None;
    }
    let line_end = text.len() - after.len() + after.find('\n')?;
    Some((word, line_end))
}

/// Where the here-document whose body starts at `body` is over.
fn heredoc_end(text: &str, body: usize, word: &str) -> usize {
    for (newline, _) in text[body..].match_indices('\n') {
        let line = text[body + newline..].trim_start();
        if let Some(rest) = line.strip_prefix(word) {
            let rest = rest.trim_start_matches([' ', '\t']);
            if rest.is_empty() || rest.starts_with('\n') {
                return text.len() - rest.len();
            }
        }
    }
    text.len()
}

/// Drops comments. A comment starts at a word that begins with an unquoted `#`.
fn without_comments(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut from = 0;
    let mut previous = None;
    while let Some(c) = text[from..].chars().next() {
        let rest = &text[from..];
        let starts_word = previous
            .is_none_or(|p: char| p.is_whitespace() || matches!(p, ';' | '&' | '|' | '(' | ')'));
        let length = if c == '#' && starts_word {
            let comment = rest.find('\n').unwrap_or(rest.len());
            previous = rest[..comment].chars().next_back();
            from += comment;
            continue;
        } else {
            quoted_length(rest).unwrap_or(c.len_utf8())
        };
        kept.push_str(&rest[..length]);
        previous = rest[..length].chars().next_back();
        from += length;
    }
    kept
}

/// The length of the quoted string or escaped character that `text` starts with.
fn quoted_length(text: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    match chars.next()?.1 {
        '\'' => text[1..].find('\'').map(|end| end + 2),
        '"' => {
            while let Some((i, c)) = chars.next() {
                match c {
                    '"' => return Some(i + 1),
                    '\\' => _ = chars.next(),
                    _ => {}
                }
            }
            None
        }
        '\\' => {
            let (i, c) = chars.next()?;
            let hashes = text[i + c.len_utf8()..].chars().take_while(|c| *c == '#');
            Some(i + c.len_utf8() + hashes.count())
        }
        _ => None,
    }
}

/// Splits a script at its operators.
fn simple_commands(text: &str) -> Vec<SimpleCommand> {
    let tokens = tokens(text).unwrap_or_else(|| tokens_without_quoting(text));
    let mut commands = vec![SimpleCommand::default()];
    let mut tokens = tokens.into_iter();
    while let Some(token) = tokens.next() {
        let Some(command) = commands.last_mut() else {
            break;
        };
        if token.contains(|c| !OPERATORS.contains(&c)) {
            command.words.push(token);
        } else if token.contains(['<', '>']) {
            let target = tokens.next().unwrap_or_default();
            command.writes |= matches!(token.as_str(), ">" | ">>") && !target.starts_with("/dev/");
        } else {
            commands.push(SimpleCommand::default());
        }
    }
    commands
}

/// Splits a script into words without their quotes, and runs of operators. `None` means that a
/// quote is never closed.
fn tokens(text: &str) -> Option<Vec<String>> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&first) = chars.peek() {
        if is_blank(first) {
            chars.next();
            continue;
        }
        let mut token = String::new();
        if OPERATORS.contains(&first) {
            while let Some(c) = chars.next_if(|c| OPERATORS.contains(c)) {
                token.push(c);
            }
            tokens.push(token);
            continue;
        }
        while let Some(c) = chars.next_if(|c| !is_blank(*c) && !OPERATORS.contains(c)) {
            match c {
                '\\' => token.push(chars.next()?),
                '\'' => loop {
                    match chars.next()? {
                        '\'' => break,
                        c => token.push(c),
                    }
                },
                '"' => loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => match chars.next()? {
                            c @ ('"' | '\\') => token.push(c),
                            c => token.extend(['\\', c]),
                        },
                        c => token.push(c),
                    }
                },
                c => token.push(c),
            }
        }
        tokens.push(token);
    }
    Some(tokens)
}

fn tokens_without_quoting(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let operator = OPERATORS.contains(&first);
        let same = |c: char| {
            if operator {
                OPERATORS.contains(&c)
            } else {
                !c.is_whitespace() && !OPERATORS.contains(&c)
            }
        };
        let length = rest.find(|c| !same(c)).unwrap_or(rest.len());
        if length == 0 {
            rest = &rest[first.len_utf8()..];
        } else {
            tokens.push(rest[..length].to_owned());
            rest = &rest[length..];
        }
    }
    tokens
}

/// What one command does. `None` means nothing worth counting, such as `cd`.
fn simple_action(command: &SimpleCommand) -> Option<Action> {
    let words = without_wrappers(&command.words);
    let (path, arguments) = words.split_first()?;
    let name = path.rsplit('/').next().unwrap_or(path);
    if command.writes && matches!(name, "cat" | "echo" | "printf") {
        return Some(Action::Edit);
    }
    if is_ignored(name) {
        return None;
    }
    if is_test_script(path) {
        return Some(Action::Test);
    }
    match name {
        "sed" if edits_in_place(arguments) => return Some(Action::Edit),
        "sed" => return Some(Action::Read),
        "perl" if edits_in_place(arguments) => return Some(Action::Edit),
        "git" => return Some(git_action(arguments)),
        _ => {}
    }
    if is_python(name) || matches!(name, "manage.py" | "coverage") {
        let tests = runs_tests(arguments);
        return Some(if tests { Action::Test } else { Action::Run });
    }
    let is_script = path.contains('/') || name.ends_with(".py") || name.ends_with(".sh");
    known_command(name).or(is_script.then_some(Action::Run))
}

/// Skips what stands before the command itself: keywords, settings, and tools that start others.
fn without_wrappers(mut words: &[String]) -> &[String] {
    while let Some((first, rest)) = words.split_first() {
        if is_wrapper(first) {
            let options = rest
                .iter()
                .take_while(|w| w.starts_with('-') || is_duration(w) || sets_variable(w));
            words = &rest[options.count()..];
        } else if is_keyword(first) || sets_variable(first) {
            words = rest;
        } else {
            break;
        }
    }
    words
}

fn git_action(arguments: &[String]) -> Action {
    match arguments.iter().find(|a| !a.starts_with('-')) {
        Some(verb) => match verb.as_str() {
            "blame" | "branch" | "describe" | "diff" | "log" | "ls-files" | "ls-tree"
            | "remote" | "rev-parse" | "show" | "status" | "tag" => Action::Read,
            "grep" => Action::Search,
            _ => Action::Edit,
        },
        None => Action::Edit,
    }
}

/// Whether Python, or a script that takes the same arguments, was asked to run tests.
fn runs_tests(arguments: &[String]) -> bool {
    let last = arguments.len().saturating_sub(1);
    if let Some(flag) = arguments[..last].iter().position(|a| a == "-m") {
        let module = arguments[flag + 1].as_str();
        let package = module.split('.').next().unwrap_or(module);
        let verb = arguments.get(flag + 2).map(String::as_str);
        return TEST_MODULES.contains(&package) || (module == "django" && verb == Some("test"));
    }
    let script = arguments.iter().position(|a| !a.starts_with('-'));
    match script {
        Some(at) if !arguments[..at].iter().any(|a| a == "-c") => {
            let script = arguments[at].as_str();
            let takes_verb = script.ends_with("manage.py") || script.ends_with("setup.py");
            let verb = arguments.get(at + 1).map(String::as_str);
            is_test_script(script) || script == "test" || (takes_verb && verb == Some("test"))
        }
        _ => arguments.first().is_some_and(|a| a == "test"),
    }
}

fn is_test_script(path: &str) -> bool {
    TEST_SCRIPTS.iter().any(|script| path.ends_with(script))
}

/// Looks for `-i`, also among other short options, and `--in-place`.
fn edits_in_place(arguments: &[String]) -> bool {
    arguments.iter().any(|argument| {
        argument.strip_prefix('-').is_some_and(|options| {
            options.starts_with("-in-place")
                || options
                    .chars()
                    .take_while(|c| is_word(*c))
                    .any(|c| c == 'i')
        })
    })
}

fn is_python(name: &str) -> bool {
    let version = name.strip_prefix("python");
    version.is_some_and(|v| v.chars().all(|c| c.is_numeric() || c == '.'))
}

fn is_duration(word: &str) -> bool {
    let number = word.strip_suffix(['s', 'm', 'h']).unwrap_or(word);
    !number.is_empty() && number.chars().all(char::is_numeric)
}

fn sets_variable(word: &str) -> bool {
    let name = word.split_once('=').map(|(name, _)| name);
    name.is_some_and(|n| !n.is_empty() && n.chars().all(is_word))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r')
}

fn is_wrapper(word: &str) -> bool {
    matches!(
        word,
        "command" | "env" | "exec" | "nohup" | "stdbuf" | "sudo" | "time" | "timeout" | "xargs"
    )
}

fn is_keyword(word: &str) -> bool {
    matches!(
        word,
        "!" | "(" | "{" | "do" | "elif" | "else" | "if" | "then" | "until" | "while"
    )
}

fn is_ignored(name: &str) -> bool {
    matches!(
        name,
        "" | "}"
            | ")"
            | "["
            | "cd"
            | "done"
            | "echo"
            | "esac"
            | "exit"
            | "export"
            | "fi"
            | "for"
            | "popd"
            | "printf"
            | "pushd"
            | "set"
            | "sleep"
            | "true"
            | "unset"
    )
}

fn known_command(name: &str) -> Option<Action> {
    Some(match name {
        "awk" | "bat" | "cat" | "diff" | "du" | "file" | "head" | "less" | "ls" | "more" | "nl"
        | "od" | "pwd" | "sort" | "stat" | "tail" | "tree" | "uniq" | "wc" | "which" => {
            Action::Read
        }
        "ack" | "ag" | "egrep" | "fd" | "fgrep" | "find" | "grep" | "locate" | "rg" | "ripgrep" => {
            Action::Search
        }
        "apply_patch" | "applypatch" | "chmod" | "cp" | "dd" | "ed" | "ln" | "mkdir" | "mv"
        | "patch" | "rm" | "rmdir" | "tee" | "touch" | "truncate" | "unzip" => Action::Edit,
        "bash" | "black" | "cargo" | "conda" | "curl" | "django-admin" | "flake8" | "gcc"
        | "ipython" | "make" | "mypy" | "node" | "npm" | "npx" | "perl" | "pip" | "pip3"
        | "pylint" | "python" | "python3" | "ruff" | "sh" | "source" | "sphinx-build" | "tar"
        | "uv" | "wget" => Action::Run,
        "nosetests" | "py.test" | "pytest" | "tox" => Action::Test,
        _ => return None,
    })
}
