//! The small pieces that every report for a reader is made of.
//!
//! Names come from someone else's files, so everything here shows them with [`printable`].

use std::fmt;

/// How many characters fit on a line of a report.
pub const WIDTH: usize = 96;
/// How many lines there are on a screen.
pub const SCREEN: usize = 40;
/// How many fit on a line of a table.
const TABLE_WIDTH: usize = 100;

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

/// The same as inline code of Markdown, where a name can neither be a link or an image nor notify a
/// person.
#[must_use]
pub fn as_code(text: &str) -> String {
    match text {
        // Two backticks alone would begin a longer piece of code.
        "" => "` `".to_owned(),
        _ => format!("`{}`", printable(text).replace('`', "'")),
    }
}

/// The same for a message of several lines, which stay lines.
#[must_use]
pub fn printable_lines(text: &str) -> String {
    let lines: Vec<String> = text.split('\n').map(printable).collect();
    lines.join("\n")
}

/// The start of a text that may be too long to show, on one line and with invisible characters as
/// codes.
#[must_use]
pub fn shortened(text: &str, most: usize) -> String {
    let mut rest = text.chars();
    let start: String = rest.by_ref().take(most).collect();
    let more = if rest.next().is_some() { "..." } else { "" };
    printable(&start) + more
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
    match &printables(names)[..] {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

fn printables(names: &[impl AsRef<str>]) -> Vec<String> {
    names.iter().map(|name| printable(name.as_ref())).collect()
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

/// The first names of a list with `all` names: `a, b, ...`, or `a, b` if that is all of them.
#[must_use]
pub fn first_of(all: usize, first: &[impl AsRef<str>]) -> String {
    let more = if all > first.len() { ", ..." } else { "" };
    printables(first).join(", ") + more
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
    let first = first_of(names.len(), &names[..names.len().min(most)]);
    format!("{} ({first})", count(names.len(), one))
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Names,
    Words,
    Numbers,
}

/// Rows under a heading, with their columns side by side. Its text ends without a line break.
#[derive(Debug, Clone, Default)]
pub struct Table {
    columns: Vec<Column>,
    rows: Vec<Vec<String>>,
}

impl Table {
    /// A table without columns.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a column of names from a study, which can be long. If they make the table too wide,
    /// they stand above their row instead.
    #[must_use]
    pub fn names(self, heading: &str) -> Self {
        self.column(heading, Column::Names)
    }

    /// Adds a column of words, which begin below each other.
    #[must_use]
    pub fn words(self, heading: &str) -> Self {
        self.column(heading, Column::Words)
    }

    /// Adds a column of numbers, which end below each other.
    #[must_use]
    pub fn numbers(self, heading: &str) -> Self {
        self.column(heading, Column::Numbers)
    }

    fn column(mut self, heading: &str, column: Column) -> Self {
        self.columns.push(column);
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

    /// One line for each row, with some of the columns.
    fn lines(&self, is_shown: impl Fn(Column) -> bool) -> Vec<String> {
        let shown = self.columns.iter().enumerate();
        let shown = shown.filter(|(_, column)| is_shown(**column));
        let shown = shown.map(|(i, column)| {
            let cells = self.rows.iter().filter_map(|row| row.get(i));
            let width = cells.map(|cell| cell.chars().count()).max();
            (i, *column, width.unwrap_or(0))
        });
        let shown: Vec<(usize, Column, usize)> = shown.collect();
        let line = |row: &Vec<String>| {
            let cells = shown.iter().map(|(i, column, width)| {
                let cell = row.get(*i).map_or("", String::as_str);
                match column {
                    Column::Numbers => format!("  {cell:>width$}"),
                    Column::Names | Column::Words => format!("  {cell:<width$}"),
                }
            });
            cells.collect::<String>().trim_end().to_owned()
        };
        self.rows.iter().map(line).collect()
    }

    /// The same with the names of each row above it.
    fn lines_below_names(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for (row, rest) in self.rows.iter().zip(self.lines(|c| c != Column::Names)) {
            let names = row.iter().zip(&self.columns);
            let names = names.filter(|(name, c)| **c == Column::Names && !name.is_empty());
            let names: Vec<&str> = names.map(|(name, _)| name.as_str()).collect();
            let together = format!("  {}", names.join("  "));
            if together.chars().count() <= WIDTH {
                lines.push(together);
            } else {
                lines.extend(names.iter().map(|name| wrap_after("  ", "    ", name)));
            }
            lines.push(format!("  {rest}"));
        }
        lines.retain(|line| !line.trim().is_empty());
        lines
    }
}

impl fmt::Display for Table {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut lines = self.lines(|_| true);
        let is_wide = |line: &String| line.chars().count() > TABLE_WIDTH;
        if self.columns.contains(&Column::Names) && lines.iter().any(is_wide) {
            lines = self.lines_below_names();
        }
        f.write_str(&lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn code_ends_where_it_should() {
        assert_eq!(as_code("a"), "`a`");
        assert_eq!(as_code("``` @a\n[b](c)"), r"`''' @a\n[b](c)`");
        assert_eq!(as_code(""), "` `");
    }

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
    fn a_long_text_shows_its_start() {
        assert_eq!(shortened("é\nb", 3), "é\\nb");
        assert_eq!(shortened("é\nbc", 3), "é\\nb...");
        assert_eq!(shortened("", 0), "");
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
        assert_eq!(first_of(2, &["a", "b"]), "a, b");
        assert_eq!(first_of(3, &["a", "b"]), "a, b, ...");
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
    fn long_names_stand_above_their_row() {
        let table = |agents: &str, harness: &str| {
            let table = Table::new().names("Agents").names("Harness");
            let mut table = table.numbers("Tasks").words("").numbers("5 steps");
            table.row([agents, harness, "60", "within", "88%"]);
            table.row(["", "", "", "across", "15%"]);
            table.row(["a", "x", "7"]);
            table.to_string()
        };
        let expected = [
            format!(
                "  Agents{}  Harness  Tasks          5 steps",
                " ".repeat(59)
            ),
            format!("  {}  y           60  within      88%", "n".repeat(65)),
            format!("  {}                  across      15%", " ".repeat(65)),
            format!("  a{}  x            7", " ".repeat(64)),
        ];
        assert_eq!(expected[1].len(), 100);
        assert_eq!(table(&"n".repeat(65), "y"), expected.join("\n"));
        let expected = [
            "  Agents  Harness",
            "    Tasks          5 steps",
            &format!("  {}  y", "n".repeat(66)),
            "       60  within      88%",
            "           across      15%",
            "  a  x",
            "        7",
        ];
        assert_eq!(table(&"n".repeat(66), "y"), expected.join("\n"));
        // Names that are too long for one line get one each.
        let above = table(&"n ".repeat(40), &"y ".repeat(60));
        let lines: Vec<&str> = above.lines().skip(2).take(4).collect();
        let expected = [
            format!("  {}", ["n"; 40].join(" ")),
            format!("  {}", ["y"; 47].join(" ")),
            format!("    {}", ["y"; 13].join(" ")),
            "       60  within      88%".to_owned(),
        ];
        assert_eq!(lines, expected);
    }

    #[test]
    fn a_table_of_names_alone_has_no_empty_lines() {
        let mut table = Table::new().names("Agents").names("Harness");
        table.row(["a".repeat(60), "b".repeat(60)]);
        let expected = [
            "  Agents  Harness".to_owned(),
            format!("  {}", "a".repeat(60)),
            format!("  {}", "b".repeat(60)),
        ];
        assert_eq!(table.to_string(), expected.join("\n"));
    }

    #[test]
    fn a_name_cannot_break_a_line() {
        let names = ["a\n::error::b", "c\u{202e}"];
        let shown = "a\\n::error::b and c\\u{202e}";
        assert_eq!(listed(&names), shown);
        assert_eq!(list_some(&names, 2), shown);
        assert_eq!(first_of(2, &names), shown.replace(" and", ","));
        assert_eq!(
            with_examples(&names[..1], "task"),
            "1 task (a\\n::error::b)"
        );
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
