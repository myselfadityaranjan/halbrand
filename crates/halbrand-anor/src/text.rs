//! The small pieces that every report for a reader is made of.
//!
//! Names come from someone else's files, so everything here shows them with [`printable`].

use std::fmt;

/// How many characters fit on a line of a report.
pub const WIDTH: usize = 96;

/// Whether a terminal does not show this character, or shows others differently because of it.
#[must_use]
pub fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
            | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}' | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}' // no width, or a change of direction
            | '\u{2028}'..='\u{202e}' // new lines, or a change of direction
            | '\u{2060}'..='\u{206f}'
            | '\u{fe00}'..='\u{fe0f}' // another look of the character before
            | '\u{fff0}'..='\u{fffb}'
            | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e0fff}')
}

/// Text that may hold such names, on one line and with invisible characters as codes.
#[must_use]
pub fn printable(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for c in text.chars() {
        if is_invisible(c) {
            safe.extend(c.escape_default());
        } else {
            safe.push(c);
        }
    }
    safe
}

/// The same for a message of several lines, which stay lines.
#[must_use]
pub fn printable_lines(text: &str) -> String {
    let lines: Vec<String> = text.split('\n').map(printable).collect();
    lines.join("\n")
}

/// `1 task`, `2 tasks`.
#[must_use]
pub fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// `41%`.
#[must_use]
pub fn percent(share: f64) -> String {
    format!("{:.0}%", 100.0 * share)
}

/// `41.3%`, or `41%` if nothing follows the point.
#[must_use]
pub fn percent_in_tenths(share: f64) -> String {
    format!("{}%", (share * 1000.0).round() / 10.0)
}

/// `a`, `a and b`, or `a, b and c`.
#[must_use]
pub fn listed(names: &[impl AsRef<str>]) -> String {
    let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
    match &names[..] {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// The same for the first `most` names, and how many follow: `a, b and 3 more`.
#[must_use]
pub fn list_some(names: &[impl AsRef<str>], most: usize) -> String {
    let shown = names.iter().take(most).map(|name| name.as_ref().to_owned());
    let mut shown: Vec<String> = shown.collect();
    if names.len() > shown.len() {
        shown.push(format!("{} more", names.len() - shown.len()));
    }
    listed(&shown)
}

/// How many there are, with up to three examples: `2 tasks (a, b)` or `14 tasks (a, b, c, ...)`.
#[must_use]
pub fn with_examples(names: &[impl AsRef<str>], one: &str) -> String {
    examples(names, one, 3)
}

/// The same with fewer examples, if three take more than `width` characters.
#[must_use]
pub fn with_examples_in(width: usize, names: &[impl AsRef<str>], one: &str) -> String {
    let texts = [3, 2, 1].map(|most| examples(names, one, most));
    let fitting = texts.into_iter().find(|text| text.chars().count() <= width);
    fitting.unwrap_or_else(|| count(names.len(), one))
}

fn examples(names: &[impl AsRef<str>], one: &str, most: usize) -> String {
    let shown: Vec<&str> = names.iter().take(most).map(AsRef::as_ref).collect();
    let more = if names.len() > shown.len() {
        ", ..."
    } else {
        ""
    };
    format!("{} ({}{more})", count(names.len(), one), shown.join(", "))
}

/// A paragraph, broken into lines of at most [`WIDTH`] characters. A longer word stays whole.
#[must_use]
pub fn wrap(text: &str) -> String {
    wrap_after("", "", text)
}

/// The same with something before the first line, such as `- `, and before each later one.
#[must_use]
pub fn wrap_after(first: &str, later: &str, text: &str) -> String {
    let mut done = first.to_owned();
    let mut used = first.chars().count();
    let mut is_start = true;
    let text = printable(text);
    for word in text.split(' ').filter(|word| !word.is_empty()) {
        let length = word.chars().count();
        if is_start {
            is_start = false;
        } else if used + 1 + length <= WIDTH {
            done.push(' ');
            used += 1;
        } else {
            done.push('\n');
            done.push_str(later);
            used = later.chars().count();
        }
        done.push_str(word);
        used += length;
    }
    done
}

/// Rows under a heading, with their columns side by side. Its text ends without a line break.
#[derive(Debug, Clone, Default)]
pub struct Table {
    /// Whether each column has its cells on the right.
    is_right: Vec<bool>,
    rows: Vec<Vec<String>>,
}

impl Table {
    /// A table without columns.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a column of words, which begin below each other.
    #[must_use]
    pub fn words(self, heading: &str) -> Self {
        self.column(heading, false)
    }

    /// Adds a column of numbers, which end below each other.
    #[must_use]
    pub fn numbers(self, heading: &str) -> Self {
        self.column(heading, true)
    }

    fn column(mut self, heading: &str, is_right: bool) -> Self {
        self.is_right.push(is_right);
        if self.rows.is_empty() {
            self.rows.push(Vec::new());
        }
        self.rows[0].push(printable(heading));
        self
    }

    /// Adds a row. Cells that are left out at its end stay empty.
    pub fn row<T: AsRef<str>>(&mut self, cells: impl IntoIterator<Item = T>) {
        let cells = cells.into_iter().map(|cell| printable(cell.as_ref()));
        self.rows.push(cells.collect());
    }
}

impl fmt::Display for Table {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let width = |i: usize| {
            let cells = self.rows.iter().filter_map(|row| row.get(i));
            cells.map(|cell| cell.chars().count()).max().unwrap_or(0)
        };
        let widths: Vec<usize> = (0..self.is_right.len()).map(width).collect();
        for (i, row) in self.rows.iter().enumerate() {
            let mut line = String::new();
            for ((cell, width), is_right) in row.iter().zip(&widths).zip(&self.is_right) {
                line.push_str(&match is_right {
                    true => format!("  {cell:>width$}"),
                    false => format!("  {cell:<width$}"),
                });
            }
            let end = if i > 0 { "\n" } else { "" };
            write!(f, "{end}{}", line.trim_end())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn only_invisible_characters_become_codes() {
        let shown = "agent-1 \"é\" 日本 👍 \\u{202e}";
        assert_eq!(printable(shown), shown);
        assert_eq!(
            printable("a\u{202e}b\n\t\u{1b}[2J\u{200b}\u{ad}"),
            "a\\u{202e}b\\n\\t\\u{1b}[2J\\u{200b}\\u{ad}"
        );
        assert_eq!(
            printable("a\u{fe0f}b\u{3164}c\u{e0100}"),
            "a\\u{fe0f}b\\u{3164}c\\u{e0100}"
        );
        assert_eq!(printable_lines("a\r\n\u{202e}b\n"), "a\\r\n\\u{202e}b\n");
    }

    #[test]
    fn amounts_and_shares_read_like_words() {
        assert_eq!(
            [0, 1, 2].map(|n| count(n, "task")),
            ["0 tasks", "1 task", "2 tasks"]
        );
        assert_eq!([0.0, 0.414, 1.0].map(percent), ["0%", "41%", "100%"]);
        let shares = [0.0, 0.4126, 0.41, 0.9996].map(percent_in_tenths);
        assert_eq!(shares, ["0%", "41.3%", "41%", "100%"]);
    }

    #[test]
    fn long_lists_end_with_how_many_more_there_are() {
        let names = ["a", "b", "c", "d"];
        let all: Vec<String> = (0..5).map(|n| listed(&names[..n.min(4)])).collect();
        assert_eq!(all, ["", "a", "a and b", "a, b and c", "a, b, c and d"]);
        assert_eq!(list_some(&names, 4), "a, b, c and d");
        assert_eq!(list_some(&names, 3), "a, b, c and 1 more");
        assert_eq!(list_some(&names, 1), "a and 3 more");
        assert_eq!(with_examples(&names, "task"), "4 tasks (a, b, c, ...)");
        assert_eq!(with_examples(&names[..1], "task"), "1 task (a)");
        assert_eq!(with_examples(&names[..3], "task"), "3 tasks (a, b, c)");
        let within = [22, 21, 18, 15, 0].map(|width| with_examples_in(width, &names, "task"));
        let two = "4 tasks (a, b, ...)";
        let expected = [
            "4 tasks (a, b, c, ...)",
            two,
            "4 tasks (a, ...)",
            "4 tasks",
            "4 tasks",
        ];
        assert_eq!(within, expected);
    }

    #[test]
    fn a_table_lines_up_words_on_the_left_and_numbers_on_the_right() {
        let mut table = Table::new()
            .words("Agent")
            .numbers("Runs")
            .words("Used for");
        table.row(["b\u{202e}", "7", "the test"]);
        table.row(["agent-10", "12345", ""]);
        table.row(["c"]);
        let expected = [
            "  Agent       Runs  Used for",
            "  b\\u{202e}      7  the test",
            "  agent-10   12345",
            "  c",
        ];
        assert_eq!(table.to_string(), expected.join("\n"));
        assert_eq!(Table::new().to_string(), "");
    }

    #[test]
    fn a_name_cannot_break_a_line() {
        assert_eq!(wrap("from a\nb  to c"), "from a\\nb to c");
        assert_eq!(wrap(""), "");
    }

    proptest! {
        /// Every line is as full as it can be, and no word is lost.
        #[test]
        fn lines_are_full_but_not_too_long(
            words in proptest::collection::vec("[a-zé]{1,120}|[a-z]{1,9}", 1..60),
            first in "|- |  -> ",
        ) {
            let later = " ".repeat(first.len());
            let text = wrap_after(&first, &later, &words.join(" "));
            let lines: Vec<&str> = text.split('\n').collect();
            let mut found = Vec::new();
            for (i, line) in lines.iter().enumerate() {
                let start = if i == 0 { &first } else { &later };
                prop_assert!(line.starts_with(start.as_str()));
                let of_line: Vec<&str> = line[start.len()..].split(' ').collect();
                let length = line.chars().count();
                prop_assert!(length <= WIDTH || of_line.len() == 1, "{}", line);
                if let Some(next) = lines.get(i + 1) {
                    let word = next[later.len()..].split(' ').next().unwrap_or_default();
                    prop_assert!(length + 1 + word.chars().count() > WIDTH, "{}", line);
                }
                found.extend(of_line);
            }
            prop_assert_eq!(found, words);
        }
    }
}
