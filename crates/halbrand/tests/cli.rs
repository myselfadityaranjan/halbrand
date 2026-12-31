//! How the program behaves around its commands: when it is stopped, when nobody reads what it
//! prints, and on different computers.
#![cfg(feature = "cli")]

use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use halbrand::{demo, Study};
use halbrand_math::Rng;
use serde_json::{json, Value};
use tempfile::tempdir;

fn halbrand(folder: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_halbrand"));
    command.current_dir(folder);
    command
}

fn run(folder: &Path, args: &[&str]) -> Output {
    halbrand(folder).args(args).output().unwrap()
}

fn json(folder: &Path, args: &[&str]) -> Value {
    serde_json::from_slice(&run(folder, args).stdout).unwrap()
}

#[test]
fn a_report_depends_neither_on_the_cores_nor_on_the_settings_of_the_terminal() {
    let folder = tempdir().unwrap();
    demo::write_traces(1, &folder.path().join("traces")).unwrap();
    let with = |cores: &str, language: &str, zone: &str, columns: &str| {
        let mut command = halbrand(folder.path());
        command.args(["check", "traces", "--agents", "twin-a,twin-b"]);
        command
            .env("RAYON_NUM_THREADS", cores)
            .env("LC_ALL", language);
        command
            .env("TZ", zone)
            .env("COLUMNS", columns)
            .output()
            .unwrap()
    };
    let one = with("1", "C", "UTC", "40");
    assert_eq!(one.status.code(), Some(3));
    assert_eq!(one, with("5", "de_DE.UTF-8", "Asia/Tokyo", "200"));
}

#[test]
fn a_demo_tells_the_same_as_a_report_of_its_study() {
    let folder = tempdir().unwrap();
    let mut demo = json(folder.path(), &["demo", "--json"]);
    let report = json(folder.path(), &["report", "demo.hb", "--json"]);
    assert_eq!(
        report,
        json(folder.path(), &["report", "demo.hb", "--format", "json"])
    );
    demo["command"] = "report".into();
    assert_eq!(demo, report);
}

#[test]
fn a_demo_shows_what_a_check_of_its_study_prints() {
    let folder = tempdir().unwrap();
    let demo = String::from_utf8(run(folder.path(), &["demo"]).stdout).unwrap();
    let check = String::from_utf8(run(folder.path(), &["check", "demo.hb"]).stdout).unwrap();
    let rest = demo.strip_prefix(&check).expect(&demo);
    assert!(rest.starts_with("\nThese agents are made up."), "{rest}");
}

#[test]
fn nothing_is_written_when_traces_are_checked() {
    let folder = tempdir().unwrap();
    demo::write_traces(1, &folder.path().join("traces")).unwrap();
    let done = run(
        folder.path(),
        &["check", "traces", "--agents", "twin-a,twin-b"],
    );
    assert_eq!(done.status.code(), Some(3));
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
}

#[test]
fn a_demo_that_cannot_be_made_leaves_no_folders_behind() {
    let folder = tempdir().unwrap();
    let args = "demo --preset companion --seed 3 --out new/sub/study.hb";
    let done = run(folder.path(), &args.split(' ').collect::<Vec<_>>());
    assert_eq!(done.status.code(), Some(2), "{done:?}");
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
}

/// Traces of 5 agents in 4 harnesses, all with long names. Some harnesses change what most of the
/// agents do.
fn many_long_names(folder: &Path) {
    let mut rng = Rng::new(1, 0);
    for harness in 0..4 {
        let name = format!("harness-{harness}-of-the-evaluation-team");
        fs::create_dir_all(folder.join(&name)).unwrap();
        for agent in 0..5 {
            let agent_name = format!("agent-{agent}-with-a-long-model-name-{agent}");
            let mut lines = String::new();
            for task in 0..24 {
                let mut line = |more: Value| {
                    let mut line = json!({
                        "harness": name, "agent": agent_name, "task": format!("task-{task}"),
                    });
                    let more = more.as_object().unwrap().clone();
                    line.as_object_mut().unwrap().extend(more);
                    lines += &format!("{line}\n");
                };
                for _ in 0..8 {
                    let usual = (agent * (harness % 2)) % 4;
                    let action = if rng.chance(0.5) { usual } else { rng.below(4) };
                    let action = ["read", "search", "edit", "test"][action];
                    line(json!({ "action": action }));
                }
                let solved = rng.below(8) < 2 + agent;
                line(json!({ "status": "completed", "solved": solved }));
            }
            fs::write(
                folder.join(&name).join(format!("{agent_name}.jsonl")),
                lines,
            )
            .unwrap();
        }
    }
    fs::write(folder.join("notes.txt"), "").unwrap();
}

#[test]
fn a_text_about_many_long_names_fits_on_one_screen_too() {
    let folder = tempdir().unwrap();
    many_long_names(&folder.path().join("traces"));
    for (command, code) in [
        ("check traces", 3),
        ("import traces --out study.hb", 0),
        ("check study.hb --harnesses HARNESSES", 3),
        ("plan study.hb", 0),
    ] {
        let harnesses = [0, 1].map(|n| format!("harness-{n}-of-the-evaluation-team"));
        let command = command.replace("HARNESSES", &harnesses.join(","));
        let done = run(folder.path(), &command.split(' ').collect::<Vec<_>>());
        let said = String::from_utf8(done.stdout).unwrap();
        assert_eq!(done.status.code(), Some(code), "{command}: {said}");
        let widest = said.lines().map(|line| line.chars().count()).max();
        assert!(widest.unwrap() <= 100, "{said}");
        // An import lists every agent in every harness.
        if !command.starts_with("import") {
            assert!(said.lines().count() <= 40, "{said}");
        }
    }
}

/// Names come from traces and from whoever types them. In the log of a build, a line of its own
/// could be read as a command.
#[test]
fn a_name_cannot_add_a_line_to_an_error() {
    let folder = tempdir().unwrap();
    let tools =
        "{\"harness\": \"a\\nb\", \"agent\": \"c\", \"task\": \"t\", \"tool\": \"x\\ny\"}\n";
    fs::write(folder.path().join("tools.jsonl"), tools).unwrap();
    fs::write(folder.path().join("traces.jsonl"), "").unwrap();
    demo::write_traces(1, &folder.path().join("traces")).unwrap();
    let name = "x\n::error::y";
    for args in [
        &["check", name][..],
        &["check", "traces", "--agents", name],
        &["check", "traces", "--harnesses", name],
        &["check", "traces", "--tools", name],
        &["check", "traces", "--layout", "{x\n::error::y}"],
        &["import", name, "--out", "x.hb"],
        &["import", "traces", "--out", "x.hb", "--outsider", name],
        &["diff", name, "traces"],
        &["diff", "traces", "traces", "--agents", "careful", name],
        &["diff", "traces", "traces", "--margin", name],
        &["new", name],
        &["plan", name],
        &["audit", name],
        &["fit", name],
        &["test", name],
        &["report", name],
        &["compare", name, name],
        &["withdraw", name, name, "--reason", name],
        &[name],
    ] {
        let done = run(folder.path(), args);
        let said = String::from_utf8(done.stderr).unwrap();
        assert_eq!(done.status.code(), Some(2), "{args:?}: {said}");
        assert!(said.starts_with("error: "), "{args:?}: {said}");
        assert_eq!(said.matches('\n').count(), 1, "{args:?}: {said}");
    }
    // These lines are for a file, and a name takes one of them.
    let done = run(folder.path(), &["check", "tools.jsonl"]);
    let said = String::from_utf8(done.stderr).unwrap();
    let expected = "\n\n[\"a\\u000Ab\"]\n\"x\\u000Ay\" = \"?\"  # 1 call in 1 run\n\n";
    assert!(said.contains(expected), "{said}");
}

#[test]
fn a_run_can_be_withdrawn_from_a_damaged_study() {
    let folder = tempdir().unwrap();
    assert!(run(folder.path(), &["demo"]).status.success());
    let study = Study::open(folder.path().join("demo.hb"));
    let id = &study.bundle().tables().unwrap().assignments[0].trial_id;
    let withdraw = ["withdraw", "demo.hb", id, "--reason", "asked"];

    for (file, more) in [
        ("labels.parquet", ""),
        (
            "assignments.parquet",
            "It may not know every run of a participant without that. Repair the study and",
        ),
    ] {
        let table = study.bundle().root().join(file);
        let whole = fs::read(&table).unwrap();
        fs::write(&table, "no table").unwrap();
        let done = run(folder.path(), &withdraw);
        let said = String::from_utf8(done.stdout).unwrap();
        let said = said.replace('\n', " ");
        assert_eq!(done.status.code(), Some(0), "{said}");
        assert!(said.contains(&format!("could not read {file}.")), "{said}");
        assert!(said.contains(more), "{said}");
        assert_eq!(said.contains("Repair"), !more.is_empty(), "{said}");

        let done = run(folder.path(), &[&withdraw[..], &["--delete"]].concat());
        let said = String::from_utf8(done.stderr).unwrap();
        assert_eq!(done.status.code(), Some(2), "{said}");
        let expected = format!("{id} is withdrawn, but not all of its data could be deleted: ");
        assert!(said.contains(&expected), "{said}");
        assert!(said.contains(file), "{said}");
        fs::write(&table, whole).unwrap();
    }
}

#[test]
fn a_withdrawal_tells_the_runs_of_a_person_from_the_files() {
    let folder = tempdir().unwrap();
    let study = demo::archive(1).unwrap();
    study.write(folder.path().join("s.hb")).unwrap();
    let withdraw = |who| {
        let done = run(
            folder.path(),
            &["withdraw", "s.hb", who, "--reason", "asked"],
        );
        let said = String::from_utf8(done.stdout).unwrap();
        said.replace('\n', " ")
    };
    let said = withdraw("gh-subject-01");
    let expected = "Withdrew gh-subject-01. No step uses it or its 24 runs from now on. Its data";
    assert!(said.starts_with(expected), "{said}");

    run(folder.path(), &["plan", "s.hb"]);
    let said = withdraw("gh-subject-02");
    let expected = "Withdrew gh-subject-02. No step uses it or its 24 runs from now on. 1 file \
                    (report/plan.json) made from it can no longer be used.";
    assert!(said.starts_with(expected), "{said}");
}

#[test]
fn a_reader_may_stop_early() {
    let folder = tempdir().unwrap();
    demo::write_traces(1, &folder.path().join("traces")).unwrap();
    for (args, code) in [
        (&["--help"][..], 0),
        (
            &["check", "traces", "--agents", "twin-a,twin-b", "--json"],
            3,
        ),
    ] {
        let mut command = halbrand(folder.path());
        let command = command
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        drop(child.stdout.take());
        let done = child.wait_with_output().unwrap();
        assert_eq!(done.status.code(), Some(code));
        assert_eq!(String::from_utf8_lossy(&done.stderr), "");
    }
}

#[cfg(unix)]
mod unix {
    use std::ffi::OsStr;
    use std::fs::OpenOptions;
    use std::io::{ErrorKind, Write as _};
    use std::os::fd::OwnedFd;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc;
    use std::thread::{self, sleep};
    use std::time::{Duration, Instant};

    use super::*;

    /// How long to wait for a command that does what it should.
    const PATIENCE: Duration = Duration::from_secs(60);

    #[test]
    fn a_signal_stops_a_command_and_leaves_nothing_behind() {
        for signal in ["-INT", "-TERM"] {
            let folder = tempdir().unwrap();
            let mut command = halbrand(folder.path());
            command.args(["demo", "--preset", "nine-agents", "--out", "study.hb"]);
            let child = command
                .stderr(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let start = Instant::now();
            while !folder.path().join(".study.hb.unfinished/study").exists() {
                assert!(start.elapsed() < PATIENCE, "no study was begun");
                sleep(Duration::from_millis(2));
            }
            send(signal, child.id());
            let done = child.wait_with_output().unwrap();
            assert_eq!(done.status.code(), Some(130), "{signal}");
            assert_eq!(String::from_utf8_lossy(&done.stderr), "stopped\n");
            assert!(done.stdout.is_empty());
            assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
        }
    }

    fn send(signal: &str, id: u32) {
        let mut kill = Command::new("kill");
        assert!(kill
            .args([signal, &id.to_string()])
            .status()
            .unwrap()
            .success());
    }

    #[test]
    fn a_second_signal_ends_a_command_at_once() {
        for [first, second] in [["-INT", "-INT"], ["-TERM", "-TERM"], ["-INT", "-TERM"]] {
            let folder = tempdir().unwrap();
            fs::create_dir(folder.path().join("traces")).unwrap();
            let pipe = folder.path().join("tools.toml");
            let mut make = Command::new("mkfifo");
            assert!(make.arg(&pipe).status().unwrap().success());
            let mut command = halbrand(folder.path());
            command.args(["check", "traces", "--tools", "tools.toml"]);
            let mut child = command
                .stderr(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            // This waits until the command reads the file. It then waits for the end of it, which
            // never comes.
            let (opened, wait) = mpsc::channel();
            thread::spawn(move || opened.send(OpenOptions::new().write(true).open(pipe)));
            let open = wait.recv_timeout(PATIENCE);
            let open = open.expect("the command did not read the file").unwrap();
            send(first, child.id());
            sleep(Duration::from_millis(200));
            assert_eq!(child.try_wait().unwrap(), None);
            send(second, child.id());
            let start = Instant::now();
            while child.try_wait().unwrap().is_none() {
                assert!(start.elapsed() < PATIENCE, "{first} {second}");
                sleep(Duration::from_millis(20));
                // Two equal ones can arrive as one.
                if first == second {
                    send(second, child.id());
                }
            }
            let done = child.wait_with_output().unwrap();
            assert_eq!(done.status.code(), Some(130), "{first} {second}");
            assert!(done.stdout.is_empty() && done.stderr.is_empty(), "{done:?}");
            drop(open);
        }
    }

    #[test]
    fn an_output_that_takes_no_more_is_an_error() {
        let folder = tempdir().unwrap();
        demo::write_traces(1, &folder.path().join("traces")).unwrap();
        // Nobody reads the other end, and it does not wait for someone who does.
        let (mut full, _reader) = UnixStream::pair().unwrap();
        full.set_nonblocking(true).unwrap();
        let refused = loop {
            if let Err(error) = full.write(&[0; 4096]) {
                break error;
            }
        };
        assert_eq!(refused.kind(), ErrorKind::WouldBlock);
        for args in [
            &["--version"][..],
            &["check", "traces", "--agents", "twin-a,twin-b"],
        ] {
            let full = OwnedFd::from(full.try_clone().unwrap());
            let mut command = halbrand(folder.path());
            let child = command.args(args).stdout(full).stderr(Stdio::piped());
            let done = child.spawn().unwrap().wait_with_output().unwrap();
            assert_eq!(done.status.code(), Some(2), "{args:?}");
            let expected = format!("error: the output cannot be written: {refused}\n");
            assert_eq!(String::from_utf8(done.stderr).unwrap(), expected);
        }
    }

    #[test]
    fn a_path_that_is_not_text_gives_a_clear_error() {
        let folder = tempdir().unwrap();
        let path = OsStr::from_bytes(b"caf\xe9");
        let done = halbrand(folder.path())
            .arg("check")
            .arg(path)
            .output()
            .unwrap();
        assert_eq!(done.status.code(), Some(2));
        let said = String::from_utf8(done.stderr).unwrap();
        assert_eq!(said, "error: there is no folder caf\u{fffd}\n");
    }

    #[test]
    fn a_study_that_cannot_be_changed_names_no_file_that_is_not_there() {
        use std::os::unix::fs::PermissionsExt;

        let folder = tempdir().unwrap();
        run(folder.path(), &["demo"]);
        let study = folder.path().join("demo.hb");
        let allow = |mode| fs::set_permissions(&study, fs::Permissions::from_mode(mode)).unwrap();
        allow(0o555);
        let done = run(folder.path(), &["audit", "demo.hb"]);
        allow(0o755);
        let said = String::from_utf8(done.stdout).unwrap();
        assert_eq!(done.status.code(), Some(0), "{said}");
        assert!(said.contains("This report was not stored"), "{said}");
        assert!(!said.contains("Full report"), "{said}");
    }

    // Other systems refuse such names.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_path_that_is_not_text_can_hold_a_study() {
        let folder = tempdir().unwrap();
        let [traces, study] = [&b"caf\xe9"[..], b"caf\xe9.hb"].map(OsStr::from_bytes);
        demo::write_traces(1, &folder.path().join(traces)).unwrap();
        let mut import = halbrand(folder.path());
        let done = import
            .arg("import")
            .arg(traces)
            .arg("--out")
            .arg(study)
            .output()
            .unwrap();
        assert_eq!(done.status.code(), Some(0), "{done:?}");
        let done = halbrand(folder.path())
            .arg("report")
            .arg(study)
            .output()
            .unwrap();
        assert_eq!(done.status.code(), Some(0), "{done:?}");
    }
}
