//! Which shared action a shell command counts as.

use std::time::{Duration, Instant};

use halbrand_traces::{read_script, shell_action, Action};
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
    check(Action::Edit, &["rm -f a.py", "git stash", "git add -A"]);
    check(
        Action::Run,
        &[
            "pip show numpy",
            "./manage.py check",
            "./build",
            "tool.sh",
            "perl x.pl",
            "pip3 install x",
        ],
    );
    check(
        Action::Other,
        &[
            "",
            "C-c",
            "cd /repo",
            "echo hi",
            "echo hi > /dev/stderr",
            "unknown",
            "FOO=1",
            "src/",
            "sudo -u",
        ],
    );
}

#[test]
fn a_program_of_the_project_can_have_the_name_of_another_one() {
    check(
        Action::Run,
        &[
            "./test",
            "cd build && ./test",
            "./build/test --verbose",
            "build/bin/date",
            "/repo/build/test",
            "../echo a",
            "./split a",
            "./cat a",
            "../cat a",
        ],
    );
    check(Action::Read, &["/bin/cat a", "/opt/env/bin/jq . a"]);
    check(Action::Search, &["/opt/env/bin/rg x"]);
    check(Action::Other, &["/bin/echo a", "/usr/bin/printf a"]);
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
            "python -m nose2",
            "$(which python) -m pytest",
            "`command -v python3` -m pytest",
            "\"$(which python)\" -m pytest",
            "python -m django test app",
            "python -m manage test app",
            "python setup.py test",
            "python -m tests.runtests admin",
            "python -m cProfile -m pytest",
            "python -m cProfile -o a.prof -s time tests/runtests.py",
            "python -m pdb -c continue -m pytest a.py",
            "python -m trace --count -C out -m unittest",
            "$PYTHON -m pytest",
            "${PYTHON} -m pytest",
            "\"${PYTHON:-/usr/bin/python3}\" -m pytest",
            "${PY:-python3} -m pytest",
            "X+=1 pytest",
            "cd /repo && PYTHONPATH=. timeout 60 python tests/runtests.py admin",
            "bin/test sympy/core",
            "python manage.py test app",
            "./manage.py test",
            "coverage run -m pytest",
            "coverage run --source app --omit x -m pytest",
            "coverage run --omit x tests/runtests.py",
            "bash bin/test core",
            "doas -u me pytest",
            "sudo --user me --group us pytest",
            "sudo --user=me pytest",
        ],
    );
    check(
        Action::Run,
        &[
            "python -m django check",
            "python -c 'import pytest' test",
            "python manage.py migrate",
            "python -m",
            "python -m cProfile a.py -m pytest",
            "python -m app.main test",
            "$PYTHON a.py",
            "coverage run a.py -m pytest",
            "coverage report -m pytest",
            "coverage run",
        ],
    );
}

#[test]
fn test_runners_of_other_languages_are_known() {
    check(
        Action::Test,
        &[
            "cargo test --workspace",
            "cargo +nightly nextest run",
            "go test ./...",
            "npm test",
            "npm --prefix web run test:unit -- --watch",
            "yarn test",
            "yarn jest src",
            "yarn workspace app test",
            "pnpm --filter app test",
            "bun test",
            "deno test",
            "deno task test",
            "npm run -s test",
            "npm -w app test",
            "pnpm -w test",
            "pnpm -F app test",
            "yarn workspace app run test",
            "yarn workspaces run test",
            "yarn workspaces foreach -A run test",
            "ng test --watch=false",
            "react-scripts test",
            "npx cypress run",
            "pytest-3 -q",
            "/usr/bin/pytest-3.11 a.py",
            "py.test-3",
            "nosetests-3.4 a",
            "$(which pytest) -q",
            "R CMD check pkg_1.0.tar.gz",
            "R -q -e 'devtools::test()'",
            "Rscript -e 'testthat::test_dir(\"tests\")'",
            "Rscript tests/testthat.R",
            "julia --project=. -e 'using Pkg; Pkg.test()'",
            "julia --eval='import Pkg; Pkg.test(\"A\")'",
            "julia --project test/runtests.jl",
            "ruby -Itest test/a_test.rb",
            "ruby -I lib:test test/unit/test_a.rb -n b",
            "ruby spec/a_spec.rb",
            "perl t/a.t",
            "perl -Ilib -w t/a.t",
            "perl -MCarp -I lib t/a.t",
            "nx run-many -t test",
            "nx run-many --targets=lint,test",
            "nx affected --target test",
            "turbo run build test",
            "pnpm turbo test",
            "yarn nx test app",
            "poe test",
            "clojure -M:dev:test",
            "clj -X:test",
            "npx jest",
            "npx -y vitest run",
            "node_modules/.bin/mocha",
            "make -j4 test",
            "make -j test",
            "make -j check",
            "make -j 4 test",
            "make -C build check",
            "make runtests",
            "ctest --output-on-failure",
            "ninja -C build test",
            "mvn -q -Dtest=A test",
            "./mvnw verify",
            "./gradlew :app:testDebugUnitTest",
            "gradle clean check",
            "./gradlew test -x lint",
            "./gradlew -x lint check",
            "sbt 'testOnly a.B'",
            "bundle exec rspec spec/a_spec.rb",
            "bundle exec rake spec",
            "bin/rails test",
            "vendor/bin/phpunit",
            "composer run test",
            "dotnet test",
            "swift test",
            "mix test",
            "prove -l t",
            "bazel test //...",
            "zig build && zig test a.zig",
            "zig build -Doptimize=Debug test",
            "node --test tests/",
            "node --require ts-node/register --test",
            "node node_modules/jest/bin/jest.js src",
            "php artisan test",
            "php -d memory_limit=-1 vendor/bin/phpunit",
            "ruby -I lib bin/rails test",
            "cmake --build build --target test",
            "cmake --build build -j 4 -t check",
            "cmake --build build --target app test -- -k",
        ],
    );
    check(
        Action::Run,
        &[
            "cargo build",
            "cargo run test",
            "go run test",
            "dotnet run test",
            "go build ./...",
            "./gradlew build -x test",
            "gradle assemble --exclude-task test",
            "cypress open",
            "nx run-many -t build",
            "nx run-many -t check",
            "nx run-many --projects test -t build",
            "yarn workspace",
            "make -C",
            "npm install",
            "npm run build",
            "make",
            "make -C tests all",
            "mvn test-compile",
            "g++ a.cc",
            "rustc a.rs",
            "java -jar a.jar",
            "ruby a.rb",
            "cmake -B build",
            "apt-get install -y jq",
            "docker build .",
            "R CMD build .",
            "R CMD INSTALL check",
            "Rscript -e 'print(1)' 'devtools::test()'",
            "Rscript a.R",
            "julia a.jl",
            "ruby test/a.rb",
            // Agents also give such names to their own trials.
            "ruby test_a.rb",
            "ruby -e 'p ARGV' test/a_test.rb",
            "perl -ne 'print' t/a.t",
            "perl a.pl t/a.t",
            "node a.js --test",
            "node test",
            "deno task build",
            "clojure -M:run test",
            "php a.php test",
            "php -r 'test();' ",
            "cmake --build build --target install",
            "cmake -S test -B build",
        ],
    );
}

/// The names that a project gives its own targets and scripts.
#[test]
fn a_target_is_judged_by_the_words_in_its_name() {
    for name in [
        "test",
        "tests",
        "TEST",
        "test3",
        "test:unit",
        "test_api",
        "unit-test",
        "unit-tests-fast",
        "unittest",
        "doctest",
        "testOnly",
        "testDebugUnitTest",
        "integrationTest",
        ":app:test",
        "runtests",
        "build-and-test",
    ] {
        check(
            Action::Test,
            &[&format!("make {name}"), &format!("npm run {name}")],
        );
    }
    for name in [
        "test-deps",
        "tests-clean",
        "test-data",
        "test-compile",
        "test-server",
        "typecheck:tests",
        "test:types",
        "generate-tests",
        "update-test-snapshots",
        "download-test-data",
        "list-tests",
        "testClasses",
        "build-tests",
        "compileTestJava",
        "processTestResources",
        "install-test-deps",
        "testbed",
        "testdata",
        "testimonials",
        "latest",
        "contest",
        "tests/all",
        "test.o",
        "test=1",
    ] {
        check(
            Action::Run,
            &[&format!("make {name}"), &format!("npm run {name}")],
        );
    }
    check(Action::Run, &["python manage.py testserver a.json"]);
}

#[test]
fn project_tools_are_looked_through() {
    check(
        Action::Test,
        &[
            "uv run pytest -q",
            "uv run --with hypothesis -- pytest",
            "uv run -m pytest",
            "uv run python -m unittest",
            "uv run poe test",
            "poetry run pytest",
            "pipenv run python manage.py test",
            "hatch run test",
            "hatch run test:unit",
            "hatch test",
            "conda run -n testbed pytest a.py",
            "conda run --no-capture-output -p /env python -m pytest",
            "cd web && pnpm exec vitest",
        ],
    );
    check(Action::Read, &["poetry run cat a.py"]);
    check(
        Action::Run,
        &[
            "uv run a.py",
            "uv run test_script.py",
            "uv pip install pytest",
            "poetry run my-tool",
            "conda install pytest",
            "npx tsc",
            "uv",
        ],
    );
}

#[test]
fn inline_python_that_writes_a_file_is_an_edit() {
    let program = "from pathlib import Path\np = Path('a.py')\ns = p.read_text()\n";
    check(
        Action::Edit,
        &[
            &format!("python - <<'PY'\n{program}p.write_text(s.replace('a', 'b'))\nPY"),
            &format!("cat <<'PY' | python3\n{program}p.write_bytes(b'')\nPY"),
            "python -c \"open('a.py', 'w').write('x')\"",
            "python -c \"open(os.path.join('a', 'b'), mode='a')\"",
            "python -c \"open(mode='w', file='a.py')\"",
            "ipython -c \"open('a', 'w')\"",
            "python3 -Bc 'with open(\"a.py\", encoding=\"utf-8\", mode=\"r+\") as f: pass'",
            "python -c \"import io; io.open(p, 'wb')\"",
            "python -c \"Path('a').open('w')\"",
            "python -c \"import shutil; shutil.copy('a', 'b')\"",
            "python -c \"import os, shutil as sh; sh.copy('a', 'b')\"",
            "python -c $'import os\\nos.rename(\\'a\\', \\'b\\')'",
        ],
    );
    check(
        Action::Run,
        &[
            &format!("python - <<'PY'\n{program}print(s)\nPY"),
            "python -c \"open('w')\"",
            "python -c \"open('a.py', 'r')\"",
            "python -c \"print(open('a.py').read(), 'w')\"",
            "python -c \"io.open('w')\"",
            "python -c \"f([open('a')], 'w')\"",
            "python -c \"print('x.write_text(1)')  # x.write_text(2)\"",
            "python -c \"os.remove('a')\"",
            "python a.py <<'PY'\nopen('a', 'w')\nPY",
        ],
    );
}

#[test]
fn inline_python_that_runs_tests_is_a_test() {
    check(
        Action::Test,
        &[
            "python -c \"import sympy; sympy.test('sympy/core')\"",
            "python -c 'import pytest; pytest.main([\"-q\"])'",
            "python -c \"import sympy as sp; sp.test('sympy/core')\"",
            "python - <<'PY'\nimport unittest\nunittest.main(argv=['x'])\nPY",
            "python -c \"TestRunner().run_tests(['app']); open('a', 'w')\"",
            "python -m coverage run -m pytest",
            "python -c \"from sympy import test; test('core')\"",
            "python -c 'from pytest import main as run; run()'",
            "python - <<'PY'\nfrom unittest import (\n  TestCase,\n  main,\n)\nmain()\nPY",
            "python -c 'import os\nfrom sympy.testing.runtests import a, test\ntest()'",
        ],
    );
    check(
        Action::Run,
        &[
            "python -c 'def run_tests(): pass'",
            "python -c 'a.test()'",
            "python -c 'import shop as sympy; sympy.test()'",
            "python -c 'from sympy import test'",
            "python -c 'from sympy import test as check; test()'",
            "python -c 'from shop import test, main; test(); main()'",
            "python -c 'from sympy import x\ntest(1)'",
            "python -c 'from sympy import x\na, test = x()\ntest()'",
            "python -c 'from sympy import test\ndef test(): pass'",
            "python -c 'from sympy import x; (test, main); test()'",
            "python -c 'import sympy, test; test()'",
            "python -c 'def test(): pass\ntest()'",
            "python -c '\"\"\"\npytest.main()\n\"\"\"'",
        ],
    );
}

#[test]
fn options_of_python_are_not_its_script() {
    check(
        Action::Test,
        &[
            "python -W error tests/runtests.py admin",
            "python -Werror -X dev -m pytest",
            "python -um pytest",
        ],
    );
    check(
        Action::Run,
        &["python -W error a.py", "python - pytest", "python -c"],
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
            "sed -Ei 's/a+/b/' a.py",
            "sed -Ei.bak 's/a+/b/' a.py",
            "sed -rEi 's/a/b/' a.py",
            "sed -nEi '/x/p' a.py",
            "sed -si 's/a/b/' a.py b.py",
            "ls | xargs sed -Ei 's/a/b/'",
            "perl -pi -e s/a/b/ a.py",
            "ruby -i -pe s a.rb",
            "awk -i inplace x a",
            "echo hi > note.txt",
            "cat a >> b",
            "sed -n 1,9p a > b",
            "grep x a >| b",
            "grep x a &> b",
            "grep x a >& b",
            "git show HEAD:a.py 1>a.py",
            "for f in a; do cat $f; done > b",
            "> a.py",
        ],
    );
    check(
        Action::Read,
        &[
            "sed -n '1,5p' a.py",
            "sed s/i/x/ a.py",
            "sed -es/i/x/ a.py",
            "sed -fscript.sed a.py",
            "cat a > /dev/null",
            "cat a 2>err.txt",
            "cat a >&2",
            "cat a 2>&1",
            "cat < a",
            "cat a 2>&-",
            "cat a >&-",
            "cat <> a",
        ],
    );
    check(
        Action::Search,
        &["grep x a 2>err.log", "[[ a > b ]] && grep x a"],
    );
    check(
        Action::Run,
        &[
            "python reproduce.py 2>/dev/null | grep Error",
            "python a.py > log.txt",
            "perl -Ilib a.pl",
            "perl -MFile::Find -e 1",
            "ruby -rnokogiri a.rb",
            "ruby -Ilib a.rb",
        ],
    );
}

#[test]
fn a_search_that_changes_what_it_finds_is_an_edit() {
    check(
        Action::Edit,
        &[
            "find . -name '*.pyc' -delete",
            "find . -name '*.orig' -exec rm -f {} +",
            "find . -name '*.py' -exec sed -i s/a/b/ {} \\;",
            "find . -name '*.py' -exec sh -c 'mv \"$1\" x' _ {} \\; -print",
            "find . -fprint list.txt",
        ],
    );
    check(
        Action::Search,
        &[
            "find . -name '*.py' -exec grep -l x {} \\;",
            "find . \\( -name a -o -name b \\) -exec cat {} +",
        ],
    );
    check(Action::Test, &["find tests -name '*.py' -exec pytest {} +"]);
}

#[test]
fn git_is_judged_by_its_command_and_not_by_its_options() {
    check(
        Action::Read,
        &[
            "git -C /repo diff",
            "git --no-pager log -3",
            "git -c core.pager=cat show",
            "git --version",
            "git",
            "git stash list",
            "git config --get user.name",
            "git config user.name",
            "git config --global --list",
            "git config --get-all remote.origin.fetch main",
            "git config --file a.cfg user.name",
            "git config get user.name",
            "git apply --check a.patch",
            "git apply --numstat a.patch",
            "git apply --stat a.patch",
            "git apply --summary a.patch",
        ],
    );
    check(
        Action::Edit,
        &[
            "git -C /repo checkout a.py",
            "git stash pop",
            "git config user.name x",
            "git config --global user.name x",
            "git config --unset user.name",
            "git config set user.name x",
            "git apply a.patch",
        ],
    );
    check(Action::Search, &["git -C /repo grep x"]);
    for verb in [
        "blame",
        "branch",
        "cat-file",
        "check-attr",
        "check-ignore",
        "cherry",
        "count-objects",
        "describe",
        "diff",
        "diff-files",
        "diff-index",
        "diff-tree",
        "for-each-ref",
        "fsck",
        "help",
        "log",
        "ls-files",
        "ls-remote",
        "ls-tree",
        "merge-base",
        "name-rev",
        "range-diff",
        "reflog",
        "remote",
        "rev-list",
        "rev-parse",
        "shortlog",
        "show",
        "show-ref",
        "status",
        "tag",
        "var",
        "version",
        "whatchanged",
    ] {
        check(Action::Read, &[&format!("git {verb} HEAD")]);
    }
}

#[test]
fn wrappers_and_settings_are_looked_through() {
    check(
        Action::Search,
        &[
            "cd /repo && find . -name '*.py' | xargs grep -l 'x; rm y'",
            "ls | xargs -I {} grep x {}",
            "ls | xargs --max-args 1 --max-procs 4 grep x",
            "nice --adjustment 5 grep x a",
            "env -u HOME LANG=C grep x a",
        ],
    );
    check(
        Action::Test,
        &[
            "sudo -E env A=1 timeout -k 5 60s nohup pytest",
            "sudo -u me pytest",
            "env - PATH=/bin pytest",
            "if ! pytest; then",
            "time -p pytest",
            "time (pytest)",
            "time { pytest; }",
            "coproc pytest",
            "exec pytest",
        ],
    );
    check(
        Action::Read,
        &["command -v pytest", "command -V pip", "env"],
    );
}

/// The last of several letters behind one `-` can take the next word.
#[test]
fn short_options_can_be_written_together() {
    check(
        Action::Test,
        &[
            "sudo -Eu me pytest",
            "sudo -nEu me pytest",
            "timeout -vk 5 60 pytest",
        ],
    );
    check(
        Action::Search,
        &[
            "ls | xargs -0I {} grep x {}",
            "ls | xargs -0n1 grep x",
            "nice -n5 grep x a",
        ],
    );
}

#[test]
fn commands_in_containers_and_on_other_machines_are_read() {
    check(
        Action::Test,
        &[
            "docker exec box pytest -q",
            "docker exec -it -w /app -e A=1 --user me box pytest",
            "docker exec -itu root box bash -lc 'cd /app && pytest'",
            "docker -H tcp://x:1 exec box pytest",
            "docker --context x container exec box pytest",
            "docker exec -i box bash <<'EOF'\ncd a\npytest\nEOF",
            "echo a | docker exec -i box sh -c 'pytest'",
            "docker run --rm -v \"$PWD:/app\" -w /app python:3.12 pytest",
            "docker run --rm --entrypoint bash img -c 'pytest -q'",
            "docker run --entrypoint=pytest img -q",
            "docker compose -f a.yml exec -T web pytest",
            "docker compose run --rm web python manage.py test",
            "docker-compose exec web npm test",
            "docker compose --ansi never --progress plain exec web pytest -q",
            "docker compose --parallel 4 run --env-from-file a.env web pytest -q",
            "docker run --cpu-quota 5 --dns-search x --health-retries 3 --mac-address a img pytest",
            "sudo podman exec box pytest",
            "kubectl exec -it pod -n space -c main -- pytest",
            "kubectl -n space exec pod -- sh -c 'pytest'",
            "kubectl exec pod pytest",
            "singularity exec --bind /a img.sif pytest",
            "chroot /mnt pytest",
            "nsenter -t 1 -m -u -- pytest",
            "ssh me@host 'cd app && pytest'",
            "ssh -i key -o A=b -p 22 host pytest -q",
            "ssh host -p 22 pytest",
            "ssh host <<'EOF'\ncd a\npytest\nEOF",
            "ssh host 'bash -s' <<'EOF'\npytest\nEOF",
            "sshpass -p x ssh host pytest",
            "ssh host \"docker exec box bash -lc 'pytest'\"",
            "vagrant ssh -c 'cd /vagrant && pytest'",
            "su -c 'pytest -q' me",
            "su - me -c 'pytest -q'",
            "su -lc pytest me",
            "su -c'pytest -q' me",
            "su me -lc'pytest -q'",
            "su -s/bin/bash -cpytest me",
            "su -scsh -c pytest me",
            "vagrant ssh -c'cd /vagrant && pytest'",
            "su me -s /bin/bash --command='pytest -q'",
            "su --command 'pytest' me",
            "su me <<'EOF'\npytest\nEOF",
            "runuser -u me -- pytest",
            "runuser me -c pytest",
            "gosu me pytest",
        ],
    );
    check(
        Action::Read,
        &[
            "docker exec box cat a.py",
            "docker run --rm img cat a.py",
            "ssh host cat a.py",
            "su -c 'cat a.py' me",
            "docker exec -i box cat <<'EOF'\nrm a; pytest\nEOF",
        ],
    );
    check(
        Action::Edit,
        &[
            "ssh host 'cat > a.py' < a.py",
            "docker exec box sed -i s/a/b/ x",
        ],
    );
    check(Action::Other, &["docker exec box true", "ssh host 'cd a'"]);
    // Only an image starts a program by itself, which can take options.
    check(Action::Other, &["docker exec box --version"]);
    // Nothing says what runs there, or the container itself is what was asked for.
    check(
        Action::Run,
        &[
            "docker exec -it box",
            "docker run -d --name box img",
            "docker run -d img sleep infinity",
            "docker run img --version",
            "docker compose run web",
            "docker compose up -d",
            "docker ps",
            "kubectl get pods",
            "kubectl exec pod",
            "ssh host",
            "ssh -N -L 1:a:2 host",
            "su - me",
            "vagrant ssh",
        ],
    );
}

#[test]
fn commands_typed_into_a_terminal_are_read() {
    check(
        Action::Test,
        &[
            "tmux send-keys -t main 'pytest -q' Enter",
            "tmux send-keys -t main:0.1 'cd /app && pytest' C-m",
            "tmux -L sock send -t main pytest Space -q Enter",
            "tmux send-keys -t main py test Enter",
            "tmux send-keys -t main 'cat a.py' Enter 'pytest' Enter",
            "tmux send-keys -t main C-c Enter 'pytest' Enter",
            "tmux send-keys -t main -l 'pytest'",
            "tmux new-session -d -s main 'pytest -q'",
            "tmux new-session -d -s main -x 200 bash -c 'cd /app && pytest'",
            "tmux new -d -s main \\; send-keys 'pytest' Enter",
            "tmux split-window -h -t main 'pytest'",
            "tmux new -d cat a.py \\; neww pytest -k 'a; b'",
            "tmux new -d pytest -q \\; send-keys 'cat a.py' Enter",
            "screen -dmS main bash -c 'pytest'",
            "screen -S main -X stuff 'pytest\\n'",
            "screen -S main -p 0 -X stuff $'cat a\\npytest\\n'",
            "screen -S main -X stuff 'cat a^Mpytest^M'",
            "script -qc 'pytest -q' /dev/null",
            "script -q /dev/null pytest",
        ],
    );
    check(
        Action::Search,
        &["tmux send-keys -t main 'grep -rn \"x; pytest\" .' Enter"],
    );
    check(
        Action::Read,
        &[
            "tmux capture-pane -p -t main",
            "tmux ls",
            "tmux -L a list-sessions",
        ],
    );
    check(
        Action::Other,
        &["tmux send-keys -t main C-c", "tmux send-keys -t main Enter"],
    );
    check(
        Action::Run,
        &[
            "tmux new-session -d -s main",
            "tmux kill-session -t main",
            "screen -S main -X quit",
            "screen -r main",
        ],
    );
}

#[test]
fn programs_that_repeat_or_watch_others_are_looked_through() {
    check(
        Action::Test,
        &[
            "parallel -j 4 pytest ::: a.py b.py",
            "parallel 'cd {} && pytest' ::: a b",
            "parallel ::: 'cat a' pytest",
            "watch -n 1 'pytest -q'",
            "strace -f -e trace=file -o out pytest",
            "valgrind --leak-check=full ctest",
            "flock -w 5 lock pytest",
            "flock lock -c 'pytest -q'",
            "taskset 0x3 pytest",
            "systemd-run --user pytest",
            "nix-shell -p a b --run 'pytest -q'",
        ],
    );
    check(
        Action::Read,
        &[
            "watch cat a.py",
            "strace cat a.py",
            "parallel cat {} ::: a b",
        ],
    );
    check(
        Action::Run,
        &[
            "flock lock python -c '1'",
            "valgrind ./a",
            "parallel < jobs",
            "strace -p 1",
        ],
    );
    check(Action::Other, &["flock -n 9"]);
}

/// A program in another place is named as unknown, like one that starts here.
#[test]
fn unknown_programs_in_other_places_are_named() {
    for script in [
        "docker exec box frob a",
        "docker run --rm img frob a",
        "kubectl exec pod -- frob",
        "ssh host 'cd a; frob'",
        "su -c 'frob a' me",
        "tmux send-keys -t main 'frob a' Enter",
        "tmux new-session -d frob 'a b'",
        "screen -dmS main frob",
        "parallel frob ::: a b",
        "timeout 5 docker exec box sudo frob",
    ] {
        let read = read_script(script);
        assert_eq!(read.unknown, ["frob".to_owned()].into(), "{script}");
        assert_eq!(read.action, Action::Other, "{script}");
    }
}

#[test]
fn scripts_inside_scripts_are_read() {
    check(
        Action::Test,
        &[
            "bash -lc 'pytest -q'",
            "bash -o pipefail -c 'pytest | tail'",
            "bash -O extglob -c pytest",
            "bash --rcfile a --init-file b -c pytest",
            "bash -c \"py\\\ntest\"",
            "sh -c \"cd a && bash -c 'pytest'\"",
            "eval \"pytest -q\"",
            "bash -c 'cd a; bash -s' <<'EOF'\nls\nEOF\npytest",
            "bash -c 'python -' <<'EOF'\nimport pytest\npytest.main()\nEOF",
            "bash <<'EOF'\ncd a\npytest\nEOF",
            "(cd a && pytest)",
            "out=$(pytest 2>&1); echo \"$out\"",
            "echo \"$(pytest \"a b\")\"",
            "echo `pytest`",
            "diff <(pytest a) <(pytest b)",
        ],
    );
    check(
        Action::Search,
        &[
            "(grep -r x .)",
            "{ grep -r x .; }",
            "line=$(grep -n x a.py | cut -d: -f1)",
            "f() { grep x a; }; f",
        ],
    );
    check(
        Action::Read,
        &[
            "bash -c 'cat a.py'",
            "eval eval eval eval cat a.py",
            "eval $'cat\\ta'",
        ],
    );
    check(
        Action::Run,
        &[
            "bash a.sh",
            "bash",
            "sh -x a.sh c",
            "grep -v x <<'EOF' | bash\npytest\nEOF",
            "cat a <<'EOF' | bash\npytest\nEOF",
        ],
    );
}

#[test]
fn shell_grammar_is_not_taken_for_commands() {
    check(
        Action::Read,
        &[
            "case $1 in\n  pytest|rm) cat a;;\n  (grep) ls ;;\nesac",
            "case $1 in a) ls;& rm) cat a;;& pytest) ls;; esac",
            "a=(pytest rm); cat a",
            "echo $((rm + 1)); cat a",
            "echo \"$((rm > 1))\"; cat a",
            "echo ${a:-rm; pytest}; cat a",
            "[[ $a =~ (rm|pytest) ]] && cat a",
            "[[ $a == b\n&& $c ]] && cat a",
            "if [[ $a = rm; pytest ]]; then cat a; fi",
            "pytest() { cat a; }",
            "cat a \\\npytest",
            "cat a \\\r\npytest",
        ],
    );
    check(
        Action::Test,
        &[
            "cd /repo && \\\npytest -q",
            "cd /repo && \\\r\npytest -q",
            "\"/usr/bin/py\\\ntest\" -q",
            "case $1 in a) ls;; esac; pytest",
        ],
    );
}

#[test]
fn a_comparison_ends_where_its_brackets_do() {
    check(
        Action::Test,
        &[
            "if [[ -f a ]]; then pytest; fi",
            "if [[ -f a ]]\nthen\npytest\nfi",
            "while [[ -f a ]]; do pytest; done",
            "while [[ $a < b ]]\ndo pytest; done",
            "for f in *; do [[ -f $f ]]; pytest $f; done",
            "for f in *; do [[ $f == *.py ]]||continue; pytest $f; done",
            "[[ -f a ]]\npytest",
            "[[ -f a ]]&&pytest",
            "[[ -f a ]]&pytest",
            "([[ -f a ]]); pytest",
            "a=$([[ -f a ]] && echo b); pytest",
            "if [[ (-f a || -f b)]]; then pytest; fi",
            "if [[ $a == *\"b\"* ]]; then pytest; fi",
            "if [[ $a =~ ^[[:space:]]*(b|c)$ ]]; then pytest; fi",
            "if [[ ${a[0]} == ']]' ]]; then pytest; fi",
        ],
    );
    let guarded = "if [[ ! -d a ]]; then echo none; fi\ncd a\nsed -i s/a/b/ b.py";
    check(Action::Edit, &[guarded]);
}

#[test]
fn doubled_parentheses_hold_a_calculation_or_commands() {
    check(
        Action::Search,
        &[
            "echo \"$(for ((i=0; i<3; i++)); do ls; done\ngrep x a\n)\"",
            "for((i = (1 + 2); i < 9; i++)); do grep x a; done",
            "((rm > 1)) && grep x a",
            "((rm > a_rather_long_name + another_rather_long_name)) && grep x a",
            "case $1 in a) ls;; esac; cat a | grep x",
            "((ls\n)\ngrep x a\n)",
            "echo $((ls); grep x a)",
        ],
    );
}

#[test]
fn functions_are_read_however_they_are_written() {
    for script in [
        "f() { pytest; }; f",
        "f () { pytest; }; f",
        "function f { pytest; }\nf",
        "function f() { pytest; }\nf",
        "function f ( ) {\npytest\n}\nf",
        "function f\n{\npytest\n}\nf",
    ] {
        let read = read_script(script);
        assert_eq!(read.action, Action::Test, "{script}");
        assert!(read.unknown.is_empty(), "{script}: {:?}", read.unknown);
    }
}

#[test]
fn here_documents_are_data() {
    check(
        Action::Edit,
        &[
            "cat > a.py <<'EOF'\nimport pytest\ngrep it's\nEOF",
            "cat <<'EOF' > a.py\nx\nEOF\npython a.py",
            "applypatch <<'PATCH'\n*** Begin\nPATCH",
            "cat <<-\"END\" > a\npytest\n\tEND\nls",
            "cat <<\\EOF > a\npytest\nEOF",
        ],
    );
    check(
        Action::Run,
        &[
            "python - <<'PY'\nprint('pytest')\nPY",
            "python <<EOF\npytest\nEOFX\npytest",
        ],
    );
    check(
        Action::Test,
        &[
            "python - <<X\nprint()\nX\npytest",
            "cat <<A <<B\nA\nB\npytest",
            "cat <<'EOF'\r\nx\r\nEOF\r\npytest\r\n",
            "git commit -m \"$(cat <<'EOF'\nit's \"x\"\nEOF\n)\" && pytest",
        ],
    );
    check(
        Action::Read,
        &[
            "cat <<< pytest",
            "cat <<EOF\npytest\n EOF\npytest",
            "cat <<-E > /dev/null\n  E\npytest\n\tE\nls",
        ],
    );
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
    check(
        Action::Test,
        &[
            "cat 'a; pytest",
            "echo \"it`s\"; pytest",
            "cat \"$(echo 'a); pytest",
        ],
    );
    // What stands before the broken part is still read as written.
    check(Action::Read, &["cat 'a; pytest' \"b"]);
}

#[test]
fn unknown_programs_are_named() {
    let unknown = |script: &str| Vec::from_iter(read_script(script).unknown);
    assert_eq!(unknown("cd a && frobnicate -x | sort"), ["frobnicate"]);
    assert_eq!(unknown("b; a; b"), ["a", "b"]);
    assert_eq!(unknown("C-c; M-x; C-frob"), ["C-frob"]);
    assert_eq!(unknown("bash -c 'x1'; find . -exec x2 {} +"), ["x1", "x2"]);
    let known =
        "echo a; cat b; [ -f a ] && ./c; poetry run d; f() { ls; }; f; A=1; for i in 1; do :; done";
    assert_eq!(unknown(known), [""; 0]);
    assert_eq!(read_script("frobnicate").action, Action::Other);
}

/// Time must grow with the length of a script and not with its square.
#[test]
fn long_scripts_are_read_quickly() {
    let scripts = |n: usize| {
        [
            format!("cat <<EOF\n{}", "\n".repeat(n)),
            format!("cat <<EOF\n{}", " \n".repeat(n)),
            "cat <<A\n".repeat(n),
            "(".repeat(n),
            "$(".repeat(n),
            "\"$(".repeat(n),
            "`'".repeat(n),
            "$'\\'".repeat(n),
            "[[ ( ".repeat(n),
            "[[ a ]]; ".repeat(n),
            "((".repeat(n),
            "function f() ".repeat(n),
            "! ".repeat(n),
            "eval ".repeat(n),
            "sudo ".repeat(n),
            "find -exec ".repeat(n),
            "docker exec a ".repeat(n),
            "docker run --entrypoint docker a ".repeat(n),
            "kubectl exec ".repeat(n),
            "ssh a ".repeat(n),
            "su -c ".repeat(n),
            "tmux send-keys ".repeat(n),
            "tmux new ".repeat(n),
            format!("tmux send-keys a{}", " ';' new b".repeat(n)),
            "screen -X stuff ".repeat(n),
            "parallel ".repeat(n),
            "parallel ::: ".repeat(n),
            "npm ".repeat(n),
            "npm run ".repeat(n),
            "go ".repeat(n),
            "nx ".repeat(n),
            "make ".repeat(n),
            "node npm ".repeat(n),
            "npx ".repeat(n),
            "python ".repeat(n),
            format!("python {}", "-m pdb ".repeat(n)),
            format!("python {}", "-m coverage run ".repeat(n)),
            "coverage run -m ".repeat(n),
            "${".repeat(n),
            "a() ".repeat(n),
            format!("python -c \"{}\"", "open(".repeat(n)),
            format!("python -c '{}'", "\"\"\" ".repeat(n)),
        ]
    };
    let time = |script: &str| {
        let start = Instant::now();
        let _ = shell_action(script);
        start.elapsed()
    };
    for (short, long) in scripts(12_500).iter().zip(&scripts(100_000)) {
        // Eight times the length takes 64 times as long if it is the square. Another program can
        // slow down one of the two, so one good try is enough.
        let fair = (0..5).any(|_| {
            let took = time(long);
            took < Duration::from_secs(1) || took < 24 * time(short)
        });
        let shown: String = long.chars().take(20).collect();
        assert!(fair, "{shown:?} takes too long");
    }
}

/// Scripts made of commands whose action is known, joined and nested in every way.
fn known_script() -> impl Strategy<Value = (String, Option<Action>)> {
    let command = prop::sample::select(vec![
        ("cd a", None),
        ("cat a.py", Some(Action::Read)),
        ("grep -n \"x; y\" a.py", Some(Action::Search)),
        ("python a.py 2>&1", Some(Action::Run)),
        ("sed -i s/a/b/ a.py", Some(Action::Edit)),
        ("cat a > b", Some(Action::Edit)),
        ("cat <<EOF\nrm a; pytest \"\nEOF\n", Some(Action::Read)),
        ("A=1 pytest -q", Some(Action::Test)),
    ]);
    let command = command.prop_map(|(text, action)| (text.to_owned(), action));
    command.prop_recursive(4, 24, 3, |inner| {
        let joint = prop::sample::select(vec!["\n", "\n\n# rm a\n"]);
        let around = prop::sample::select(vec![
            ("(", "\n)"),
            ("time (", "\n)"),
            ("{ ", "\n}"),
            ("if ", "\nthen\n:\nfi"),
            ("if [[ -f a && ( $b < rm || $c ) ]]; then ", "\nfi"),
            ("[[ $a =~ ^(rm|b)$ ]]\n", "\n"),
            ("[[ -f a ]]&&{ ", "\n}"),
            ("echo $(", "\n)"),
            ("echo \"$(", "\n)\""),
            ("while [[ -f a ]]\ndo ", "\ndone"),
            ("for ((i=0; i<3; i++)); do ", "\ndone"),
            ("f() {\n", "\n}"),
            ("function f {\n", "\n}"),
        ]);
        prop_oneof![
            (inner.clone(), joint, inner.clone())
                .prop_map(|((a, x), j, (b, y))| (format!("{a}{j}{b}"), strongest(x, y))),
            (around, inner).prop_map(|((l, r), (a, x))| (format!("{l}{a}{r}"), x)),
        ]
    })
}

fn strongest(a: Option<Action>, b: Option<Action>) -> Option<Action> {
    let order = [
        Some(Action::Test),
        Some(Action::Edit),
        Some(Action::Run),
        Some(Action::Search),
        Some(Action::Read),
    ];
    order.into_iter().find(|x| *x == a || *x == b).flatten()
}

fn script() -> impl Strategy<Value = String> {
    let word = prop::sample::select(vec![
        "cat",
        "grep",
        "sed",
        "-i",
        "rm",
        "python",
        "-m",
        "pytest",
        "timeout",
        "5",
        "A=b",
        "a.py",
        "<<EOF",
        "EOF",
        "'",
        "\"",
        "\\",
        "#",
        ";",
        "|",
        ">",
        "\n",
        "é",
        "\u{a0}",
        "`",
        "$(",
        "$((",
        ")",
        "(",
        "${",
        "}",
        "$'",
        "[[",
        "]]",
        "case",
        "in",
        "esac",
        "&",
        "2>",
        "<",
        "=(",
        "-c",
        "bash",
        "eval",
        "find",
        "-exec",
        "uv",
        "run",
        "coverage",
        "git",
        "make",
        "docker",
        "exec",
        "--entrypoint",
        "kubectl",
        "--",
        "ssh",
        "su",
        "tmux",
        "send-keys",
        "new",
        "Enter",
        "screen",
        "-X",
        "stuff",
        "parallel",
        ":::",
        "script",
        "flock",
        "watch",
        "perl",
        "ruby",
        "Rscript",
        "-e",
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

    #[test]
    fn nested_scripts_count_like_their_strongest_command((script, action) in known_script()) {
        let expected = action.unwrap_or(Action::Other);
        prop_assert_eq!(shell_action(&script), expected, "{}", script);
        if !script.contains('\'') {
            for start in [
                "bash -c",
                "docker exec -i box bash -lc",
                "docker compose exec web sh -c",
                "ssh -p 22 host",
                "su me -c",
                "tmux new -d -s main",
                "tmux send-keys -t main",
                "screen -dmS main sh -c",
                "sudo -Eu me script -qc",
                "nohup kubectl exec pod -- bash -c",
            ] {
                let quoted = format!("{start} '{script}'");
                prop_assert_eq!(shell_action(&quoted), expected, "{}", quoted);
                prop_assert!(read_script(&quoted).unknown.is_empty(), "{}", quoted);
            }
        }
        prop_assert!(read_script(&script).unknown.is_empty());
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
