//! What programs do, by their name and first arguments.

use super::launchers::{is_option, without_options};
use super::DEEPEST;
use crate::action::Action;

pub type Words = &'static [&'static str];

/// What the tables say about a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Usual {
    /// Nothing worth counting, such as `cd`.
    Nothing,
    Does(Action),
    Unknown,
}

/// Programs that do nothing but run tests.
const TEST_PROGRAMS: [&str; 34] = [
    "ava",
    "bats",
    "behave",
    "busted",
    "ctest",
    "cucumber",
    "ginkgo",
    "gotestsum",
    "green",
    "jasmine",
    "jest",
    "karma",
    "minitest",
    "mocha",
    "nose2",
    "nosetests",
    "nosetests3",
    "nox",
    "paratest",
    "pest",
    "phpunit",
    "prove",
    "ptw",
    "py.test",
    "pytest",
    "robot",
    "rspec",
    "stestr",
    "tap",
    "tox",
    "trial",
    "vitest",
    "ward",
    "zope-testrunner",
];

/// Programs whose first word says what to do. Their words for testing besides `test` come first, and
/// then the words that can stand before the one that counts, as in `npm run test`.
///
/// `run` is not among these if it starts a program of the project, as in `cargo run test`.
const COMMAND_PROGRAMS: [(&str, Words, Words); 41] = [
    ("anchor", &[], &["run"]),
    ("artisan", &[], &[]),
    ("bazel", &["coverage"], &[]),
    ("bazelisk", &["coverage"], &[]),
    ("buck2", &[], &[]),
    ("bun", &[], &["run"]),
    ("cabal", &[], &[]),
    ("cargo", &["t", "nextest", "tarpaulin", "llvm-cov"], &[]),
    ("composer", &[], &["run", "run-script"]),
    ("conan", &[], &[]),
    ("crystal", &["spec"], &[]),
    ("cypress", &["run"], &[]),
    ("dart", &[], &[]),
    ("deno", &[], &["task"]),
    ("django-admin", &[], &[]),
    ("dotnet", &["vstest"], &[]),
    ("dune", &["runtest"], &[]),
    ("flutter", &[], &[]),
    ("forge", &[], &[]),
    ("go", &[], &[]),
    ("hardhat", &[], &[]),
    ("hatch", &[], &["run"]),
    ("lerna", &[], &["run"]),
    ("manage.py", &[], &[]),
    ("meson", &[], &[]),
    ("mix", &[], &[]),
    ("molecule", &[], &[]),
    ("ng", &[], &["run"]),
    ("nimble", &[], &[]),
    ("npm", &["t", "tst"], &["run", "run-script"]),
    ("nx", &[], &["run"]),
    ("pants", &[], &[]),
    ("playwright", &[], &[]),
    ("pnpm", &["t"], &["run", "run-script"]),
    ("poe", &[], &[]),
    ("rails", &[], &[]),
    ("react-scripts", &[], &[]),
    ("stack", &[], &[]),
    ("swift", &[], &[]),
    ("yarn", &[], &["run", "workspace", "workspaces", "foreach"]),
    ("zig", &[], &["build"]),
];
const COMMAND_VALUES: Words = &[
    "-C",
    "-F",
    "--cwd",
    "--dir",
    "--directory",
    "--filter",
    "--manifest-path",
    "--package-path",
    "--prefix",
    "--project",
    "--settings",
];
/// For `pnpm`, `-w` takes no value.
const NPM_VALUES: Words = &["-C", "-w", "--prefix", "--workspace"];

/// Programs that take any number of targets, with their targets for testing besides `test`.
const BUILD_PROGRAMS: [(&str, Words); 18] = [
    ("ant", &[]),
    ("gmake", &["check"]),
    ("gradle", &["check"]),
    ("gradlew", &["check"]),
    ("inv", &[]),
    ("invoke", &[]),
    ("just", &["check"]),
    ("lein", &["midje"]),
    ("make", &["check"]),
    ("mvn", &["integration-test", "verify"]),
    ("mvnw", &["integration-test", "verify"]),
    ("ninja", &["check"]),
    ("rake", &["spec"]),
    ("rebar3", &["ct", "eunit", "proper"]),
    ("sbt", &[]),
    ("task", &[]),
    ("turbo", &[]),
    ("xcodebuild", &[]),
];
/// The number after `-j` is not here. It is no target for testing, and it can be left out.
const BUILD_VALUES: Words = &[
    "-C",
    "-P",
    "-f",
    "-p",
    "-pl",
    "-project",
    "-scheme",
    "-x",
    "--directory",
    "--exclude-task",
    "--file",
    "--filter",
    "--makefile",
];

/// Programs that run a script, with their options that take the next word as their value.
const INTERPRETERS: [(&str, Words); 5] = [
    ("node", NODE_VALUES),
    ("nodejs", NODE_VALUES),
    ("php", &["-c", "-d", "-r"]),
    ("ruby", &["-C", "-I", "-e", "-r"]),
    ("tsx", NODE_VALUES),
];
const NODE_VALUES: Words = &["-C", "-e", "-r", "--import", "--loader", "--require"];

/// Functions that run the tests of a package, in the code that `R` or `julia` gets.
const TEST_FUNCTIONS: [&str; 6] = [
    "Pkg.test(",
    "devtools::check(",
    "devtools::test(",
    "rcmdcheck",
    "testthat::",
    "tinytest::",
];

/// Whether a program was asked to run tests.
pub fn runs_tests(name: &str, arguments: &[String]) -> bool {
    match name {
        "R" if arguments.starts_with(&["CMD".into(), "check".into()]) => return true,
        "R" | "Rscript" | "julia" => return runs_test_code(arguments),
        "perl" | "ruby" if runs_test_file(name, arguments) => return true,
        _ => {}
    }
    let Some(values) = words_of(&INTERPRETERS, name) else {
        return tests(name, arguments);
    };
    let words = without_options(arguments, values);
    let options = &arguments[..arguments.len() - words.len()];
    options.iter().any(|option| option == "--test")
        || words.split_first().is_some_and(|(path, arguments)| {
            let name = path.rsplit('/').next().unwrap_or(path);
            tests(name.strip_suffix(".js").unwrap_or(name), arguments)
        })
}

/// Whether `R` or `julia` gets code that calls such a function, or the script that a package has for
/// its tests.
fn runs_test_code(arguments: &[String]) -> bool {
    let calls = |code: &str| {
        TEST_FUNCTIONS
            .iter()
            .any(|function| code.contains(function))
    };
    let code = arguments
        .windows(2)
        .filter(|pair| matches!(&*pair[0], "-e" | "-E" | "--eval"));
    code.into_iter().any(|pair| calls(&pair[1]))
        || arguments.iter().any(|word| {
            word.strip_prefix("--eval=").is_some_and(calls)
                || matches!(word.rsplit('/').next(), Some("runtests.jl" | "testthat.R"))
        })
}

/// Whether `perl` or `ruby` starts a file of tests, such as `t/a.t` or `test/a_test.rb`.
fn runs_test_file(name: &str, arguments: &[String]) -> bool {
    let words = without_options(arguments, &["-C", "-E", "-I", "-e", "-r"]);
    let options = &arguments[..arguments.len() - words.len()];
    // With code in an option, the files are what the code reads.
    let has_code = |word: &String| {
        let letters = word.strip_prefix('-').unwrap_or_default().chars();
        let mut flags = letters.take_while(|c| !['-', 'C', 'I', 'M', 'm', 'r'].contains(c));
        flags.any(|c| c.eq_ignore_ascii_case(&'e'))
    };
    let Some(path) = words.first().filter(|_| !options.iter().any(has_code)) else {
        return false;
    };
    if name == "perl" {
        return path.ends_with(".t");
    }
    // Elsewhere, a file with such a name is often a trial of the agent.
    let (folders, file) = path.rsplit_once('/').unwrap_or(("", path));
    let is_test = file.starts_with("test_") && file.ends_with(".rb")
        || ["_test.rb", "_spec.rb"]
            .iter()
            .any(|ending| file.ends_with(ending));
    is_test
        && folders
            .split('/')
            .any(|folder| matches!(folder, "test" | "tests" | "spec"))
}

/// Whether this is a program that does nothing but run tests. Debian writes the version of Python
/// behind some names, as in `pytest-3`.
fn is_test_program(name: &str) -> bool {
    let plain = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let of_python = matches!(plain, "nosetests-" | "py.test-" | "pytest-");
    of_python || TEST_PROGRAMS.contains(&name)
}

fn tests(name: &str, arguments: &[String]) -> bool {
    let (mut name, mut arguments) = (name, arguments);
    // One of these programs can start another one, as in `yarn nx test`.
    for _ in 0..DEEPEST {
        if is_test_program(name) {
            return true;
        }
        if matches!(name, "clj" | "clojure") {
            // Their options name what to use from the project, as in `-M:dev:test`.
            return arguments
                .iter()
                .filter(|word| is_option(word))
                .any(|word| word.split(':').any(is_test_target));
        }
        if matches!(name, "cmake" | "nx") {
            let is_check = |target| name == "cmake" && target == "check";
            if targets_in_options(arguments).any(|t| is_test_target(t) || is_check(t)) {
                return true;
            }
        }
        if let Some(more) = words_of(&BUILD_PROGRAMS, name) {
            let mut words = arguments;
            while let Some((target, after)) = without_options(words, BUILD_VALUES).split_first() {
                if is_test_target(target) || more.contains(&target.as_str()) {
                    return true;
                }
                words = after;
            }
            return false;
        }
        let Some((_, for_testing, before)) = command_program(name) else {
            return false;
        };
        let values = if name == "npm" {
            NPM_VALUES
        } else {
            COMMAND_VALUES
        };
        let mut words = without_options(arguments, values);
        while let Some((word, after)) = words.split_first() {
            if !before.contains(&word.as_str()) {
                break;
            }
            // The name of the workspace comes next.
            let skipped = usize::from(word == "workspace").min(after.len());
            words = without_options(&after[skipped..], values);
        }
        let Some((word, after)) = words.split_first() else {
            return false;
        };
        if is_test_target(word) || for_testing.contains(&word.as_str()) {
            return true;
        }
        (name, arguments) = (word, after);
    }
    false
}

/// The targets that options name, such as `a` and `b` in `cmake --build . --target a b`.
fn targets_in_options(arguments: &[String]) -> impl Iterator<Item = &str> {
    let mut names_targets = false;
    let named = arguments.iter().map(move |word| {
        if !is_option(word) {
            return if names_targets { word } else { "" };
        }
        let (option, value) = word.split_once('=').unwrap_or((word, ""));
        names_targets = matches!(option, "-t" | "--target" | "--targets");
        if names_targets {
            value
        } else {
            ""
        }
    });
    named.flat_map(|names| names.split(','))
}

fn command_program(name: &str) -> Option<&'static (&'static str, Words, Words)> {
    let mut programs = COMMAND_PROGRAMS.iter();
    programs.find(|(program, ..)| *program == name)
}

fn words_of(table: &[(&str, Words)], name: &str) -> Option<Words> {
    let row = table.iter().find(|(program, _)| *program == name);
    row.map(|(_, words)| *words)
}

/// Whether the name of a script or a target says that it runs tests, as in `test:unit`.
pub fn is_test_target(name: &str) -> bool {
    const TESTS: [&str; 11] = [
        "doctest",
        "doctests",
        "pytest",
        "runtest",
        "runtests",
        "test",
        "testall",
        "tests",
        "testsuite",
        "unittest",
        "unittests",
    ];
    // What is done for the tests before or after they run, as in `test-deps`.
    const PREPARATIONS: [&str; 31] = [
        "assemble",
        "build",
        "classes",
        "clean",
        "compile",
        "create",
        "data",
        "dependencies",
        "deps",
        "download",
        "env",
        "fetch",
        "fixtures",
        "format",
        "gen",
        "generate",
        "image",
        "install",
        "jar",
        "lint",
        "list",
        "prepare",
        "report",
        "requirements",
        "resources",
        "server",
        "setup",
        "teardown",
        "typecheck",
        "types",
        "update",
    ];
    let name = name.split(' ').next().unwrap_or(name);
    let words = words_in(name);
    let has = |some: &[&str]| words.iter().any(|word| some.contains(&word.as_str()));
    // A target such as `build-and-test` does both.
    !name.contains(['.', '/', '=']) && has(&TESTS) && (!has(&PREPARATIONS) || has(&["and"]))
}

/// The words in a name such as `test-unit` or `testDebugUnitTest`.
fn words_in(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut after_small = false;
    for c in name.chars() {
        let is_letter = c.is_alphabetic();
        if !is_letter || (after_small && c.is_uppercase()) {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut().filter(|_| is_letter) {
            word.extend(c.to_lowercase());
        }
        after_small = c.is_lowercase();
    }
    words
}

pub fn is_test_script(path: &str) -> bool {
    const SCRIPTS: [&str; 3] = ["runtests.py", "bin/test", "bin/doctest"];
    SCRIPTS.iter().any(|script| path.ends_with(script))
}

/// Whether `tmux` only shows what is in a terminal, or which ones there are.
pub fn reads_terminal(arguments: &[String]) -> bool {
    let words = without_options(arguments, &["-L", "-S", "-c", "-f"]);
    words.first().is_some_and(|verb| {
        let others = [
            "capture-pane",
            "capturep",
            "display-message",
            "has-session",
            "ls",
            "lsp",
        ];
        others.contains(&verb.as_str()) || verb.starts_with("list-") || verb.starts_with("show-")
    })
}

/// What `git` does. Options of git itself stand before the word that says what to do.
pub fn git_action(arguments: &[String]) -> Action {
    const VALUES: Words = &["-C", "-c", "--git-dir", "--namespace", "--work-tree"];
    let words = without_options(arguments, VALUES);
    let Some((verb, rest)) = words.split_first() else {
        return Action::Read;
    };
    let first = rest.first().map_or("", String::as_str);
    match (verb.as_str(), first) {
        ("grep", _) => Action::Search,
        ("config", _) => git_config(rest),
        (
            "blame" | "branch" | "cat-file" | "cherry" | "count-objects" | "describe" | "diff"
            | "diff-files" | "diff-index" | "diff-tree" | "for-each-ref" | "help" | "log"
            | "ls-files" | "ls-remote" | "ls-tree" | "merge-base" | "name-rev" | "range-diff"
            | "reflog" | "remote" | "rev-list" | "rev-parse" | "shortlog" | "show" | "show-ref"
            | "status" | "tag" | "var" | "version" | "whatchanged",
            _,
        )
        | ("stash", "list" | "show")
        | ("submodule", "status" | "summary")
        | ("worktree", "list")
        | ("apply", "--check" | "--numstat" | "--stat" | "--summary")
        | ("check-attr" | "check-ignore" | "fsck", _) => Action::Read,
        _ => Action::Edit,
    }
}

/// `git config` reads a setting if it gets only the name of one.
fn git_config(arguments: &[String]) -> Action {
    const READS: Words = &["-l", "--list", "--get", "--get-all", "--get-regexp"];
    const EDITS: Words = &["-e", "--edit", "--unset", "--unset-all", "edit"];
    const VALUES: Words = &["-f", "--file", "--blob", "--type", "--default"];
    let has = |some: Words| arguments.iter().any(|word| some.contains(&word.as_str()));
    let reads = match without_options(arguments, VALUES) {
        _ if has(READS) => true,
        [] | [_] => !has(EDITS),
        [verb, ..] => matches!(verb.as_str(), "get" | "list"),
    };
    if reads {
        Action::Read
    } else {
        Action::Edit
    }
}

/// Looks for `-i`, also among other short options, and `--in-place`.
pub fn edits_in_place(name: &str, arguments: &[String]) -> bool {
    // The letters behind these belong to their value.
    let take_values = match name {
        "sed" => "ef",
        "ruby" => "CEFIKTWerx",
        _ => "CDEFIMefmx",
    };
    arguments.iter().any(|argument| {
        argument.strip_prefix('-').is_some_and(|options| {
            options.starts_with("-in-place")
                || options
                    .chars()
                    .take_while(|c| c.is_alphanumeric() && !take_values.contains(*c))
                    .any(|c| c == 'i')
        })
    })
}

/// Whether this starts Python. Scripts often keep its name in a variable, as in `$PYTHON` and
/// `${PYTHON:-python3}`.
pub fn is_python(name: &str) -> bool {
    let name = name.trim_matches(['$', '{', '}']).to_lowercase();
    let name = name.rsplit(":-").next().unwrap_or(&name);
    let version = name
        .strip_prefix("python")
        .or_else(|| name.strip_prefix("pypy"));
    name == "ipython" || version.is_some_and(is_version)
}

/// The options that take a value, for modules of Python that start a script or another module.
pub fn python_starter(module: &str) -> Option<Words> {
    const STARTERS: [(&str, Words); 5] = [
        (
            "coverage",
            &[
                "--concurrency",
                "--context",
                "--data-file",
                "--include",
                "--omit",
                "--source",
            ],
        ),
        ("cProfile", &["-o", "-s"]),
        ("pdb", &["-c"]),
        ("profile", &["-o", "-s"]),
        ("trace", &["-C", "-f"]),
    ];
    words_of(&STARTERS, module)
}

fn is_version(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii_digit() || c == '.')
}

pub fn is_shell(name: &str) -> bool {
    matches!(
        name,
        "ash" | "bash" | "dash" | "fish" | "ksh" | "sh" | "zsh"
    )
}

/// What a program does whatever its arguments are.
pub fn usual(name: &str) -> Usual {
    if is_key(name) {
        return Usual::Nothing;
    }
    if name.strip_prefix("pip").is_some_and(is_version) {
        return Usual::Does(Action::Run);
    }
    match name {
        "" | "$()" | ":" | "[" | "[[" | "]]" | "alias" | "bc" | "bg" | "break" | "builtin"
        | "case" | "cd" | "clear" | "command" | "continue" | "date" | "declare" | "dirname"
        | "basename" | "disown" | "doas" | "done" | "dotenv" | "echo" | "esac" | "eval"
        | "exec" | "exit" | "export" | "expr" | "false" | "fg" | "fi" | "for" | "function"
        | "getopts" | "hash" | "in" | "ionice" | "jobs" | "let" | "local" | "nice" | "nohup"
        | "popd" | "printf" | "pushd" | "read" | "readonly" | "return" | "select" | "seq"
        | "set" | "setsid" | "shift" | "shopt" | "sleep" | "stdbuf" | "sudo" | "test" | "time"
        | "timeout" | "trap" | "true" | "typeset" | "ulimit" | "umask" | "unalias" | "unset"
        | "wait" | "watch" | "xargs" | "xvfb-run" | "yes" | "}" | "caffeinate" | "flock"
        | "numactl" | "sshpass" | "taskset" | "tini" | "unbuffer" => Usual::Nothing,
        "arch" | "awk" | "base64" | "bat" | "batcat" | "bzcat" | "cat" | "cksum" | "cmp"
        | "column" | "comm" | "cut" | "df" | "diff" | "dir" | "du" | "env" | "exa" | "eza"
        | "file" | "fold" | "free" | "gawk" | "getconf" | "groups" | "head" | "hexdump"
        | "history" | "hostname" | "id" | "info" | "join" | "jq" | "ldd" | "less" | "ls"
        | "lsb_release" | "lscpu" | "lsof" | "man" | "mawk" | "md5sum" | "more" | "netstat"
        | "nl" | "nm" | "nproc" | "objdump" | "od" | "paste" | "pgrep" | "pr" | "printenv"
        | "ps" | "pstree" | "pwd" | "readelf" | "readlink" | "realpath" | "rev" | "sdiff"
        | "sed" | "sha1sum" | "sha256sum" | "shasum" | "sort" | "ss" | "stat" | "strings"
        | "tac" | "tail" | "top" | "tr" | "tree" | "tty" | "type" | "uname" | "uniq" | "uptime"
        | "vdir" | "wc" | "whereis" | "which" | "whoami" | "xxd" | "xzcat" | "yq" | "zcat"
        | "zless" => Usual::Does(Action::Read),
        "ack" | "ag" | "ast-grep" | "egrep" | "fd" | "fdfind" | "fgrep" | "find" | "fzf"
        | "grep" | "locate" | "pcregrep" | "pcre2grep" | "rg" | "ripgrep" | "zgrep" => {
            Usual::Does(Action::Search)
        }
        "apply_patch" | "applypatch" | "bzip2" | "chgrp" | "chmod" | "chown" | "cp" | "dd"
        | "dos2unix" | "ed" | "emacs" | "ex" | "gunzip" | "gzip" | "ln" | "mkdir" | "mkfifo"
        | "mktemp" | "mv" | "nano" | "patch" | "rename" | "rm" | "rmdir" | "rsync" | "shred"
        | "split" | "sponge" | "tee" | "touch" | "truncate" | "unix2dos" | "unzip" | "vi"
        | "vim" | "xz" | "zip" => Usual::Does(Action::Edit),
        "." | "R" | "Rscript" | "ansible-playbook" | "antlr4" | "apk" | "apptainer" | "apt"
        | "apt-get" | "ar" | "as" | "asdf" | "autoconf" | "automake" | "autopep8"
        | "autoreconf" | "aws" | "az" | "bandit" | "black" | "brew" | "bunx" | "c++" | "cc"
        | "chroot" | "clang" | "clang++" | "clang-format" | "clj" | "clojure" | "cmake"
        | "conda" | "coverage" | "curl" | "cython" | "dnf" | "docker" | "docker-compose"
        | "dpkg" | "dpkg-query" | "dvips" | "elixir" | "erl" | "erlc" | "eslint" | "fakeroot"
        | "ffmpeg" | "flake8" | "g++" | "gcc" | "gcloud" | "gdb" | "gem" | "gfortran" | "gh"
        | "ghc" | "gofmt" | "goimports" | "golangci-lint" | "gosu" | "gpg" | "groovy" | "helm"
        | "hg" | "iconv" | "irb" | "isort" | "java" | "javac" | "javap" | "jshint" | "julia"
        | "jupyter" | "kill" | "killall" | "kotlin" | "kotlinc" | "kubectl" | "latex"
        | "latexmk" | "ld" | "lldb" | "lua" | "luajit" | "lxc" | "mamba" | "micromamba"
        | "mise" | "mongo" | "msgfmt" | "multipass" | "mypy" | "mysql" | "nasm" | "nc"
        | "nerdctl" | "nim" | "nix-shell" | "node" | "nodejs" | "npx" | "nsenter" | "nvm"
        | "oc" | "ocaml" | "ocamlfind" | "opam" | "openssl" | "pandoc" | "parallel"
        | "pdflatex" | "pdm" | "perl" | "php" | "ping" | "pipenv" | "pipx" | "pixi"
        | "pkg-config" | "pkill" | "podman" | "podman-compose" | "poetry" | "pre-commit"
        | "prettier" | "psql" | "pycodestyle" | "pydocstyle" | "pyenv" | "pyflakes" | "pylint"
        | "pyright" | "qemu-system-x86_64" | "racket" | "rbenv" | "redis-cli" | "redis-server"
        | "rpm" | "ruby" | "ruff" | "runghc" | "runuser" | "rustc" | "rustfmt" | "rustup"
        | "rye" | "scala" | "scalac" | "scp" | "screen" | "service" | "sg" | "shellcheck"
        | "singularity" | "source" | "sphinx-build" | "sphinx-quickstart" | "sqlite3" | "ssh"
        | "strace" | "strip" | "su" | "su-exec" | "svn" | "swiftc" | "systemctl"
        | "systemd-run" | "tar" | "telnet" | "terraform" | "tmux" | "ts-node" | "tsc" | "tsx"
        | "twine" | "uv" | "uvicorn" | "uvx" | "vagrant" | "valgrind" | "virtualenv" | "wget"
        | "xelatex" | "yapf" | "yum" => Usual::Does(Action::Run),
        _ if words_of(&BUILD_PROGRAMS, name).is_some() || command_program(name).is_some() => {
            Usual::Does(Action::Run)
        }
        _ => Usual::Unknown,
    }
}

/// Whether this is a key that an agent pressed in a terminal, by the name that tmux gives it.
pub fn is_key(name: &str) -> bool {
    const KEYS: [&str; 13] = [
        "BSpace", "BTab", "DC", "Down", "End", "Enter", "Escape", "Home", "Left", "Right", "Space",
        "Tab", "Up",
    ];
    let combined = name.strip_prefix("C-").or_else(|| name.strip_prefix("M-"));
    KEYS.contains(&name) || combined.is_some_and(|key| key.chars().count() == 1)
}
