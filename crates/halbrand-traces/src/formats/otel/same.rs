//! Finds what several programs or libraries recorded about the same call.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};

use super::links::Links;
use super::names::{ANY_MCP_TOOL, LONGEST_NAME};

/// When a call went on, if this is known.
type Times<'t> = &'t dyn Fn(usize) -> Option<(u64, u64)>;

/// Those of these calls that no unused other one stands for as well. Two are the same if the names
/// of their tools fit and they overlap. Each of the others stands for only one, and is used then.
pub(super) fn without_partner(
    calls: &[usize],
    others: &[usize],
    links: &Links,
    times: Times,
    used: &mut HashSet<usize>,
) -> Vec<usize> {
    let mut of_tool: HashMap<Option<&str>, Vec<usize>> = HashMap::new();
    for at in calls {
        of_tool.entry(links.tool(*at)).or_default().push(*at);
    }
    let mut spelled: HashMap<(bool, String), Vec<Option<&str>>> = HashMap::new();
    for tool in of_tool.keys().copied() {
        for is_ascii in [true, false] {
            let letters = letters(tool.unwrap_or_default(), is_ascii);
            spelled.entry((is_ascii, letters)).or_default().push(tool);
        }
    }
    let mut of_name: HashMap<&str, Vec<usize>> = HashMap::new();
    for at in others {
        let name = links.tool(*at).unwrap_or_default();
        of_name.entry(name).or_default().push(*at);
    }
    let of_any_tool = of_name.remove(ANY_MCP_TOOL.0).unwrap_or_default();
    let mut fitting: HashMap<Option<&str>, Vec<usize>> = HashMap::new();
    for (name, others) in of_name {
        let ends = ends(name).into_iter();
        let tools = ends.filter_map(|end| spelled.get(&(name.is_ascii(), end)));
        for tool in tools.flatten() {
            fitting.entry(*tool).or_default().extend(&others);
        }
    }
    // What fits a longer name fits its end as well, so the longer one has the first choice.
    let mut of_tool = Vec::from_iter(of_tool);
    of_tool.sort_unstable_by_key(|(tool, _)| (Reverse(tool.map(str::len)), *tool));
    let mut alone = Vec::new();
    for (tool, calls) in of_tool {
        let others = fitting.remove(&tool).unwrap_or_default();
        alone.extend(without_overlap(calls, others, times, used));
    }
    without_overlap(alone, of_any_tool, times, used)
}

/// Those of these calls that no unused other one overlaps with.
fn without_overlap(
    calls: Vec<usize>,
    others: Vec<usize>,
    times: Times,
    used: &mut HashSet<usize>,
) -> Vec<usize> {
    let mut alone = Vec::new();
    let mut by_end = Vec::new();
    for at in calls {
        match times(at) {
            Some((start, end)) => by_end.push((end, start, at)),
            None => alone.push(at),
        }
    }
    by_end.sort_unstable();
    let others = others.into_iter().filter(|at| !used.contains(at));
    let others = others.filter_map(|at| times(at).map(|(start, end)| (start, end, at)));
    let mut others: Vec<_> = others.collect();
    others.sort_unstable();
    let mut others = others.into_iter().peekable();
    let mut begun = BTreeSet::new();
    for (end, start, at) in by_end {
        while let Some((_, end, other)) = others.next_if(|(start, ..)| *start <= end) {
            begun.insert((end, other));
        }
        // The next calls end later, so the one that is over first is of the least use to them.
        let same = begun.range((start, 0)..).next().copied();
        match same {
            Some(same) => {
                begun.remove(&same);
                used.insert(same.1);
            }
            None => alone.push(at),
        }
    }
    alone
}

/// Whether an agent calls a tool of an MCP server by this name.
pub(super) fn is_tool_over_mcp(name: &str, tool: &str) -> bool {
    let is_same = |end: &String| *end == letters(tool, name.is_ascii());
    name == ANY_MCP_TOOL.0 || ends(name).iter().any(is_same)
}

/// What a server can call a tool that an agent calls by this name. The agent can have the name of
/// the server in front, as in `mcp__shop__buy`.
fn ends(name: &str) -> Vec<String> {
    let mut ends: Vec<String> = Vec::new();
    if name.len() <= LONGEST_NAME {
        for word in name.rsplit(|c: char| !c.is_alphanumeric()) {
            let end = letters(word, false) + ends.last().map_or("", String::as_str);
            if !word.is_empty() {
                ends.push(end);
            }
        }
    }
    ends
}

/// Only letters and digits are compared, because programs change the rest: `admin.tools.list`
/// becomes `admin_tools_list`, and `getUser` becomes `get_user`. Some also take out every letter
/// that is not of ASCII.
fn letters(name: &str, is_ascii: bool) -> String {
    let letters = name.chars().filter(|c| c.is_alphanumeric());
    let letters = letters.filter(|c| c.is_ascii() || !is_ascii);
    letters.flat_map(char::to_lowercase).collect()
}
