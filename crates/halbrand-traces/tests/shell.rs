//! Which shared action a shell command counts as.

use halbrand_traces::{shell_action, Action};
use proptest::prelude::*;

#[track_caller]
fn check(action: Action, commands: &[&str]) {
    for command in commands {
        assert_eq!(shell_action(command), action, "{command}");
    }
}

#[test]
fn commands_count_as_what_they_do() {
    check(
        Action::Read,
        &[
            "cat a.py",
            "/bin/cat a.py",
            "nl -ba a.py | sed -n '1,80p'",
            "ls -la && git diff",
            "for f in a b; do cat $f; done",
        ],
    );
    check(
        Action::Search,
        &["grep -rn 'def f' src | head -20", "git grep -n foo"],
    );
    check(Action::Edit, &["rm -f a.py", "git stash", "git"]);
    check(
        Action::Run,
        &[
            "pip show numpy",
            "./manage.py check",
            "./build",
            "tool.sh",
            "perl x.pl",
        ],
    );
    check(
        Action::Other,
        &["", "C-c", "cd /repo", "echo hi", "unknown", "FOO=1"],
    );
}

#[test]
fn the_strongest_action_of_a_script_counts() {
    check(
        Action::Test,
        &["cat a.py; rm b.py; pytest", "cat a | pytest &"],
    );
    check(Action::Edit, &["python a.py && rm b.py || grep x y"]);
    check(Action::Run, &["grep x y\npython a.py"]);
    check(Action::Search, &["cat a.py | grep x"]);
}

#[test]
fn tests_are_recognised_however_they_are_started() {
    check(
        Action::Test,
        &[
            "python -m pytest -q tests/test_a.py",
            "python3.11 -W ignore -m unittest.mock",
            "python -m django test app",
            "cd /repo && PYTHONPATH=. timeout 60 python tests/runtests.py admin",
            "bin/test sympy/core",
            "python manage.py test app",
            "./manage.py test",
            "coverage run -m pytest",
        ],
    );
    check(
        Action::Run,
        &[
            "python -m django check",
            "python -c 'import pytest' test",
            "python manage.py migrate",
            "python -m",
        ],
    );
}

#[test]
fn files_written_by_any_means_are_edits() {
    check(
        Action::Edit,
        &[
            "sed -i 's/a/b/' a.py",
            "sed -i.bak -e 's/a/b/' a.py",
            "sed --in-place=.bak s/a/b/ a.py",
            "perl -pi -e s/a/b/ a.py",
            "echo hi > note.txt",
            "cat a >> b",
        ],
    );
    check(
        Action::Read,
        &["sed -n '1,5p' a.py", "sed s/i/x/ a.py", "cat a > /dev/null"],
    );
    check(
        Action::Run,
        &["python reproduce.py 2>/dev/null | grep Error"],
    );
}

#[test]
fn wrappers_and_settings_are_looked_through() {
    check(
        Action::Search,
        &["cd /repo && find . -name '*.py' | xargs grep -l 'x; rm y'"],
    );
    check(
        Action::Test,
        &[
            "sudo -E env A=1 timeout -k 5 60s nohup pytest",
            "if ! pytest; then",
        ],
    );
}

#[test]
fn here_documents_are_data() {
    check(
        Action::Edit,
        &[
            "cat > a.py <<'EOF'\nimport pytest\ngrep it's\nEOF",
            "cat <<'EOF' > a.py\nx\nEOF\npython a.py",
            "applypatch <<'PATCH'\n*** Begin\nPATCH",
            "cat <<-\"END\" > a\npytest\n\tEND  \nls",
        ],
    );
    check(
        Action::Run,
        &[
            "python - <<'PY'\nprint('pytest')\nPY",
            "python <<EOF\npytest\nEOFX\npytest",
        ],
    );
    check(Action::Test, &["python - <<X\nprint()\nX\npytest"]);
}

#[test]
fn comments_are_ignored() {
    check(
        Action::Read,
        &[
            "cat a.py  # then we could run; pytest",
            "cat a.py # it's fine; rm b.py",
            "ls;# rm b.py",
        ],
    );
    check(
        Action::Test,
        &[
            "# look first\npytest -k x",
            "echo a\\ #b; pytest",
            "cat a#b.py; pytest",
        ],
    );
    check(Action::Search, &["grep '# TODO; rm x' a.py && cat b.py"]);
    check(
        Action::Edit,
        &["python -c \"\n# comment\nimport pytest\" && rm a.py"],
    );
}

#[test]
fn broken_quoting_still_counts() {
    check(Action::Run, &["python -c \"unbalanced", "python \\"]);
    check(Action::Test, &["cat 'a; pytest"]);
}

fn script() -> impl Strategy<Value = String> {
    let word = prop::sample::select(vec![
        "cat", "grep", "sed", "-i", "rm", "python", "-m", "pytest", "timeout", "5", "A=b", "a.py",
        "<<EOF", "EOF", "'", "\"", "\\", "#", ";", "|", ">", "\n", "é", "\u{a0}", "`", "$(",
    ]);
    let glue = prop::sample::select(vec![" ", "", "\n"]);
    prop::collection::vec((word, glue), 0..16)
        .prop_map(|parts| parts.into_iter().flat_map(|(w, g)| [w, g]).collect())
}

proptest! {
    #[test]
    fn any_text_has_an_action(text in any::<String>(), script in script()) {
        prop_assert!(Action::ALL.contains(&shell_action(&text)));
        prop_assert!(Action::ALL.contains(&shell_action(&script)));
    }

    /// Text inside quotes is an argument, whatever it says.
    #[test]
    fn quoted_text_never_counts(text in "[^']*") {
        prop_assert_eq!(shell_action(&format!("cat '{text}'")), Action::Read);
    }

    #[test]
    fn here_document_bodies_never_count(body in "([a-z;|&>'\"# ]*\n)*") {
        let script = format!("cat <<'END_OF_IT'\n{body}\nEND_OF_IT\n");
        prop_assert_eq!(shell_action(&script), Action::Read);
    }
}
