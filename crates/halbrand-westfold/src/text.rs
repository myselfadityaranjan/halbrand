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

/// Characters that a terminal does not show, or that change how it shows others.
fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{feff}'
            | '\u{200b}'..='\u{200f}' // no width, or a change of direction
            | '\u{2028}'..='\u{202e}' // new lines, or a change of direction
            | '\u{2060}'..='\u{206f}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e007f}')
}

/// Text with names from a study in it, without characters that could change what a terminal shows.
pub fn shown(name: &str) -> String {
    let mut safe = String::with_capacity(name.len());
    for c in name.chars() {
        if is_invisible(c) {
            safe.extend(c.escape_default());
        } else {
            safe.push(c);
        }
    }
    safe
}
