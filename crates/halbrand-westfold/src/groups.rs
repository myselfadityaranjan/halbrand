//! Related trials, which must stay on one side of a split.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::error::{WestfoldError, WestfoldResult};
use crate::splits::{SplitRole, TrialSplitRow};
use crate::tables::{recorded, ContextFields, Trial};

/// The name of a trial's group: its task lineage, or the values of the `group_by` fields.
///
/// Without a recorded lineage, the block stands for the task.
pub fn group_of(
    trial_id: &str,
    block_id: &str,
    context: Option<&ContextFields>,
    group_by: &[String],
) -> WestfoldResult<String> {
    if group_by.is_empty() {
        let lineage = context.and_then(|c| c.get("task_lineage")?.as_deref());
        return Ok(lineage.unwrap_or(block_id).to_owned());
    }
    let value = |field: &'_ String| context.and_then(|c| recorded(c, field));
    let missing: Vec<&str> = group_by
        .iter()
        .filter(|field| value(field).is_none())
        .map(String::as_str)
        .collect();
    if !missing.is_empty() {
        return Err(WestfoldError::GroupNotRecorded {
            fields: missing.join(", "),
            trial_id: trial_id.to_owned(),
        });
    }
    let values: Vec<&str> = group_by.iter().filter_map(value).collect();
    Ok(match values[..] {
        [one] => one.to_owned(),
        // A plain separator could also occur inside a value and merge two groups.
        _ => json_list(&values),
    })
}

/// A list of texts exactly as Python's `json.dumps` writes it, because stored splits hold such
/// names.
fn json_list(values: &[&str]) -> String {
    let mut out = String::from("[");
    for (i, value) in values.iter().enumerate() {
        out.push_str(if i == 0 { "\"" } else { ", \"" });
        for c in value.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                '\u{8}' => out.push_str("\\b"),
                '\u{c}' => out.push_str("\\f"),
                ' '..='~' => out.push(c),
                _ => {
                    for unit in c.encode_utf16(&mut [0; 2]) {
                        let _ = write!(out, "\\u{unit:04x}");
                    }
                }
            }
        }
        out.push('"');
    }
    out.push(']');
    out
}

/// What a trial in each role is used for. A group may serve only one of these purposes.
fn stage(role: SplitRole) -> &'static str {
    match role {
        SplitRole::Fit | SplitRole::Selection | SplitRole::OutsiderDev => "development",
        SplitRole::Calibration | SplitRole::OutsiderCalibration => "calibration",
        SplitRole::Test | SplitRole::OutsiderTest => "test",
    }
}

/// Catches related trials on both sides of a split, whatever the split table calls them.
pub fn check_groups_are_not_split(
    trials: &[Trial],
    roles: &BTreeMap<&str, SplitRole>,
) -> WestfoldResult<()> {
    let mut known: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut stages: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for trial in trials {
        if let Some(role) = roles.get(trial.id) {
            let group = trial.group.as_str();
            stages.entry(group).or_default().insert(stage(*role));
            if trial.known() {
                known.entry(group).or_default().insert(role.as_str());
            }
        }
    }
    for (group, stages) in stages {
        let crossed = known.remove(group).filter(|k| k.len() > 1);
        let crossed = crossed.unwrap_or(stages);
        if crossed.len() > 1 {
            return Err(WestfoldError::SplitLeakage {
                group_id: group.to_owned(),
                partitions: Vec::from_iter(crossed).join(" and "),
            });
        }
    }
    Ok(())
}

/// Checks a split table on its own: one row per trial, and one role per group.
pub fn verify_disjoint_splits(rows: &[TrialSplitRow]) -> WestfoldResult<()> {
    let mut seen = BTreeSet::new();
    let mut group_roles: BTreeMap<&str, BTreeSet<SplitRole>> = BTreeMap::new();
    for row in rows {
        if !seen.insert(row.trial_id.as_str()) {
            return Err(WestfoldError::TwoSplits {
                trial_id: row.trial_id.clone(),
            });
        }
        if row.excluded_reason.is_none() {
            group_roles
                .entry(&row.group_id)
                .or_default()
                .insert(row.role);
        }
    }
    match group_roles.into_iter().find(|(_, roles)| roles.len() > 1) {
        None => Ok(()),
        Some((group, roles)) => Err(WestfoldError::SplitLeakage {
            group_id: group.to_owned(),
            partitions: Vec::from_iter(roles.into_iter().map(SplitRole::as_str)).join(" and "),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::json_list;

    #[test]
    fn lists_are_written_as_python_writes_them() {
        // Copied from Python: json.dumps(['a "b"', 'c\\d', 'é\n\t\x7f\x01', '😀, /'])
        let python = r#"["a \"b\"", "c\\d", "\u00e9\n\t\u007f\u0001", "\ud83d\ude00, /"]"#;
        assert_eq!(
            json_list(&["a \"b\"", "c\\d", "é\n\t\u{7f}\u{1}", "😀, /"]),
            python
        );
    }
}
