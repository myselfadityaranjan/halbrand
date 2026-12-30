//! Names from someone else's files, made safe to show.

/// Whether a terminal does not show this character, or shows others differently because of it.
#[must_use]
pub fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{feff}'
            | '\u{200b}'..='\u{200f}' // no width, or a change of direction
            | '\u{2028}'..='\u{202e}' // new lines, or a change of direction
            | '\u{2060}'..='\u{206f}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e007f}')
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

/// The start of a text that may be too long to show, on one line and with invisible characters as
/// codes.
#[must_use]
pub fn shortened(text: &str, most: usize) -> String {
    let mut rest = text.chars();
    let start: String = rest.by_ref().take(most).collect();
    let more = if rest.next().is_some() { "..." } else { "" };
    printable(&start) + more
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_invisible_characters_become_codes() {
        let shown = "agent-1 \"é\" 日本 👍 \\u{202e}";
        assert_eq!(printable(shown), shown);
        assert_eq!(
            printable("a\u{202e}b\n\t\u{1b}[2J\u{200b}\u{ad}"),
            "a\\u{202e}b\\n\\t\\u{1b}[2J\\u{200b}\\u{ad}"
        );
        assert_eq!(printable_lines("a\r\n\u{202e}b\n"), "a\\r\n\\u{202e}b\n");
    }

    #[test]
    fn a_long_text_shows_its_start() {
        assert_eq!(shortened("é\nb", 3), "é\\nb");
        assert_eq!(shortened("é\nbc", 3), "é\\nb...");
        assert_eq!(shortened("", 0), "");
    }
}
