//! Reads the files of traces without holding more of them than needed.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read as _};
use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};

use crate::archive::{is_archive, Archive};
use crate::formats::{self, Line, Start, LOOKED_AT};
use crate::json::{decode, decode_start, is_utf16, parse_json, parse_line, parse_lines};
use crate::room::{Share, SMALL};
use crate::trace::{read_events, read_value, Context, Trace, TraceError};

/// How many bytes of a file are read at first to find out what it is.
const START: usize = 1 << 16;

/// How a file starts that gzip packed.
const GZIP: &[u8] = b"\x1F\x8B";

/// The first lines of a file are not looked at if they are longer than this together.
const MOST_LOOKED_AT: usize = 64 << 20;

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
fn size_of(file: &File) -> u64 {
    let size = |path: &PathBuf| Some(std::fs::metadata(path).ok()?.len());
    file.as_ref().ok().and_then(size).unwrap_or(0)
}

/// The text of a file, or why there is none.
pub(crate) fn text_of(file: &File) -> Result<String, String> {
    text_within(file, &mut Share::new())
}

/// The text of a file, which counts towards what it shares with others.
pub(crate) fn text_within(file: &File, share: &mut Share) -> Result<String, String> {
    share.expect(size_of(file));
    let mut bytes = Vec::new();
    let read = open(file)?.take(share.text() + 1).read_to_end(&mut bytes);
    read.map_err(|problem| not_opened(&said(&problem)))?;
    if is_archive(&bytes) {
        return Err("it is a ZIP file".to_owned());
    }
    share.spend(&bytes)?;
    decode(bytes).ok_or_else(not_text)
}

/// Reads a file in any supported format. The list of traces is empty if it is something else.
pub(crate) fn read_file(file: &File, context: Context) -> Result<Content, String> {
    let mut from = BufReader::with_capacity(START, open(file)?);
    let start = from
        .fill_buf()
        .map_err(|problem| not_opened(&said(&problem)))?;
    if is_archive(start) {
        return read_archive(open(file)?, context);
    }
    if start.starts_with(GZIP) {
        return Err("it is packed with gzip. Unpack it first".to_owned());
    }
    if is_utf16(start) {
        let mut share = Share::new();
        let text = text_within(file, &mut share)?;
        return Ok(Content {
            traces: formats::read(&text, context).map_err(|problem| problem.to_string())?,
            sha256: hex(Sha256::new_with_prefix(&text)),
        });
    }
    let mut lines = Lines::new(from, size_of(file), Share::new());
    let traces = lines.read(context)?;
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
    let mut share = Share::of(files.iter().map(|(_, file)| size_of(file)).sum());
    let mut sha256 = Sha256::new();
    let events = files.iter().enumerate().map(|(expected, (number, file))| {
        if *number > expected {
            return Err(format!("its event {expected} is missing"));
        }
        if *number < expected {
            return Err(format!("two of its files hold the event {number}"));
        }
        let text = text_within(file, &mut share)?;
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
    /// The most bytes that the file can have, or a line if the lines stand for themselves.
    most: u64,
    /// The share of the file, or of the last line.
    share: Share,
    one_at_a_time: bool,
    sha256: Sha256,
    /// Why nothing more could be read.
    problem: Option<String>,
}

impl<R: BufRead> Lines<R> {
    fn new(mut from: R, size: u64, share: Share) -> Self {
        const MARK: &[u8] = b"\xEF\xBB\xBF";
        if from.fill_buf().is_ok_and(|start| start.starts_with(MARK)) {
            from.consume(MARK.len());
        }
        Self {
            from,
            size,
            number: 0,
            ahead: VecDeque::new(),
            most: share.text(),
            share,
            one_at_a_time: false,
            sha256: Sha256::new(),
            problem: None,
        }
    }

    fn read(&mut self, context: Context) -> Result<Vec<Trace>, String> {
        let traces = self.traces(context);
        match self.problem.take() {
            Some(problem) => Err(problem),
            None => traces.map_err(|problem| problem.to_string()),
        }
    }

    fn traces(&mut self, context: Context) -> Result<Vec<Trace>, TraceError> {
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
        self.one_at_a_time = start.stands_alone();
        if !self.one_at_a_time {
            self.share.expect(self.size);
        }
        formats::from_lines(start, self, context)
    }

    /// The next line that holds something, and its number.
    fn line(&mut self) -> Option<(usize, String)> {
        loop {
            if self.one_at_a_time {
                self.share = Share::with_most(self.most);
            }
            let read = self.bytes_of_line();
            let text = self.text(read, 0)?;
            self.number += 1;
            if text.is_empty() {
                return None;
            }
            if !text.trim().is_empty() {
                return Some((self.number, text));
            }
        }
    }

    /// Reads up to the end of the line. A long one waits for more room each time that it goes on.
    fn bytes_of_line(&mut self) -> io::Result<Vec<u8>> {
        let most = self.share.text() + 1;
        let mut end = most.min(SMALL);
        let mut bytes = Vec::new();
        loop {
            let wanted = end - bytes.len() as u64;
            let mut from = self.from.by_ref().take(wanted);
            let read = from.read_until(b'\n', &mut bytes)? as u64;
            if read < wanted || bytes.ends_with(b"\n") || end == most {
                return Ok(bytes);
            }
            end = most.min(8 * end);
            self.share.expect(end.min(self.size));
        }
    }

    /// Adds everything that is left to the text of the first line.
    fn rest(&mut self, first: String) -> Option<String> {
        self.share.expect(self.size);
        let mut bytes = first.into_bytes();
        let start = bytes.len();
        bytes.reserve_exact(self.size.min(self.share.text()) as usize);
        let read = self
            .from
            .by_ref()
            .take(self.share.text() + 1)
            .read_to_end(&mut bytes);
        self.text(read.map(|_| bytes), start)
    }

    /// The text in these bytes, of which those before `start` were counted before.
    fn text(&mut self, bytes: io::Result<Vec<u8>>, start: usize) -> Option<String> {
        let bytes = bytes.map_err(|problem| not_opened(&said(&problem)));
        let text = bytes.and_then(|bytes| {
            self.share.spend(&bytes[start..])?;
            self.sha256.update(&bytes[start..]);
            String::from_utf8(bytes).map_err(|_| not_text())
        });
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

/// What the first bytes of a file look like.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Look {
    /// An object, a list of them, or a ZIP file, which can hold some.
    Json,
    /// A file that gzip packed.
    Packed,
    Other,
}

pub(crate) fn look_at(path: &Path) -> Look {
    let mut start = Vec::new();
    let read =
        std::fs::File::open(path).map(|file| file.take(START as u64).read_to_end(&mut start));
    if !matches!(read, Ok(Ok(_))) {
        return Look::Other;
    }
    if start.starts_with(GZIP) {
        return Look::Packed;
    }
    let text = decode_start(&start);
    let text = text.trim_start();
    let entry = text.strip_prefix('[').map_or(text, str::trim_start);
    let is_object = |after: &str| after.trim_start().starts_with('"');
    if is_archive(&start) || entry.strip_prefix('{').is_some_and(is_object) {
        Look::Json
    } else {
        Look::Other
    }
}

/// Whether the first lines of a file show that it is in the format of Halbrand, even if something
/// is wrong with it.
pub(crate) fn is_own_file(path: &Path) -> bool {
    let mut share = Share::new();
    let lines = first_lines(path, &mut share).unwrap_or_default();
    let values = lines.iter().map_while(|line| {
        share.spend(line.as_bytes()).ok()?;
        Some(parse_json(line))
    });
    formats::is_own(values.flatten(), 2)
}

/// The first lines of a file that hold something.
fn first_lines(path: &Path, share: &mut Share) -> io::Result<Vec<String>> {
    let mut file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    let mut more = START as u64;
    loop {
        share.expect(bytes.len() as u64 + more);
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
        let is_enough = lines.len() == LOOKED_AT || bytes.len() > MOST_LOOKED_AT;
        if is_whole || is_enough {
            return Ok(lines);
        }
        more = 4 * bytes.len() as u64;
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, BufReader, Read};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::Duration;

    use halbrand_anor::sha256_hex;
    use proptest::prelude::*;

    use super::Lines;
    use crate::formats;
    use crate::room::{too_large, Share};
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
        let size = text.len() as u64;
        let mut lines = Lines::new(text, size, Share::with_most(left));
        let traces = lines.read(context)?;
        Ok((traces, super::hex(lines.sha256), lines.one_at_a_time))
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

    /// Reads while something else has all the room, and has a look before it gives the room back.
    fn while_full<T: Send, S>(
        read: impl FnOnce() -> T + Send,
        look: impl Fn() -> S,
    ) -> (bool, S, T) {
        let all = Share::of(u64::MAX);
        thread::scope(|scope| {
            let reader = scope.spawn(read);
            thread::sleep(Duration::from_millis(100));
            let (waits, seen) = (!reader.is_finished(), look());
            drop(all);
            (waits, seen, reader.join().unwrap())
        })
    }

    #[test]
    fn what_is_read_in_one_piece_waits_for_room() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str, text: &[u8]| {
            let path = folder.path().join(name);
            std::fs::write(&path, text).unwrap();
            path
        };
        let tools = ToolMap::default();
        let context = Context {
            tools: &tools,
            harness: None,
        };
        let utf16: Vec<u8> = "\u{feff}[]"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let log = [LOG; 3].join("\n");
        for (name, text) in [
            ("log", log.as_bytes()),
            ("over lines", b"[\n]"),
            ("utf-16", &utf16),
        ] {
            let path = Ok(file(name, text));
            let read = || super::read_file(&path, context).is_ok();
            assert_eq!(while_full(read, || ()), (true, (), true), "{name}");
        }
        let path = file("own", OWN.as_bytes());
        let text = || super::text_of(&Ok(path.clone()));
        assert_eq!(while_full(text, || ()), (true, (), Ok(OWN.to_owned())));
        let is_own = || super::is_own_file(&path);
        assert_eq!(while_full(is_own, || ()), (true, (), true));
    }

    /// Counts what is taken from a text.
    struct Counted<'a>(&'a [u8], &'a AtomicUsize);

    impl Read for Counted<'_> {
        fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
            let read = self.0.read(into)?;
            self.1.fetch_add(read, Ordering::SeqCst);
            Ok(read)
        }
    }

    #[test]
    fn a_long_line_is_not_read_before_there_is_room() {
        let line = OWN.replace("read", &"x".repeat(3 << 20));
        let text = [OWN, OWN, &line].join("\n");
        let taken = AtomicUsize::new(0);
        let from = BufReader::new(Counted(text.as_bytes(), &taken));
        let mut lines = Lines::new(from, text.len() as u64, Share::new());
        assert!(lines.next().is_some() && lines.next().is_some());
        lines.one_at_a_time = true;
        let before = || taken.load(Ordering::SeqCst);
        let (waits, before, line) = while_full(|| lines.next(), before);
        assert!(waits && before <= (1 << 20) + (1 << 14), "{before}");
        assert_eq!(line.unwrap().unwrap().0, 3);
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
