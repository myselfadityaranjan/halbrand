//! Reads the files of traces without holding more of them than needed.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read as _};
use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};

use crate::archive::{is_archive, Archive};
use crate::formats::{self, Line, Start, LOOKED_AT};
use crate::json::{decode, decode_start, is_utf16, parse_json, parse_line, parse_lines};
use crate::room::{make_room, LARGEST};
use crate::trace::{read_events, read_value, Context, Trace, TraceError};

/// How many bytes of a file are read at first to find out what it is.
const START: usize = 1 << 16;

/// A file, or why it cannot be opened.
pub(crate) type File = Result<PathBuf, String>;

/// What one or more files say, with the checksum of their text.
pub(crate) struct Content {
    pub traces: Vec<Trace>,
    pub sha256: String,
}

/// An error of the operating system without its number.
pub(crate) fn said(problem: &io::Error) -> String {
    let text = problem.to_string();
    let end = text.find(" (os error").unwrap_or(text.len());
    text[..end].to_owned()
}

fn not_opened(reason: &str) -> String {
    format!("the file could not be opened ({reason})")
}

fn not_text() -> String {
    "it is not text in UTF-8 or UTF-16".to_owned()
}

fn too_large() -> String {
    format!(
        "it holds more than {} MB in one piece, which is too much to read at once. Write one file \
         for each run, or use the .eval file of a log of Inspect",
        LARGEST >> 20
    )
}

fn path_of(file: &File) -> Result<&Path, String> {
    match file {
        Ok(path) => Ok(path),
        Err(reason) => Err(not_opened(reason)),
    }
}

fn open(file: &File) -> Result<std::fs::File, String> {
    std::fs::File::open(path_of(file)?).map_err(|problem| not_opened(&said(&problem)))
}

/// How large a file is. One that cannot be opened needs no room.
pub(crate) fn size_of(file: &File) -> u64 {
    let size = |path: &PathBuf| Some(std::fs::metadata(path).ok()?.len());
    file.as_ref().ok().and_then(size).unwrap_or(0)
}

/// The text of a file, or why there is none.
pub(crate) fn text_of(file: &File) -> Result<String, String> {
    text_within(file, &mut { LARGEST })
}

/// The text of a file that has at most `left` bytes, which are fewer afterwards.
pub(crate) fn text_within(file: &File, left: &mut u64) -> Result<String, String> {
    let mut bytes = Vec::new();
    let read = open(file)?.take(*left + 1).read_to_end(&mut bytes);
    read.map_err(|problem| not_opened(&said(&problem)))?;
    *left = left.checked_sub(bytes.len() as u64).ok_or_else(too_large)?;
    if is_archive(&bytes) {
        return Err("it is a ZIP file".to_owned());
    }
    decode(bytes).ok_or_else(not_text)
}

/// Reads a file in any supported format. The list of traces is empty if it is something else.
pub(crate) fn read_file(file: &File, context: Context) -> Result<Content, String> {
    let bytes = size_of(file);
    let mut from = BufReader::with_capacity(START, open(file)?);
    let start = from
        .fill_buf()
        .map_err(|problem| not_opened(&said(&problem)))?;
    if is_archive(start) {
        return read_archive(open(file)?, context);
    }
    if is_utf16(start) {
        let _room = make_room(bytes);
        let text = text_of(file)?;
        return Ok(Content {
            traces: formats::read(&text, context).map_err(|problem| problem.to_string())?,
            sha256: hex(Sha256::new_with_prefix(&text)),
        });
    }
    let mut room = Some(make_room(bytes));
    let mut lines = Lines::new(from, bytes, LARGEST);
    let traces = lines.read(context, || room = None)?;
    Ok(Content {
        traces,
        sha256: hex(lines.sha256),
    })
}

fn read_archive(file: std::fs::File, context: Context) -> Result<Content, String> {
    let mut archive = Archive::open(file)?;
    let traces = formats::from_archive(&mut archive, context);
    Ok(Content {
        traces: traces.map_err(|problem| problem.to_string())?,
        sha256: hex(archive.sha256),
    })
}

/// Reads the numbered events of one run, each from a file of its own.
pub(crate) fn read_event_files(
    files: &[(usize, File)],
    context: Context,
) -> Result<Content, String> {
    let _room = make_room(files.iter().map(|(_, file)| size_of(file)).sum());
    let mut left = LARGEST;
    let mut sha256 = Sha256::new();
    let events = files.iter().enumerate().map(|(expected, (number, file))| {
        if *number > expected {
            return Err(format!("its event {expected} is missing"));
        }
        if *number < expected {
            return Err(format!("two of its files hold the event {number}"));
        }
        let text = text_within(file, &mut left)?;
        sha256.update(&text);
        parse_json(&text).ok_or_else(|| format!("its event {number} is not valid JSON"))
    });
    let events: Vec<_> = events.collect::<Result<_, _>>()?;
    Ok(Content {
        traces: vec![read_events(&events, context)],
        sha256: hex(sha256),
    })
}

fn hex(sha256: Sha256) -> String {
    format!("{:x}", sha256.finalize())
}

/// The lines of a file, which are read one after the other.
struct Lines<R> {
    from: R,
    /// How many bytes there are, as far as that is known.
    size: u64,
    /// How many lines were read.
    number: usize,
    /// Lines that were read already and come next.
    ahead: VecDeque<Result<Line, TraceError>>,
    /// How many bytes can still be read, or the most that a line can have if only one is kept.
    left: u64,
    one_at_a_time: bool,
    sha256: Sha256,
    /// Why nothing more could be read.
    problem: Option<String>,
}

impl<R: BufRead> Lines<R> {
    fn new(mut from: R, size: u64, left: u64) -> Self {
        const MARK: &[u8] = b"\xEF\xBB\xBF";
        if from.fill_buf().is_ok_and(|start| start.starts_with(MARK)) {
            from.consume(MARK.len());
        }
        Self {
            from,
            size,
            number: 0,
            ahead: VecDeque::new(),
            left,
            one_at_a_time: false,
            sha256: Sha256::new(),
            problem: None,
        }
    }

    /// Reads everything. `by_line` is called if the lines need not be kept together.
    fn read(&mut self, context: Context, by_line: impl FnOnce()) -> Result<Vec<Trace>, String> {
        let traces = self.traces(context, by_line);
        match self.problem.take() {
            Some(problem) => Err(problem),
            None => traces.map_err(|problem| problem.to_string()),
        }
    }

    fn traces(
        &mut self,
        context: Context,
        by_line: impl FnOnce(),
    ) -> Result<Vec<Trace>, TraceError> {
        let Some((number, text)) = self.line() else {
            return formats::from_lines(Start::default(), std::iter::empty(), context);
        };
        let Some(value) = parse_json(&text) else {
            // Then a value can go over several lines.
            let whole = self.rest(text).unwrap_or_default();
            return match parse_json(&whole) {
                Some(value) => read_value(value, context),
                None => {
                    let mut lines = parse_lines(&whole, number);
                    formats::from_lines(Start::of(&mut lines), lines, context)
                }
            };
        };
        let Some(second) = self.next() else {
            return read_value(value, context);
        };
        self.ahead = VecDeque::from([Ok((number, value)), second]);
        let start = Start::of(self);
        if start.stands_alone() {
            self.one_at_a_time = true;
            by_line();
        }
        formats::from_lines(start, self, context)
    }

    /// The next line that holds something, and its number.
    fn line(&mut self) -> Option<(usize, String)> {
        loop {
            let mut bytes = Vec::new();
            let mut from = self.from.by_ref().take(self.left + 1);
            let read = from.read_until(b'\n', &mut bytes);
            let text = self.text(read, bytes, 0)?;
            self.number += 1;
            if text.is_empty() {
                return None;
            }
            if !text.trim().is_empty() {
                return Some((self.number, text));
            }
        }
    }

    /// Adds everything that is left to the text of the first line.
    fn rest(&mut self, first: String) -> Option<String> {
        let mut bytes = first.into_bytes();
        let start = bytes.len();
        bytes.reserve_exact(self.size.min(self.left) as usize);
        let read = self
            .from
            .by_ref()
            .take(self.left + 1)
            .read_to_end(&mut bytes);
        self.text(read, bytes, start)
    }

    /// The text in `bytes`, of which those before `start` were counted before.
    fn text(&mut self, read: io::Result<usize>, bytes: Vec<u8>, start: usize) -> Option<String> {
        let size = (bytes.len() - start) as u64;
        let text = match read {
            Err(problem) => Err(not_opened(&said(&problem))),
            Ok(_) if size > self.left => Err(too_large()),
            Ok(_) => {
                self.sha256.update(&bytes[start..]);
                String::from_utf8(bytes).map_err(|_| not_text())
            }
        };
        if !self.one_at_a_time {
            self.left = self.left.saturating_sub(size);
        }
        text.map_err(|problem| self.problem = Some(problem)).ok()
    }
}

impl<R: BufRead> Iterator for Lines<R> {
    type Item = Result<Line, TraceError>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(line) = self.ahead.pop_front() {
            return Some(line);
        }
        if self.problem.is_some() {
            return None;
        }
        let (number, text) = self.line()?;
        Some(parse_line(number, &text))
    }
}

/// The first lines of a file that hold something.
pub(crate) fn first_lines(path: &Path) -> io::Result<Vec<String>> {
    let mut file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    let mut more = START as u64;
    loop {
        let read = file.by_ref().take(more).read_to_end(&mut bytes)?;
        let is_whole = (read as u64) < more;
        let text = decode_start(&bytes);
        // The last line can go on in what was not read.
        let end = if is_whole {
            text.len()
        } else {
            text.rfind('\n').unwrap_or(0)
        };
        let lines = text[..end].lines().filter(|line| !line.trim().is_empty());
        let lines: Vec<String> = lines.take(LOOKED_AT).map(str::to_owned).collect();
        let is_enough = lines.len() == LOOKED_AT || bytes.len() as u64 > LARGEST;
        if is_whole || is_enough {
            return Ok(lines);
        }
        more = 4 * bytes.len() as u64;
    }
}

#[cfg(test)]
mod tests {
    use halbrand_anor::sha256_hex;
    use proptest::prelude::*;

    use super::{too_large, Lines};
    use crate::formats;
    use crate::tools::ToolMap;
    use crate::trace::{Context, Trace};

    const OWN: &str = r#"{"harness": "h", "agent": "a", "task": "t", "action": "read"}"#;
    const ROW: &str = r#"{"instance_id": "1", "history": [{"action": "x"}]}"#;
    const LOG: &str = r#"{"type": "session_meta", "payload": {}}"#;

    /// The traces, the checksum, and whether the lines were read one at a time.
    fn read(text: &[u8], left: u64) -> Result<(Vec<Trace>, String, bool), String> {
        let tools = ToolMap::default();
        let context = Context {
            tools: &tools,
            harness: None,
        };
        let mut lines = Lines::new(text, text.len() as u64, left);
        let mut by_line = false;
        let traces = lines.read(context, || by_line = true)?;
        Ok((traces, super::hex(lines.sha256), by_line))
    }

    fn problem(text: &str, left: usize) -> Option<String> {
        read(text.as_bytes(), left as u64).err()
    }

    #[test]
    fn a_file_can_be_larger_than_the_limit_if_its_lines_are_not() {
        for line in [OWN, ROW] {
            let text = [line; 50].join("\n");
            // The first lines are read before it is known that they stand for themselves.
            let left = 12 * line.len();
            let (traces, _, by_line) = read(text.as_bytes(), left as u64).unwrap();
            assert_eq!(traces.len(), if line == OWN { 1 } else { 50 });
            assert!(by_line);
            let long = format!("{text}\n{}", " ".repeat(left + 1));
            assert_eq!(problem(&long, left), Some(too_large()));
        }
    }

    #[test]
    fn what_must_be_held_together_has_a_limit() {
        let log = [LOG; 50].join("\n");
        let over_lines = OWN.replace(", ", ",\n");
        for text in [&log, &over_lines, OWN, &OWN[1..]] {
            assert_ne!(problem(text, text.len()), Some(too_large()));
            assert_eq!(problem(text, text.len() - 1), Some(too_large()));
        }
        assert!(!read(log.as_bytes(), 10_000).unwrap().2);
    }

    #[test]
    fn bytes_that_are_no_text_are_a_problem_wherever_they_are() {
        for start in ["", OWN, LOG, "{\n", "x\n"] {
            let bytes = [start.as_bytes(), b"\n\xFF\n"].concat();
            assert_eq!(read(&bytes, 1000).unwrap_err(), super::not_text());
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1000))]

        /// Reading a file line by line gives the same as reading its whole text at once.
        #[test]
        fn a_file_says_the_same_as_its_text(
            parts in prop::collection::vec(
                prop::sample::select(vec![
                    OWN, OWN, ROW, LOG, "\n", "\n", "\n", "\r\n", " ", "{", "}", "[", "]", ",", "1",
                    "NaN", "\"a", r#"{"harness": "h"}"#, r#"{"role": "assistant"}"#,
                    r#"{"messages": []}"#, "{\"messages\":\n[]}",
                ]),
                0..14,
            ),
            mark in any::<bool>(),
        ) {
            let text = parts.concat();
            let tools = ToolMap::default();
            let context = Context { tools: &tools, harness: None };
            let expected = formats::read(&text, context).map_err(|problem| problem.to_string());
            let start = if mark { "\u{feff}" } else { "" };
            let found = read(format!("{start}{text}").as_bytes(), 1 << 20);
            if let Ok((_, sha256, _)) = &found {
                prop_assert_eq!(sha256, &sha256_hex(text.as_bytes()));
            }
            prop_assert_eq!(found.map(|(traces, ..)| traces), expected);
        }
    }
}
