//! What a piece of Python does that is written into a command, as in `python -c '...'`.

use std::collections::{BTreeMap, BTreeSet};

use crate::action::Action;

/// Modules whose `open` takes the path first, as the built-in one does.
const OPENING_MODULES: [&str; 7] = ["bz2", "codecs", "gzip", "io", "lzma", "os", "tokenize"];
/// Functions that put a file somewhere, with the module they belong to. Deleting and creating folders
/// is left out, because scripts that try something out do it to clean up.
const WRITING_FUNCTIONS: [(&str, &str); 7] = [
    ("os", "rename"),
    ("os", "replace"),
    ("shutil", "copy"),
    ("shutil", "copy2"),
    ("shutil", "copyfile"),
    ("shutil", "copytree"),
    ("shutil", "move"),
];
/// Methods that write a file, whatever they are called on.
const WRITING_METHODS: [&str; 2] = ["write_bytes", "write_text"];
/// Functions that run tests, with the module they belong to.
const TEST_FUNCTIONS: [(&str, &str); 9] = [
    ("doctest", "testfile"),
    ("doctest", "testmod"),
    ("nose", "main"),
    ("nose", "run"),
    ("numpy", "test"),
    ("pytest", "main"),
    ("sympy", "doctest"),
    ("sympy", "test"),
    ("unittest", "main"),
];
const TEST_NAMES: [&str; 2] = ["TextTestRunner", "run_tests"];

/// Tests count before files that are written, and both before anything else that runs.
pub fn python_action(code: &str) -> Action {
    let tokens = tokens(code);
    if calls_tests(&tokens) {
        Action::Test
    } else if writes_files(&tokens) {
        Action::Edit
    } else {
        Action::Run
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    Name(&'a str),
    Text(&'a str),
    Mark(char),
}

/// Every call as the name before the last dot, if there is one, and the name that is called.
fn calls<'a>(tokens: &'a [Token<'a>]) -> impl Iterator<Item = (usize, Option<&'a str>, &'a str)> {
    let renamed = renamed(tokens);
    tokens.windows(2).enumerate().filter_map(move |(i, pair)| {
        let [Token::Name(name), Token::Mark('(')] = pair else {
            return None;
        };
        let is_method = i > 0 && tokens[i - 1] == Token::Mark('.');
        let object = is_method.then(|| match i.checked_sub(2).map(|at| tokens[at]) {
            Some(Token::Name(object)) => renamed.get(object).copied().unwrap_or(object),
            _ => "",
        });
        Some((i, object, *name))
    })
}

/// What names stand for, as in `import sympy as sp`.
fn renamed<'a>(tokens: &[Token<'a>]) -> BTreeMap<&'a str, &'a str> {
    let names = tokens.windows(3).filter_map(|words| match words {
        [Token::Name(name), Token::Name("as"), Token::Name(here)] => Some((*here, *name)),
        _ => None,
    });
    names.collect()
}

fn calls_tests(tokens: &[Token]) -> bool {
    let imported = imported_tests(tokens);
    calls(tokens).any(|(at, object, name)| {
        let defined = at > 0 && matches!(tokens[at - 1], Token::Name("def" | "class"));
        match object {
            _ if TEST_NAMES.contains(&name) => !defined,
            Some(object) => TEST_FUNCTIONS.contains(&(object, name)),
            None => !defined && imported.contains(name),
        }
    })
}

/// The names that functions which run tests have here, as in `from sympy import test as check`.
fn imported_tests<'a>(tokens: &[Token<'a>]) -> BTreeSet<&'a str> {
    let mut found = BTreeSet::new();
    let mut package = None;
    let mut in_list = false;
    for (i, token) in tokens.iter().enumerate() {
        let before = i.checked_sub(1).map(|at| tokens[at]);
        match token {
            Token::Name("from") => {
                in_list = false;
                package = tokens.get(i + 1);
            }
            Token::Name("import") => in_list = true,
            Token::Name("as") | Token::Mark(',' | '(') => {}
            Token::Name(name) if in_list => match (before, package) {
                (Some(Token::Name("as")), _) => {}
                (Some(Token::Name("import") | Token::Mark(_)), Some(Token::Name(package))) => {
                    let here = match tokens.get(i + 1..i + 3) {
                        Some([Token::Name("as"), Token::Name(other)]) => other,
                        _ => name,
                    };
                    if TEST_FUNCTIONS.contains(&(package, name)) {
                        found.insert(*here);
                    }
                }
                _ => (in_list, package) = (false, None),
            },
            _ if in_list => (in_list, package) = (false, None),
            _ => {}
        }
    }
    found
}

fn writes_files(tokens: &[Token]) -> bool {
    let writes = |object: &str, name: &str| {
        WRITING_METHODS.contains(&name) || WRITING_FUNCTIONS.contains(&(object, name))
    };
    calls(tokens).any(|(_, object, name)| object.is_some_and(|object| writes(object, name)))
        || opens_for_writing(tokens)
}

/// Looks for `open` with a mode such as `'w'`.
fn opens_for_writing(tokens: &[Token]) -> bool {
    let mut opens = calls(tokens)
        .filter(|(_, _, name)| *name == "open")
        .peekable();
    // For every open bracket: the place where a mode can stand, and the current place.
    let mut brackets: Vec<(Option<usize>, usize)> = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        match token {
            Token::Mark('(' | '[' | '{') => {
                let call = opens.next_if(|(at, _, _)| at + 1 == i);
                let place = call.map(|(_, object, _)| {
                    usize::from(object.is_none_or(|o| OPENING_MODULES.contains(&o)))
                });
                brackets.push((place, 0));
            }
            Token::Mark(')' | ']' | '}') => _ = brackets.pop(),
            Token::Mark(',') => {
                if let Some((_, place)) = brackets.last_mut() {
                    *place += 1;
                }
            }
            Token::Text(text) if is_writing_mode(text) => {
                let named = i > 1 && tokens[i - 2] == Token::Name("mode");
                if let Some((Some(first), place)) = brackets.last() {
                    if place >= first || named {
                        return true;
                    }
                }
            }
            _ => {}
        }
    }
    false
}

fn is_writing_mode(text: &str) -> bool {
    text.len() <= 4
        && text.chars().all(|c| "rwaxbtU+".contains(c))
        && text.contains(['w', 'a', 'x', '+'])
}

fn tokens(code: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut rest = code;
    while let Some(c) = rest.chars().next() {
        let length = if c.is_whitespace() {
            c.len_utf8()
        } else if c == '#' {
            rest.find('\n').unwrap_or(rest.len())
        } else if is_name(c) {
            let length = rest.find(|c| !is_name(c)).unwrap_or(rest.len());
            // Letters right before a quote only say what kind of text follows.
            if length > 2 || !rest[length..].starts_with(['\'', '"']) {
                tokens.push(Token::Name(&rest[..length]));
            }
            length
        } else if matches!(c, '\'' | '"') {
            let (text, length) = text(rest, c);
            tokens.push(Token::Text(text));
            length
        } else {
            tokens.push(Token::Mark(c));
            c.len_utf8()
        };
        rest = &rest[length..];
    }
    tokens
}

/// The text that `code` starts with, and its length with the quotes.
fn text(code: &str, quote: char) -> (&str, usize) {
    let is_long = code.chars().take(3).filter(|c| *c == quote).count() == 3;
    let marks = if is_long { 3 } else { 1 };
    let body = &code[marks..];
    let mut skip = false;
    for (i, c) in body.char_indices() {
        if skip {
            skip = false;
        } else if c == '\\' {
            skip = true;
        } else if c == quote
            && body[i..]
                .chars()
                .take(marks)
                .filter(|c| *c == quote)
                .count()
                == marks
        {
            return (&body[..i], i + 2 * marks);
        } else if c == '\n' && !is_long {
            return (&body[..i], marks + i);
        }
    }
    (body, code.len())
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
