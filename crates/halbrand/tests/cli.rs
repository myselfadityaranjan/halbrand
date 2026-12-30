//! How the program behaves around its commands: when it is stopped, when nobody reads what it
//! prints, and on different computers.
#![cfg(feature = "cli")]

use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use halbrand::demo;
use serde_json::Value;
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
    use std::os::unix::ffi::OsStrExt;
    use std::thread::sleep;
    use std::time::Duration;

    use super::*;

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
            while !folder.path().join(".study.hb.unfinished/study").exists() {
                sleep(Duration::from_millis(2));
            }
            let id = child.id().to_string();
            assert!(Command::new("kill")
                .args([signal, &id])
                .status()
                .unwrap()
                .success());
            let done = child.wait_with_output().unwrap();
            assert_eq!(done.status.code(), Some(130), "{signal}");
            assert_eq!(String::from_utf8_lossy(&done.stderr), "stopped\n");
            assert!(done.stdout.is_empty());
            assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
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
