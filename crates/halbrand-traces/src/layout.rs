//! Where a file's path names the harness, the agent and the task.

use std::fmt;
use std::str::FromStr;

use crate::folder::ImportError;

/// How the runs in a folder are named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Layout {
    /// The path of each file names its run.
    Paths(Pattern),
    /// A jobs folder of Harbor, where the `result.json` of each trial names its run.
    Harbor,
}

impl Default for Layout {
    fn default() -> Self {
        Self::Paths(Pattern(vec![
            Part::Name(Name::Harness),
            Part::Text("/".into()),
            Part::Name(Name::Agent),
            Part::Text("/".into()),
            Part::Name(Name::Task),
            Part::Text(".json".into()),
        ]))
    }
}

/// A path with names in it, such as `{harness}/{agent}/{task}.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern(Vec<Part>);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Name(Name),
    /// `*`: any text within one folder or file name.
    Any,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Name {
    Harness,
    Agent,
    Task,
    Run,
    Version,
    Group,
}

impl Name {
    const ALL: [(&'static str, Self); 6] = [
        ("harness", Self::Harness),
        ("agent", Self::Agent),
        ("task", Self::Task),
        ("run", Self::Run),
        ("version", Self::Version),
        ("group", Self::Group),
    ];
    pub(crate) const REQUIRED: [Self; 3] = [Self::Harness, Self::Agent, Self::Task];

    pub(crate) fn text(self) -> &'static str {
        Self::ALL[self as usize].0
    }

    fn parse(text: &str) -> Option<Self> {
        // The word for a harness in the tables of a study.
        let text = if text == "runner" { "harness" } else { text };
        let found = Self::ALL.iter().find(|(name, _)| *name == text)?;
        Some(found.1)
    }
}

/// What a path says about its run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct Names<'a>([Option<&'a str>; Name::ALL.len()]);

impl<'a> Names<'a> {
    pub(crate) fn get(&self, name: Name) -> Option<&'a str> {
        self.0[name as usize]
    }
}

impl FromStr for Layout {
    type Err = ImportError;

    fn from_str(text: &str) -> Result<Self, ImportError> {
        if text == "harbor" {
            return Ok(Self::Harbor);
        }
        // Paths are read from inside the folder, so these say nothing.
        let mut rest = text;
        while let Some(inside) = rest.strip_prefix("./").or_else(|| rest.strip_prefix('/')) {
            rest = inside;
        }
        let mut parts = Vec::new();
        while let Some(at) = rest.find(['{', '*']) {
            if at > 0 {
                parts.push(Part::Text(rest[..at].to_owned()));
            }
            rest = &rest[at..];
            if let Some(after) = rest.strip_prefix('*') {
                if parts.last() != Some(&Part::Any) {
                    parts.push(Part::Any);
                }
                rest = after;
                continue;
            }
            let length = rest.find('}').map_or(rest.len(), |end| end + 1);
            let (named, after) = rest.split_at(length);
            let inside = named.strip_prefix('{').and_then(|n| n.strip_suffix('}'));
            let Some(name) = inside.and_then(Name::parse) else {
                return Err(ImportError::UnknownName {
                    named: named.to_owned(),
                });
            };
            parts.push(Part::Name(name));
            rest = after;
        }
        if !rest.is_empty() {
            parts.push(Part::Text(rest.to_owned()));
        }
        Ok(Self::Paths(Pattern(parts)))
    }
}

impl fmt::Display for Layout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Paths(pattern) => pattern.fmt(f),
            Self::Harbor => f.write_str("harbor"),
        }
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|part| match part {
            Part::Text(text) => f.write_str(text),
            Part::Name(name) => write!(f, "{{{}}}", name.text()),
            Part::Any => f.write_str("*"),
        })
    }
}

impl Pattern {
    /// The same layout for files with a longer ending, such as `.jsonl` instead of `.json`.
    pub(crate) fn with_open_end(&self) -> Self {
        let any = (self.0.last() != Some(&Part::Any)).then_some(Part::Any);
        Self(self.0.iter().cloned().chain(any).collect())
    }

    /// Reads the names in `path`, whose folders are separated by `/`. A name takes as much as it
    /// can.
    pub(crate) fn names<'a>(&self, path: &'a str) -> Option<Names<'a>> {
        self.names_that(path, &mut |_| true)
    }

    /// Whether the path can be read in another way too, with other names than these.
    pub(crate) fn is_ambiguous(&self, path: &str, names: &Names) -> bool {
        self.names_that(path, &mut |other| other != names).is_some()
    }

    fn names_that<'a>(
        &self,
        path: &'a str,
        fit: &mut dyn FnMut(&Names) -> bool,
    ) -> Option<Names<'a>> {
        let mut names = Names::default();
        matches(&self.0, path, &mut names, fit).then_some(names)
    }
}

/// Matches `path` from its start, until the names fit. A name stands for the same text every time.
fn matches<'a>(
    parts: &[Part],
    path: &'a str,
    names: &mut Names<'a>,
    fit: &mut dyn FnMut(&Names) -> bool,
) -> bool {
    let Some((part, rest)) = parts.split_first() else {
        return path.is_empty() && fit(names);
    };
    let known = match part {
        Part::Text(text) => Some(text.as_str()),
        Part::Name(name) => names.get(*name),
        Part::Any => None,
    };
    if let Some(known) = known {
        return path
            .strip_prefix(known)
            .is_some_and(|after| matches(rest, after, names, fit));
    }
    let shortest = usize::from(*part != Part::Any);
    let longest = path.find('/').unwrap_or(path.len());
    for end in (shortest..=longest).rev() {
        let Some((text, after)) = path.split_at_checked(end) else {
            continue; // In the middle of a character.
        };
        if let Part::Name(name) = part {
            names.0[*name as usize] = Some(text);
        }
        if matches(rest, after, names, fit) {
            return true;
        }
    }
    if let Part::Name(name) = part {
        names.0[*name as usize] = None;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(layout: &str, path: &str) -> Option<Vec<String>> {
        let Ok(Layout::Paths(pattern)) = layout.parse() else {
            panic!("{layout} is not a layout");
        };
        let names = pattern.names(path)?;
        let found = Name::ALL.iter().filter_map(|(_, name)| names.get(*name));
        Some(found.map(str::to_owned).collect())
    }

    #[test]
    fn the_default_is_a_folder_for_each_harness_and_agent() {
        assert_eq!(
            "{harness}/{agent}/{task}.json".parse(),
            Ok(Layout::default())
        );
        assert_eq!(
            "{runner}/{agent}/{task}.json".parse(),
            Ok(Layout::default())
        );
    }

    #[test]
    fn names_are_read_from_the_path() {
        let default = "{harness}/{agent}/{task}.json";
        let found = |names: &[&str]| Some(names.iter().map(|n| (*n).to_owned()).collect());
        assert_eq!(read(default, "h/a/t.v1.json"), found(&["h", "a", "t.v1"]));
        assert_eq!(read(default, "h/a/deep/t.json"), None);
        assert_eq!(read(default, "h/a/.json"), None);
        assert_eq!(read(default, "h/a/t.jsonl"), None);
        assert_eq!(read(default, "é/a/ü.json"), found(&["é", "a", "ü"]));

        let twice = "{agent}_on_{harness}/{task}/{task}.traj.json";
        assert_eq!(read(twice, "a_on_h/t/t.traj.json"), found(&["h", "a", "t"]));
        assert_eq!(read(twice, "a_on_h/t/u.traj.json"), None);
        assert_eq!(
            read(twice, "a_on_b_on_h/t/t.traj.json"),
            found(&["h", "a_on_b", "t"])
        );

        let all = "{harness}-{version}/{agent}/*/{group}__{task}/run*{run}.json";
        assert_eq!(
            read(all, "h-1.2/a/x/g__t/run-3.json"),
            found(&["h", "a", "t", "3", "1.2", "g"])
        );
    }

    #[test]
    fn a_layout_starts_inside_the_folder() {
        for start in ["./", "/", ".//./"] {
            let layout = format!("{start}{{harness}}/{{agent}}/{{task}}.json");
            assert_eq!(layout.parse(), Ok(Layout::default()), "{start}");
        }
        assert_ne!(
            "../{harness}/{agent}/{task}.json".parse(),
            Ok(Layout::default())
        );
    }

    #[test]
    fn a_path_is_ambiguous_if_its_names_could_be_others() {
        let is_ambiguous = |layout: &str, path: &str| {
            let Ok(Layout::Paths(pattern)) = layout.parse() else {
                panic!("{layout} is not a layout");
            };
            pattern.is_ambiguous(path, &pattern.names(path).unwrap())
        };
        for (layout, path, expected) in [
            (
                "{harness}/{agent}/{task}.json",
                "a-b/c-d/t.json.json",
                false,
            ),
            ("{harness}-{agent}/{task}.json", "mini-gpt/t.json", false),
            ("{harness}-{agent}/{task}.json", "mini-gpt-5/t.json", true),
            // The same folder has to hold the same agent.
            (
                "{harness}-{agent}/{agent}/{task}.json",
                "mini-gpt-5/gpt-5/t.json",
                false,
            ),
            (
                "{harness}/{agent}/run*{run}/{task}.json",
                "h/a/run-12/t.json",
                true,
            ),
            // Two ways to skip text name the same run.
            (
                "{harness}/{agent}/*-*/{task}.json",
                "h/a/x-y-z/t.json",
                false,
            ),
        ] {
            assert_eq!(is_ambiguous(layout, path), expected, "{layout} {path}");
        }
    }

    #[test]
    fn a_layout_that_cannot_work_says_why() {
        let problem = |layout: &str| layout.parse::<Layout>().unwrap_err().to_string();
        assert!(problem("{harness}/{agent}/{task}/{seed}.json").contains("uses {seed}"));
        assert!(problem("{harness}/{agent}/{task").contains("uses {task"));
    }
}
