//! Related trials, which must stay on one side of a split.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::error::{WestfoldError, WestfoldResult};
use crate::splits::{SplitRole, TrialSplitRow};
use crate::tables::{recorded, Context, Trial};

const LINEAGE: &str = "task_lineage";

/// The groups that the trials of each block were split with.
pub(crate) type EarlierGroups<'a> = BTreeMap<&'a str, BTreeSet<&'a str>>;

/// Names the group of each (trial, block): the values of the `group_by` fields, or its task
/// lineage if there are none.
///
/// A trial that does not record a value has the one of its block. If no trial of the block records
/// it, for example because they were withdrawn, the block keeps the value it was split with. If
/// there is no such value for a lineage, the block stands for the task.
pub(crate) fn name_groups(
    trials: &[(&str, &str)],
    context: &Context,
    group_by: &[String],
    earlier: &EarlierGroups,
) -> WestfoldResult<Vec<String>> {
    let fields = fields_of(group_by);
    let earlier: Vec<(&str, Vec<Vec<String>>)> = earlier
        .iter()
        .map(|(block, groups)| {
            let groups = groups.iter().map(|group| values_of(group, &fields));
            (*block, groups.collect())
        })
        .collect();
    let own = |trial: &str, field| recorded(context.get(trial)?, field);
    let mut of_block: BTreeMap<(&str, &str), BTreeSet<&str>> = BTreeMap::new();
    for (trial, block) in trials {
        for field in &fields {
            let values = of_block.entry((block, field)).or_default();
            values.extend(own(trial, field));
        }
    }
    for (block, groups) in &earlier {
        for (i, field) in fields.iter().enumerate() {
            let values = of_block.entry((block, field)).or_default();
            if values.is_empty() {
                let before = groups.iter().filter_map(|values| values.get(i));
                let before = before.map(String::as_str);
                values.extend(before.filter(|value| *field != LINEAGE || value != block));
            }
        }
    }
    let name = |(trial, block): &(&str, &str)| {
        let mut values = Vec::with_capacity(fields.len());
        for field in &fields {
            let others = &of_block[&(*block, *field)];
            let value = own(trial, field).or_else(|| match *field {
                LINEAGE => Some(others.last().copied().unwrap_or(block)),
                _ => others.first().copied().filter(|_| others.len() == 1),
            });
            values.push(value.ok_or_else(|| WestfoldError::GroupNotRecorded {
                field: (*field).to_owned(),
                trial_id: (*trial).to_owned(),
                block_id: (*block).to_owned(),
            })?);
        }
        Ok(match values[..] {
            [one] => one.to_owned(),
            // A plain separator could also occur inside a value and merge two groups.
            _ => json_list(&values),
        })
    };
    trials.iter().map(name).collect()
}

fn fields_of(group_by: &[String]) -> Vec<&str> {
    match group_by {
        [] => vec![LINEAGE],
        fields => fields.iter().map(String::as_str).collect(),
    }
}

/// The values that a group was named after.
fn values_of(group: &str, fields: &[&str]) -> Vec<String> {
    let list = (fields.len() > 1).then(|| serde_json::from_str(group).ok());
    list.flatten().unwrap_or_else(|| vec![group.to_owned()])
}

/// Whether two names mean the same group. The block stands for a lineage until one is recorded.
pub(crate) fn same_group(a: &str, b: &str, block: &str, group_by: &[String]) -> bool {
    let fields = fields_of(group_by);
    let (of_a, of_b) = (values_of(a, &fields), values_of(b, &fields));
    let mut pairs = fields.iter().zip(of_a.iter().zip(&of_b));
    a == b
        || of_a.len() == of_b.len()
            && pairs.all(|(field, (a, b))| {
                a == b || *field == LINEAGE && [a, b].into_iter().any(|value| value == block)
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
    use super::{json_list, name_groups, same_group};
    use crate::tables::Context;

    #[test]
    fn lists_are_written_as_python_writes_them() {
        // Copied from Python: json.dumps(['a "b"', 'c\\d', 'é\n\r\t\b\f\x7f\x01', '😀, /'])
        let python = r#"["a \"b\"", "c\\d", "\u00e9\n\r\t\b\f\u007f\u0001", "\ud83d\ude00, /"]"#;
        let values = ["a \"b\"", "c\\d", "é\n\r\t\u{8}\u{c}\u{7f}\u{1}", "😀, /"];
        assert_eq!(json_list(&values), python);
    }

    #[test]
    fn a_list_names_a_group_only_if_there_are_several_fields() {
        let same = |a: &str, b: &str, fields: &[&str]| {
            let fields: Vec<String> = fields.iter().map(|f| (*f).to_owned()).collect();
            same_group(a, b, "t0", &fields)
        };
        let two = ["task_lineage", "family"];
        assert!(same(r#"["t0", "x"]"#, r#"["repo", "x"]"#, &two));
        assert!(!same(r#"["t0", "x"]"#, r#"["repo", "y"]"#, &two));
        assert!(same("t0", "repo", &[]));
        // Here the brackets are part of the value.
        assert!(!same(r#"["repo"]"#, "repo", &[]));
    }

    #[test]
    fn a_block_keeps_the_values_that_nobody_records_any_more() {
        let named = |field: &str, records: &[(&str, &str)], earlier: &[&str]| {
            let record = |(trial, value): &(&str, &str)| {
                let fields = [(field.to_owned(), Some((*value).to_owned()))];
                ((*trial).to_owned(), fields.into())
            };
            let context: Context = records.iter().map(record).collect();
            let earlier = [("t0", earlier.iter().copied().collect())].into();
            let trials = [("a", "t0"), ("b", "t0")];
            name_groups(&trials, &context, &[field.to_owned()], &earlier).unwrap()
        };
        // Its first trials were split before the lineage was known.
        assert_eq!(
            named("task_lineage", &[], &["repo", "t0"]),
            ["repo", "repo"]
        );
        // Other fields never fall back to the block, so there its name is a value.
        assert_eq!(named("family", &[], &["t0"]), ["t0", "t0"]);
        assert_eq!(named("runner", &[("a", "X")], &["X", "Y"]), ["X", "X"]);
    }
}
