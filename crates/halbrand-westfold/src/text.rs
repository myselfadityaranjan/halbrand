//! Small pieces of the sentences that reports are made of.

/// Names a few of many: `3 trials (a, b, c)` or `14 trials (a, b, c, ...)`.
pub(crate) fn some_of<'a>(names: impl IntoIterator<Item = &'a str>, one: &str) -> String {
    const EXAMPLES: usize = 3;
    let names: Vec<&str> = names.into_iter().collect();
    let shown = names[..names.len().min(EXAMPLES)].join(", ");
    let more = if names.len() > EXAMPLES { ", ..." } else { "" };
    format!("{} ({shown}{more})", count(names.len(), one))
}

/// `1 task`, `2 tasks`.
pub(crate) fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// `a`, `a and b`, or `a, b and c`.
pub(crate) fn listed(names: &[impl AsRef<str>]) -> String {
    let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
    match &names[..] {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// `41%`.
pub(crate) fn percent(share: f64) -> String {
    format!("{:.0}%", 100.0 * share)
}

/// A name from a study, without characters that could change what a terminal shows.
pub(crate) fn shown(name: &str) -> String {
    let mut safe = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_control() {
            safe.extend(c.escape_default());
        } else {
            safe.push(c);
        }
    }
    safe
}
