//! Related trials, which must stay on one side of a split.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::error::{WestfoldError, WestfoldResult};
use crate::splits::{SplitRole, TrialSplitRow};
use crate::tables::{recorded, Context, ContextFields, Trial};

/// Names the group of each (trial, block): its task lineage, or the values of the `group_by`
/// fields.
///
/// A trial without a recorded lineage has the one of its block. If the block has none either, the
/// block stands for the task.
pub fn name_groups(
    trials: &[(&str, &str)],
    context: &Context,
    group_by: &[String],
) -> WestfoldResult<Vec<String>> {
    if !group_by.is_empty() {
        let named = trials.iter();
        return named
            .map(|(trial, _)| group_by_fields(trial, context.get(*trial), group_by))
            .collect();
    }
    let lineage = |trial: &str| context.get(trial)?.get("task_lineage")?.as_deref();
    let recorded: BTreeSet<(&str, &str)> = trials
        .iter()
        .filter_map(|(trial, block)| Some((*block, lineage(trial)?)))
        .collect();
    let of_block: BTreeMap<&str, &str> = recorded.into_iter().collect();
    let name = |(trial, block): &(&str, &str)| {
        let known = lineage(trial).or_else(|| of_block.get(block).copied());
        Ok(known.unwrap_or(block).to_owned())
    };
    trials.iter().map(name).collect()
}

fn group_by_fields(
    trial_id: &str,
    context: Option<&ContextFields>,
    group_by: &[String],
) -> WestfoldResult<String> {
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

/// A trial and its role, by the group that they belong to.
type FirstOfGroup<'a> = BTreeMap<&'a str, (&'a str, SplitRole)>;

/// Refuses a trial that `clashes` with the first one of its group.
fn check_with_first<'a>(
    first: &mut FirstOfGroup<'a>,
    group: &'a str,
    trial: (&'a str, SplitRole),
    clashes: impl Fn(SplitRole, SplitRole) -> bool,
) -> WestfoldResult<()> {
    let first = *first.entry(group).or_insert(trial);
    if clashes(first.1, trial.1) {
        return Err(WestfoldError::SplitLeakage {
            trials: [first, trial].map(|(id, _)| id.to_owned()),
            roles: [first, trial].map(|(_, role)| role),
        });
    }
    Ok(())
}

/// Catches related trials on both sides of a split, whatever the split table calls them.
pub fn check_groups_are_not_split(
    trials: &[Trial],
    roles: &BTreeMap<&str, SplitRole>,
) -> WestfoldResult<()> {
    let (mut known, mut all) = (BTreeMap::new(), BTreeMap::new());
    for trial in trials {
        let Some(&role) = roles.get(trial.id) else {
            continue;
        };
        let placed = (trial.id, role);
        if trial.known() {
            check_with_first(&mut known, &trial.group, placed, |a, b| a != b)?;
        }
        check_with_first(&mut all, &trial.group, placed, |a, b| stage(a) != stage(b))?;
    }
    Ok(())
}

/// Checks a split table on its own: one row per trial, and one role per group.
pub fn verify_disjoint_splits(rows: &[TrialSplitRow]) -> WestfoldResult<()> {
    let (mut seen, mut first) = (BTreeSet::new(), BTreeMap::new());
    for row in rows {
        if !seen.insert(row.trial_id.as_str()) {
            return Err(WestfoldError::TwoSplits {
                trial_id: row.trial_id.clone(),
            });
        }
        if row.excluded_reason.is_none() {
            let placed = (row.trial_id.as_str(), row.role);
            check_with_first(&mut first, &row.group_id, placed, |a, b| a != b)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::json_list;

    #[test]
    fn lists_are_written_as_python_writes_them() {
        // Copied from Python: json.dumps(['a "b"', 'c\\d', 'é\n\r\t\b\f\x7f\x01', '😀, /'])
        let python = r#"["a \"b\"", "c\\d", "\u00e9\n\r\t\b\f\u007f\u0001", "\ud83d\ude00, /"]"#;
        let values = ["a \"b\"", "c\\d", "é\n\r\t\u{8}\u{c}\u{7f}\u{1}", "😀, /"];
        assert_eq!(json_list(&values), python);
    }
}
