//! `docs/settings.md` must list every key of `study.toml`, with its default and what it may hold.

use std::collections::BTreeMap;

use halbrand::{NewStudy, Study};
use halbrand_anor::parse_study_toml;
use halbrand_gil::{ExtractOptions, ViewKind};
use serde_json::Value;
use tempfile::tempdir;

const PAGE: &str = include_str!("../../../docs/settings.md");
/// The sections of the file. The settings above them have none.
const SECTIONS: [&str; 6] = ["", "extract", "audit", "gate", "privacy", "continuity"];

/// The smallest `study.toml` that can have this section, with these lines in it.
fn study_toml(section: &str, lines: &[(&str, &str)]) -> String {
    let (recipe, claim) = match section {
        "continuity" => ("'enrolled_continuity'", "'enrolled_continuity'"),
        _ => ("'agent'", "'model_family'"),
    };
    let mut settings = BTreeMap::from([
        ("version", "1"),
        ("recipe", recipe),
        ("claim", claim),
        ("candidates", "['a', 'b']"),
        ("views", "['order_v1']"),
        ("cutoffs_ms", "[5]"),
        ("primary", "'order_v1@5'"),
    ]);
    let as_line = |(key, value): (&str, &str)| format!("{key} = {value}\n");
    let below = match section {
        "" => {
            settings.extend(lines.iter().copied());
            String::new()
        }
        _ => format!("[{section}]\n") + &lines.iter().copied().map(as_line).collect::<String>(),
    };
    // An empty value stands for a setting that is not there.
    settings.retain(|_, value| !value.is_empty());
    settings.into_iter().map(as_line).collect::<String>() + &below
}

struct Row {
    setting: &'static str,
    kind: &'static str,
    default: &'static str,
    allowed: &'static str,
}

/// The table about a section.
fn table(section: &str) -> Vec<Row> {
    let start = match section {
        "" => "\n## The study\n".to_owned(),
        "continuity" => "a section `[continuity]`".to_owned(),
        _ => format!("\n## `[{section}]`"),
    };
    let lines = PAGE.split_once(&start).expect(&start).1.lines();
    let lines = lines
        .skip_while(|line| !line.starts_with('|'))
        .take_while(|line| line.starts_with('|'));
    let rows = lines.skip(2).map(|line| {
        let cells: Vec<&str> = line.trim_matches('|').split(" | ").map(str::trim).collect();
        let [setting, kind, default, allowed, meaning] = cells[..] else {
            panic!("this row needs five cells: {line}");
        };
        assert!(!meaning.is_empty(), "{line}");
        let setting = setting.trim_matches('`');
        Row {
            setting,
            kind,
            default,
            allowed,
        }
    });
    rows.collect()
}

#[test]
fn every_setting_is_listed() {
    for section in SECTIONS {
        // The error about an unknown setting lists the known ones.
        let error = parse_study_toml(&study_toml(section, &[("unknown", "1")])).unwrap_err();
        let error = error.to_string();
        let known = error.split_once("expected ").expect(&error).1;
        let mut known: Vec<&str> = known.split('`').skip(1).step_by(2).collect();
        if section.is_empty() {
            let (tables, keys) = known.into_iter().partition(|key| SECTIONS.contains(key));
            known = keys;
            let mut expected = SECTIONS[1..].to_vec();
            expected.sort_by_key(|name| tables.iter().position(|table| table == name));
            assert_eq!(tables, expected);
        }
        let listed: Vec<&str> = table(section).iter().map(|row| row.setting).collect();
        assert_eq!(listed, known, "[{section}]");
    }
}

#[test]
fn every_default_is_the_one_of_the_code() {
    for section in SECTIONS {
        let study = parse_study_toml(&study_toml(section, &[])).unwrap();
        let defaults = match section {
            "" => serde_json::to_value(&study).unwrap(),
            "extract" => serde_json::to_value(ExtractOptions::from(&study.extract)).unwrap(),
            _ => serde_json::to_value(&study).unwrap()[section].clone(),
        };
        for row in table(section) {
            let without = study_toml(section, &[(row.setting, "")]);
            let needed = section.is_empty() && {
                // Of the two kinds of cutoffs, a study needs one, and either can be left out.
                let steps = study_toml("", &[("cutoffs_steps", "[5]"), (row.setting, "")]);
                let texts = [&without, &steps];
                texts.iter().all(|text| parse_study_toml(text).is_err())
            };
            let place = format!("[{section}] {}", row.setting);
            assert_eq!(row.default == "required", needed, "{place}");
            if needed {
                continue;
            }
            let default = match row.setting {
                "cutoffs_ms" => Value::Array(Vec::new()),
                setting => defaults[setting].clone(),
            };
            assert_eq!(
                row.default.trim_matches('`'),
                default.to_string(),
                "{place}"
            );
            let kind = match &default {
                Value::Bool(_) => "true or false",
                Value::Number(n) if n.is_f64() => "number",
                Value::Number(_) => "whole number",
                Value::String(_) => "text",
                Value::Array(_) if row.setting.starts_with("cutoffs") => "list of whole numbers",
                _ => "list of texts",
            };
            assert_eq!(row.kind, kind, "{place}");
        }
    }
}

/// What a setting may hold in the words of the page, values that it takes, and values that it
/// does not take.
type Allowed = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);

const MODES: &str =
    "at least 1 of `mouse_keyboard`, `touch`, `pen`, `assisted`, `programmatic` and `unknown`";
const EVERY_MODE: &str =
    "['mouse_keyboard', 'touch', 'pen', 'assisted', 'programmatic', 'unknown']";

#[rustfmt::skip]
const ALLOWED: &[Allowed] = &[
    ("", "version", "`1`", &["1"], &["0", "2", "'1'"]),
    ("", "recipe", "`agent`", &["'agent'"], &["'enrolled_continuity'", "'other'"]),
    ("", "claim", "`model_family` or `model_release`", &["'model_family'", "'model_release'"],
        &["'operator_mode'", "'runner'", "'enrolled_continuity'", "'other'"]),
    ("", "candidates", "at least 2 names", &["['a', 'b']", "['b', 'c', 'Any name']"],
        &["[]", "['a']", "['a', 'a']", "['a', '']", "[1, 2]"]),
    ("", "vary", "names of context fields", &["[]", "['runner']"], &["['']", "['x', 'x']"]),
    ("", "group_by", "names of context fields", &["[]", "['runner']"], &["['']", "['x', 'x']"]),
    ("", "views", "at least 1 of the [views](features.md)", &["['order_v1', 'counts_v1']"],
        &["[]", "['order_v1', 'other']", "['order_v1', 'order_v1']"]),
    ("", "cutoffs_ms", "above 0", &["[5]", "[1, 5]"], &["[]", "[0, 5]", "[5, 5]", "[5.5]"]),
    ("", "cutoffs_steps", "above 0", &[], &["[5]"]),
    ("", "primary", "a view, `@` and a cutoff", &["'order_v1@5'"],
        &["'order_v1'", "'counts_v1@5'", "'order_v1@6'", "'order_v1@x'"]),
    ("", "outside_candidate_test", "`true` or `false`", &["true", "false"], &["1"]),
    ("", "seed", "0 to 9223372036854775807", &["0", "9223372036854775807"],
        &["-1", "9223372036854775808"]),
    ("extract", "vocabulary", "at least 1 name", &["['a']"], &["[]", "['a', 'a']", "['a b']", "['a/b']"]),
    ("extract", "bit_target_kind", "a name", &["'a'"], &["''", "'a b'"]),
    ("extract", "min_timing_pairs", "at least 1", &["1", "1000"], &["0"]),
    ("extract", "min_path_actions", "at least 1", &["1", "1000"], &["0"]),
    ("extract", "scroll_burst_pause_ms", "at least 0", &["0", "1000"], &["-1"]),
    ("extract", "allowed_typing_modes", MODES, &["['touch']", EVERY_MODE], &["[]", "['x']"]),
    ("extract", "allowed_pointer_modes", MODES, &["['touch']", EVERY_MODE], &["[]", "['x']"]),
    ("audit", "min_complete_blocks", "at least 1", &["1", "1000"], &["0"]),
    ("audit", "max_known_errors", "at least 0", &["0", "1000"], &["-1"]),
    ("audit", "max_outside_names", "at least 0", &["0", "1000"], &["-1"]),
    ("audit", "solver_width_cap", "0 to 20", &["0", "20"], &["-1", "21"]),
    ("audit", "solver_work_limit", "at least 0", &["0", "1000"], &["-1"]),
    ("audit", "solver_time_limit_s", "at least 0", &["0", "1000"], &["-1"]),
    ("gate", "max_outsider_naming_rate", "0 to 1", &["0.0", "1.0"], &["-0.1", "1.1", "nan"]),
    ("privacy", "retention_days", "at least 0", &["0", "1000"], &["-1"]),
    ("privacy", "allow_network_features", "`false`", &["false"], &["true"]),
    ("privacy", "forbid_raw_content", "`true`", &["true"], &["false"]),
    ("continuity", "min_samples", "at least 1", &["1", "1000"], &["0"]),
    ("continuity", "min_feature_overlap", "at least 1", &["1", "1000"], &["0"]),
    ("continuity", "dev_false_match_limit", "0 to 1", &["0.0", "1.0"], &["-0.1", "1.1"]),
];

#[test]
fn a_study_takes_the_values_that_are_allowed_and_no_others() {
    let folder = tempdir().unwrap();
    let mut studies = 0;
    let mut takes = |section: &str, text: &str| {
        if section == "continuity" {
            return parse_study_toml(text).is_ok();
        }
        studies += 1;
        let path = folder.path().join(format!("{studies}.hb"));
        Study::create(path, text, NewStudy::default()).is_ok()
    };
    let rows = SECTIONS.into_iter().flat_map(|section| {
        let rows = table(section).into_iter();
        rows.map(move |row| (section, row.setting, row.allowed))
    });
    let tried = ALLOWED
        .iter()
        .map(|(section, setting, words, ..)| (*section, *setting, *words));
    assert_eq!(rows.collect::<Vec<_>>(), tried.collect::<Vec<_>>());
    for (section, setting, _, good, bad) in ALLOWED {
        for (values, right) in [(good, true), (bad, false)] {
            for value in *values {
                let text = study_toml(section, &[(setting, value)]);
                assert_eq!(
                    takes(section, &text),
                    right,
                    "[{section}] {setting} = {value}"
                );
            }
        }
    }
    // A study has one kind of cutoffs, and in steps it cannot measure time.
    let in_steps = |view: &str, cutoffs: &str| {
        let (views, primary) = (format!("['{view}']"), format!("'{view}@5'"));
        let steps = [
            ("cutoffs_ms", ""),
            ("cutoffs_steps", cutoffs),
            ("views", &*views),
            ("primary", &*primary),
        ];
        study_toml("", &steps)
    };
    for cutoffs in ["[]", "[0, 5]", "[5, 5]"] {
        assert!(!takes("", &in_steps("order_v1", cutoffs)), "{cutoffs}");
    }
    for view in ViewKind::ALL {
        let name = view.canonical_name();
        let refused = PAGE.contains(&format!("`{name}`")) && view.measures_time();
        assert_eq!(takes("", &in_steps(name, "[5, 10]")), !refused, "{name}");
    }
}
