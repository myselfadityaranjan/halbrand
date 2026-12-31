//! Finds calls that can have been recorded twice.

use std::collections::BTreeMap;

use super::links::Links;
use super::names::{ANY_MCP_TOOL, LONGEST_NAME};

/// Who recorded a call: the library, if it is known, and whether that was for a client of MCP.
type Recorder<'a> = (Option<&'a str>, bool);

/// Finds two of these calls that can be the same one. They went on at the same time, not the same
/// library recorded them or only one of them is of a client of MCP, and the names of their tools
/// fit. A client can know a tool by another name than the agent, so what another library recorded
/// beside it can be the same call whatever the names are.
pub(super) fn recorded_twice(calls: &[usize], links: &Links) -> Option<(usize, usize)> {
    let tool = |at: usize| links.tool(at).unwrap_or_default();
    // The calls whose tool has a name, and those whose tool has a name that ends with it.
    let mut of_name: BTreeMap<(bool, String), [Vec<usize>; 2]> = BTreeMap::new();
    for at in calls.iter().copied() {
        for is_ascii in [true, false] {
            let name = (is_ascii, letters(tool(at), is_ascii));
            of_name.entry(name).or_default()[0].push(at);
        }
    }
    for at in calls.iter().copied() {
        for end in ends(tool(at)) {
            if let Some([_, longer]) = of_name.get_mut(&(tool(at).is_ascii(), end)) {
                longer.push(at);
            }
        }
    }
    let (of_client, others): (Vec<usize>, Vec<usize>) =
        calls.iter().partition(|at| links.is_of_client(**at));
    let mut of_any_tool = others.clone();
    of_any_tool.retain(|at| tool(*at) == ANY_MCP_TOOL.0);

    let of_name = of_name
        .into_values()
        .chain([[of_client.clone(), of_any_tool]]);
    let is_other =
        |one: Recorder, other: Recorder| one.1 != other.1 || is_other_library(one, other);
    let mut of_name = of_name.filter_map(|calls| overlap(&calls, links, is_other));
    let same = of_name.next();
    same.or_else(|| overlap(&[of_client, others], links, is_other_library))
}

fn is_other_library((one, _): Recorder, (other, _): Recorder) -> bool {
    one.zip(other).is_some_and(|(one, other)| one != other)
}

/// Finds a call of each group that went on at the same time and that not the same one recorded.
fn overlap(
    groups: &[Vec<usize>; 2],
    links: &Links,
    is_other: fn(Recorder, Recorder) -> bool,
) -> Option<(usize, usize)> {
    let calls = groups.iter().enumerate();
    let calls = calls.flat_map(|(group, calls)| calls.iter().map(move |at| (group, *at)));
    let mut calls: Vec<_> = calls
        .map(|(group, at)| (links.period(at), group, at))
        .collect();
    calls.sort_unstable();
    // The call of each recorder that goes on for the longest time, for each group.
    let mut last: [BTreeMap<Recorder, (u64, usize)>; 2] = Default::default();
    for ((start, end), group, at) in calls {
        let recorder = (links.spans[at].written_by, links.is_of_client(at));
        let beside = &mut last[1 - group];
        beside.retain(|_, (end, _)| *end > start);
        let mut beside = beside.iter();
        if let Some((_, (_, same))) = beside.find(|(other, _)| is_other(**other, recorder)) {
            return Some((*same, at));
        }
        let last = last[group].entry(recorder).or_default();
        *last = (*last).max((end.max(start.saturating_add(1)), at));
    }
    None
}

/// Whether an agent calls a tool of an MCP server by this name. The name of the server can stand in
/// front, as in `mcp__shop__buy`.
pub(super) fn is_tool_over_mcp(name: &str, tool: &str) -> bool {
    if name.len() > LONGEST_NAME {
        return false;
    }
    let tool = letters(tool, name.is_ascii());
    let mut rest = tool.as_str();
    let is_end = |word: String| {
        rest = rest.strip_suffix(&word)?;
        Some(rest.is_empty())
    };
    name == ANY_MCP_TOOL.0 || words(name).map_while(is_end).any(|is_whole| is_whole)
}

/// What a server can call a tool that an agent calls by this name.
fn ends(name: &str) -> Vec<String> {
    let mut ends: Vec<String> = Vec::new();
    let name = Some(name).filter(|name| name.len() <= LONGEST_NAME);
    for word in name.into_iter().flat_map(words) {
        ends.push(word + ends.last().map_or("", String::as_str));
    }
    ends
}

/// The words of a name, from the last one on.
fn words(name: &str) -> impl Iterator<Item = String> + '_ {
    let words = name.rsplit(|c: char| !c.is_alphanumeric());
    let words = words.map(|word| letters(word, false));
    words.filter(|word| !word.is_empty())
}

/// Only letters and digits are compared, because programs change the rest: `admin.tools.list`
/// becomes `admin_tools_list`, and `getUser` becomes `get_user`. Some also take out every letter
/// that is not of ASCII.
fn letters(name: &str, is_ascii: bool) -> String {
    let letters = name.chars().filter(|c| c.is_alphanumeric());
    let letters = letters.filter(|c| c.is_ascii() || !is_ascii);
    letters.flat_map(char::to_lowercase).collect()
}
