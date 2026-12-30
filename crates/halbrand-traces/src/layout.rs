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
}

impl Name {
    const ALL: [(&'static str, Self); 5] = [
        ("harness", Self::Harness),
        ("agent", Self::Agent),
        ("task", Self::Task),
        ("run", Self::Run),
        ("version", Self::Version),
    ];
    const REQUIRED: [Self; 3] = [Self::Harness, Self::Agent, Self::Task];

    fn text(self) -> &'static str {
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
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
        let mut parts = Vec::new();
        let mut rest = text;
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
        let missing: Vec<String> = Name::REQUIRED
            .iter()
            .filter(|name| !parts.contains(&Part::Name(**name)))
            .map(|name| format!("{{{}}}", name.text()))
            .collect();
        if !missing.is_empty() {
            return Err(ImportError::MissingNames {
                missing: missing.join(" and "),
            });
        }
        Ok(Self::Paths(Pattern(parts)))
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
    /// Reads the names in `path`, whose folders are separated by `/`.
    pub(crate) fn names<'a>(&self, path: &'a str) -> Option<Names<'a>> {
        let mut names = Names::default();
        matches(&self.0, path, &mut names).then_some(names)
    }
}

/// Matches `path` from its start. A name takes as much as it can, and the same text every time.
fn matches<'a>(parts: &[Part], path: &'a str, names: &mut Names<'a>) -> bool {
    let Some((part, rest)) = parts.split_first() else {
        return path.is_empty();
    };
    let known = match part {
        Part::Text(text) => Some(text.as_str()),
        Part::Name(name) => names.get(*name),
        Part::Any => None,
    };
    if let Some(known) = known {
        return path
            .strip_prefix(known)
            .is_some_and(|after| matches(rest, after, names));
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
        if matches(rest, after, names) {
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

        let all = "{harness}-{version}/{agent}/*/{task}/run*{run}.json";
        assert_eq!(
            read(all, "h-1.2/a/x/t/run-3.json"),
            found(&["h", "a", "t", "3", "1.2"])
        );
    }

    #[test]
    fn a_layout_that_cannot_work_says_why() {
        let problem = |layout: &str| layout.parse::<Layout>().unwrap_err().to_string();
        assert!(problem("{agent}/{task}.json").contains("must say where {harness} is"));
        assert!(problem("{task}.json").contains("{harness} and {agent}"));
        assert!(problem("{harness}/{agent}/{task}/{seed}.json").contains("uses {seed}"));
        assert!(problem("{harness}/{agent}/{task").contains("uses {task"));
    }
}
