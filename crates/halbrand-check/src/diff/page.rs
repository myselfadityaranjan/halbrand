//! A short report that can be shown as plain text or as Markdown.

use std::fmt;

use crate::report::{entry, paragraph};

/// The longest name that is shown in full.
const LONGEST: usize = 60;

/// One part of a page. Names that come from a study are marked with backticks.
#[derive(Debug, Clone)]
pub enum Part {
    Question(String),
    Answer(&'static str, String),
    Text(String),
    /// What to do next.
    Advice(String),
    /// The first line is the head. The first column holds words, and the others numbers.
    Table(Vec<Vec<String>>),
    /// A list.
    Notes(Vec<String>),
}

#[derive(Debug, Clone, Default)]
pub struct Page(pub Vec<Part>);

impl fmt::Display for Page {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, part) in self.0.iter().enumerate() {
            if i > 0 && !matches!(part, Part::Advice(_)) {
                writeln!(f)?;
            }
            match part {
                Part::Question(text) | Part::Text(text) => paragraph(f, &plain(text))?,
                Part::Answer(word, text) => paragraph(f, &format!("{word}. {}", plain(text)))?,
                Part::Advice(text) => paragraph(f, &format!("-> {}", plain(text)))?,
                Part::Table(rows) => table(f, rows)?,
                Part::Notes(notes) => {
                    notes.iter().try_for_each(|note| entry(f, &plain(note)))?;
                }
            }
        }
        Ok(())
    }
}

fn table(f: &mut fmt::Formatter<'_>, rows: &[Vec<String>]) -> fmt::Result {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let length = |cell: &String| plain(cell).chars().count();
    let width = |i: usize| rows.iter().filter_map(|row| row.get(i)).map(length).max();
    let widths: Vec<usize> = (0..columns).filter_map(width).collect();
    for row in rows {
        let mut line = String::from("  ");
        for (i, (cell, width)) in row.iter().zip(&widths).enumerate() {
            let cell = plain(cell);
            line.push_str(&match i {
                0 => format!("{cell:<width$}"),
                _ => format!("  {cell:>width$}"),
            });
        }
        writeln!(f, "{}", line.trim_end())?;
    }
    Ok(())
}

impl Page {
    pub fn markdown(&self) -> String {
        let parts = self.0.iter().map(|part| match part {
            Part::Question(text) => format!("### {text}\n"),
            Part::Answer(word, text) => format!("**{word}.** {text}\n"),
            Part::Text(text) => format!("{text}\n"),
            Part::Advice(text) => format!("**Next:** {text}\n"),
            Part::Table(rows) => markdown_table(rows),
            Part::Notes(notes) => notes.iter().map(|note| format!("- {note}\n")).collect(),
        });
        parts.collect::<Vec<_>>().join("\n")
    }
}

fn markdown_table(rows: &[Vec<String>]) -> String {
    let line = |cells: Vec<String>| format!("| {} |\n", cells.join(" | "));
    let mut text = String::new();
    for (i, row) in rows.iter().enumerate() {
        // A vertical bar would start a new cell, even inside a name.
        text += &line(row.iter().map(|cell| cell.replace('|', "\\|")).collect());
        if i == 0 {
            let rules = (0..row.len()).map(|c| if c == 0 { "---" } else { "---:" });
            text += &line(rules.map(String::from).collect());
        }
    }
    text
}

fn plain(text: &str) -> String {
    text.replace('`', "")
}

/// A name from a study, marked so that Markdown shows it as it is and notifies nobody.
pub fn name(name: &str) -> String {
    let safe = |c: char| match c {
        '`' => '\'',
        // Invisible characters can change what a terminal shows, or in which order.
        c if c.is_control() || "\u{2028}\u{2029}\u{feff}".contains(c) => '?',
        '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' => '?',
        c => c,
    };
    let mut shown: String = name.chars().take(LONGEST).map(safe).collect();
    if name.chars().count() > LONGEST {
        shown += "...";
    }
    if shown.trim().is_empty() {
        shown = "(no name)".into();
    }
    format!("`{shown}`")
}

/// `1 task`, `2 tasks`.
pub fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// `a`, `a and b`, or `a, b and c`.
pub fn listed(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_cannot_change_the_page_around_it() {
        assert_eq!(name("fix `a` | b"), "`fix 'a' | b`");
        assert_eq!(name("a\n# b\u{1b}[2J\u{202e}c"), "`a?# b?[2J?c`");
        assert_eq!(name("\u{200b}"), "`?`");
        assert_eq!(name(" "), "`(no name)`");
        assert_eq!(name(&"x".repeat(61)), format!("`{}...`", "x".repeat(60)));
        let table = Page(vec![Part::Table(vec![
            vec!["Task".into(), "Old".into()],
            vec![name("a|b"), "1".into()],
        ])]);
        assert_eq!(
            table.markdown(),
            "| Task | Old |\n| --- | ---: |\n| `a\\|b` | 1 |\n"
        );
        assert_eq!(table.to_string(), "  Task  Old\n  a|b     1\n");
    }

    #[test]
    fn long_text_is_wrapped_and_lists_are_indented() {
        let words = "word ".repeat(30);
        let page = Page(vec![Part::Text(words.clone()), Part::Notes(vec![words])]);
        let text = page.to_string();
        assert!(text.lines().all(|line| line.len() <= 96), "{text}");
        assert_eq!(text.matches("\n  word").count(), 1, "{text}");
        assert_eq!(text.matches("\n- word").count(), 1, "{text}");
    }
}
