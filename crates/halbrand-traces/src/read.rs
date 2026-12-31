//! Reads the files of traces without holding more of them than needed.

use std::io::{self, BufRead, BufReader, Read as _, Seek};
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::archive::{is_archive, Archive};
use crate::formats::{self, is_export_start, is_own, refuse_binary, Kind};
use crate::json::{decode, decode_start, is_utf16, parse_json, parse_line, parse_lines};
use crate::room::{shared_room, Held, Room, LARGEST};
use crate::trace::{read_events, Context, Trace, TraceError};

/// How many bytes of a file are read at first to find out what it is.
const START: usize = 1 << 16;

/// How files start that gzip, zstd, xz or bzip2 packed.
const PACKED: [&[u8]; 4] = [b"\x1F\x8B", b"\x28\xB5\x2F\xFD", b"\xFD7zXZ\0", b"BZh"];

/// A file, or why it cannot be opened.
pub(crate) type File = Result<PathBuf, String>;

/// What one or more files say, with the checksum of their text if there are traces in it.
#[derive(Default)]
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

fn not_read(problem: &io::Error) -> String {
    not_opened(&said(problem))
}

fn not_text() -> String {
    "it is not text in UTF-8 or UTF-16".to_owned()
}

fn packed() -> String {
    "it is packed. Unpack it first".to_owned()
}

fn is_packed(start: &[u8]) -> bool {
    PACKED.iter().any(|mark| start.starts_with(mark))
}

fn open(file: &File) -> Result<BufReader<std::fs::File>, String> {
    let path = file.as_ref().map_err(|reason| not_opened(reason))?;
    let file = std::fs::File::open(path).map_err(|problem| not_read(&problem))?;
    Ok(BufReader::with_capacity(START, file))
}

/// How large a file is. One that cannot be opened needs no room.
fn size_of(file: &File) -> u64 {
    let size = |path: &PathBuf| Some(std::fs::metadata(path).ok()?.len());
    file.as_ref().ok().and_then(size).unwrap_or(0)
}

/// A list that takes so many bytes without growing. A growing one needs twice the memory.
fn with_room_for(size: u64) -> Vec<u8> {
    Vec::with_capacity(usize::try_from(size).unwrap_or_default())
}

/// The text of a file, or why there is none.
pub(crate) fn text_of(file: &File) -> Result<String, String> {
    // A file that is larger than this is refused afterwards.
    let most = LARGEST + 1;
    let mut bytes = with_room_for(size_of(file).min(most));
    let read = open(file)?.take(most).read_to_end(&mut bytes);
    read.map_err(|problem| not_read(&problem))?;
    if is_archive(&bytes) {
        return Err("it is a ZIP file".to_owned());
    }
    if is_packed(&bytes) {
        return Err(packed());
    }
    decode(bytes).ok_or_else(not_text)
}

/// The text of a file, once there is room for it.
pub(crate) fn text_in<'a>(room: &'a Room, file: &File) -> Result<Held<'a, [String; 1]>, String> {
    room.read(size_of(file), || Ok([text_of(file)?]))
}

/// The texts of files that are needed together. `in_file` says of a problem which file has it, by
/// the place of the file in the list.
pub(crate) fn texts_of(
    files: &[&File],
    in_file: impl Fn(usize, String) -> String,
) -> Result<Held<'static, Vec<String>>, String> {
    let size = files.iter().map(|file| size_of(file)).sum();
    let text = |(at, file): (usize, &&File)| text_of(file).map_err(|problem| in_file(at, problem));
    shared_room().read(size, || files.iter().enumerate().map(text).collect())
}

/// Reads a file in any supported format. The list of traces is empty if it is something else.
pub(crate) fn read_file(file: &File, context: Context) -> Result<Content, TraceError> {
    read_within(shared_room(), file, context)
}

fn read_within(room: &Room, file: &File, context: Context) -> Result<Content, TraceError> {
    let mut from = open(file)?;
    let start = from.fill_buf().map_err(|problem| not_read(&problem))?;
    if is_archive(start) {
        return read_archive(from.into_inner(), context);
    }
    if is_packed(start) {
        return Err(packed().into());
    }
    refuse_binary(start)?;
    if !is_utf16(start) {
        match kind_of_lines(from, room)? {
            Kind::Nothing => return Ok(Content::default()),
            Kind::Alone(kind) => {
                let mut lines = Lines::new(open(file)?, room);
                return Ok(Content {
                    traces: kind.read(&mut lines, context)?,
                    sha256: hex(lines.sha256),
                });
            }
            Kind::Together => {}
        }
    }
    let held = text_in(room, file)?;
    let [text] = &held.value;
    Ok(Content {
        traces: formats::read(text, context)?,
        sha256: hex(Sha256::new_with_prefix(text)),
    })
}

fn read_archive(file: std::fs::File, context: Context) -> Result<Content, TraceError> {
    let mut archive = Archive::open(file)?;
    Ok(Content {
        traces: formats::from_archive(&mut archive, context)?,
        sha256: hex(archive.sha256),
    })
}

/// Reads the numbered events of one run, each from a file of its own.
pub(crate) fn read_event_files(
    files: &[(usize, File)],
    context: Context,
) -> Result<Content, TraceError> {
    for (expected, (number, _)) in files.iter().enumerate() {
        if *number > expected {
            return Err(format!("its event {expected} is missing").into());
        }
        if *number < expected {
            return Err(format!("two of its files hold the event {number}").into());
        }
    }
    let files: Vec<&File> = files.iter().map(|(_, file)| file).collect();
    let texts = texts_of(&files, |number, problem| {
        format!("its event {number} cannot be read: {problem}")
    })?;
    let mut sha256 = Sha256::new();
    let events = texts.value.iter().enumerate().map(|(number, text)| {
        sha256.update(text);
        parse_json(text).ok_or_else(|| format!("its event {number} is not valid JSON"))
    });
    let events: Vec<_> = events.collect::<Result<_, String>>()?;
    Ok(Content {
        traces: vec![read_events(&events, context)],
        sha256: hex(sha256),
    })
}

/// Reads the parts of an export of OpenTelemetry by their names. The spans of one run can be in
/// several of them.
pub(crate) fn read_export_files(
    files: &[(String, File)],
    context: Context,
) -> Result<Content, TraceError> {
    let in_part = |at: usize, problem: String| TraceError::Part {
        part: files[at].0.clone(),
        problem,
    };
    let parts: Vec<&File> = files.iter().map(|(_, file)| file).collect();
    let texts = texts_of(&parts, |at, problem| in_part(at, problem).to_string())?;
    let mut sha256 = Sha256::new();
    let mut exports = Vec::new();
    for (at, text) in texts.value.iter().enumerate() {
        sha256.update(text);
        let values = formats::values(text);
        exports.extend(values.map_err(|problem| in_part(at, problem.to_string()))?);
    }
    Ok(Content {
        traces: formats::read_exports(&exports, context)?,
        sha256: hex(sha256),
    })
}

fn hex(sha256: Sha256) -> String {
    format!("{:x}", sha256.finalize())
}

/// What the first lines of a file show. If it has only one, or if a value goes over several, all of
/// it has to be read together.
fn kind_of_lines(mut from: impl BufRead + Seek, room: &Room) -> Result<Kind, TraceError> {
    let mut has_lines = || {
        from.skip_until(b'\n')?;
        let has_lines = !from.fill_buf()?.is_empty();
        from.rewind()?;
        Ok(has_lines)
    };
    if !has_lines().map_err(|problem| not_read(&problem))? {
        return Ok(Kind::Together);
    }
    let mut lines = Lines::new(from, room).peekable();
    // A value over several lines can hold lines that look like those of another format.
    if let Some(Err(TraceError::LineNotJson { .. })) = lines.peek() {
        return Ok(Kind::Together);
    }
    match Kind::of(lines) {
        Err(TraceError::NotJson) => Ok(Kind::Together),
        kind => kind,
    }
}

/// The lines of a file that hold something, each of which is read once there is room for it.
struct Lines<'a, R> {
    from: R,
    room: &'a Room,
    /// How many lines were read.
    number: usize,
    sha256: Sha256,
}

impl<'a, R: BufRead + Seek> Lines<'a, R> {
    fn new(mut from: R, room: &'a Room) -> Self {
        const MARK: &[u8] = b"\xEF\xBB\xBF";
        if from.fill_buf().is_ok_and(|start| start.starts_with(MARK)) {
            from.consume(MARK.len());
        }
        Self {
            from,
            room,
            number: 0,
            sha256: Sha256::new(),
        }
    }

    /// The next line, or nothing at the end of the file.
    fn line(&mut self) -> Result<Option<Held<'a, [String; 1]>>, String> {
        let size = self.from.skip_until(b'\n');
        let size = size.map_err(|problem| not_read(&problem))? as u64;
        if size == 0 {
            return Ok(None);
        }
        let mut read = || {
            let mut bytes = with_room_for(size);
            self.from.seek_relative(-size.cast_signed())?;
            self.from.by_ref().take(size).read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        let line = self.room.read(size, || {
            let bytes = read().map_err(|problem| not_read(&problem))?;
            Ok([String::from_utf8(bytes).map_err(|_| not_text())?])
        });
        line.map(Some)
    }
}

impl<'a, R: BufRead + Seek> Iterator for Lines<'a, R> {
    type Item = Result<(usize, Held<'a, Value>), TraceError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let line = match self.line() {
                Ok(line) => line?,
                Err(problem) => return Some(Err(problem.into())),
            };
            self.number += 1;
            let [text] = &line.value;
            self.sha256.update(text);
            if !text.trim().is_empty() {
                let number = self.number;
                let line = line.try_map(|[text]| Ok(parse_line(number, &text)?.1));
                return Some(line.map(|line| (number, line)));
            }
        }
    }
}

/// What the first bytes of a file look like.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Look {
    /// An object, a list of them, or a ZIP file, which can hold some.
    Json,
    /// The same in a file of OpenTelemetry, which can be one of several.
    Export,
    /// A packed file, which can hold anything.
    Packed,
    /// An empty file, or one that cannot be opened.
    Nothing,
    Other,
}

pub(crate) fn look_at(path: &Path) -> Look {
    let mut start = Vec::new();
    let read =
        std::fs::File::open(path).map(|file| file.take(START as u64).read_to_end(&mut start));
    if !matches!(read, Ok(Ok(1..))) {
        return Look::Nothing;
    }
    if is_packed(&start) {
        return Look::Packed;
    }
    let text = decode_start(&start);
    if is_export_start(&text) {
        return Look::Export;
    }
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
    let file = Ok(path.to_owned());
    let Ok(mut from) = open(&file) else {
        return false;
    };
    if from.fill_buf().is_ok_and(is_utf16) {
        return text_in(shared_room(), &file).is_ok_and(|held| {
            let [text] = &held.value;
            is_own(parse_lines(text, 1))
        });
    }
    is_own(Lines::new(from, shared_room()))
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;
    use std::{env, thread};

    use halbrand_anor::sha256_hex;
    use peak_alloc::PeakAlloc;
    use proptest::prelude::*;
    use serde_json::Value;
    use tempfile::NamedTempFile;

    use super::{
        is_own_file, open, read_event_files, read_export_files, read_within, text_in, text_of,
        Content, File, Lines,
    };
    use crate::formats;
    use crate::json::parse_json;
    use crate::room::{memory_of, shared_room, too_large, waits, Room, FREE};
    use crate::tools::ToolMap;
    use crate::trace::{Context, Trace, TraceError};

    #[global_allocator]
    static MEMORY: PeakAlloc = PeakAlloc;

    /// Runs a test in a process of its own, where no other test needs memory at the same time.
    /// `false` if this is that process.
    fn passed_alone(test: &str) -> bool {
        const IS_ALONE: &str = "HALBRAND_TEST_IS_ALONE";
        if env::var_os(IS_ALONE).is_some() {
            return false;
        }
        let mut program = Command::new(env::current_exe().unwrap());
        let program = program.args(["--exact", test]).env(IS_ALONE, "1");
        let done = program.output().unwrap();
        let said = String::from_utf8_lossy(&done.stdout);
        // If no test has this name, the program succeeds too.
        assert!(
            done.status.success() && said.contains(" 1 passed"),
            "{said}"
        );
        true
    }

    /// The most memory that this needs, if nothing else runs in this process.
    fn peak_of(read: impl FnOnce()) -> u64 {
        let before = MEMORY.current_usage();
        MEMORY.reset_peak_usage();
        read();
        MEMORY.peak_usage().saturating_sub(before) as u64
    }

    const OWN: &str = r#"{"harness": "h", "agent": "a", "task": "t", "action": "read"}"#;
    const ROW: &str = r#"{"instance_id": "1", "history": [{"action": "x"}]}"#;
    const LIST: &str = r#"[{"role": "assistant", "content": "x"}]"#;
    const LOG: &str = r#"{"type": "session_meta", "payload": {}}"#;

    fn file(bytes: &[u8]) -> (NamedTempFile, File) {
        let file = NamedTempFile::new().unwrap();
        std::fs::write(&file, bytes).unwrap();
        let path = file.path().to_owned();
        (file, Ok(path))
    }

    fn read(room: &Room, file: &File) -> Result<Content, TraceError> {
        let tools = ToolMap::default();
        let harness = None;
        let tools = &tools;
        read_within(room, file, Context { tools, harness })
    }

    /// The traces in a text, if so many bytes can be read in one piece.
    fn traces(text: &[u8], largest: usize) -> Result<Vec<Trace>, String> {
        let (_kept, file) = file(text);
        let content = read(&Room::new(largest as u64), &file);
        Ok(content.map_err(|problem| problem.to_string())?.traces)
    }

    #[test]
    fn a_file_can_be_larger_than_the_limit_if_its_lines_are_not() {
        for (line, runs) in [(OWN, 1), (ROW, 50)] {
            let text = [line; 50].join("\n");
            let largest = line.len() + 1;
            let read = traces(text.as_bytes(), largest).unwrap();
            assert_eq!(read.len(), runs);
            assert_eq!(traces(text.as_bytes(), largest - 1), Err(too_large()));
            let long = format!("{text}\n{}", " ".repeat(largest + 1));
            assert_eq!(traces(long.as_bytes(), largest), Err(too_large()));
        }
    }

    #[test]
    fn what_must_be_held_together_has_a_limit() {
        let log = [LOG; 50].join("\n");
        let over_lines = OWN.replace(", ", ",\n");
        for text in [&log, &over_lines, OWN, &OWN[1..]] {
            assert_ne!(traces(text.as_bytes(), text.len()), Err(too_large()));
            assert_eq!(
                traces(text.as_bytes(), text.len() - 1),
                Err(too_large()),
                "{text}"
            );
        }
    }

    #[test]
    fn one_value_over_several_lines_is_not_taken_apart() {
        // The only message has the names of a step in the format of Halbrand.
        let call = r#"{"id": "1", "function": {"name": "think", "arguments": "{}"}}"#;
        let more = format!(r#""role": "assistant", "tool_calls": [{call}]"#);
        let message = OWN.replacen('{', &format!("{{{more}, "), 1);
        for text in [
            format!("{{\n\"messages\": [\n{message}\n]}}"),
            format!("[\n{message}\n]"),
        ] {
            let read = traces(text.as_bytes(), text.len()).expect(&text);
            let actions = read[0].actions.as_ref().expect(&text);
            assert_eq!(actions.tools, [(1, "think".to_owned())], "{text}");
        }
    }

    /// One wrong line does not make it another kind of file.
    #[test]
    fn a_broken_first_line_does_not_hide_the_format() {
        let text = format!("{}\n{OWN}\n{OWN}", &OWN[1..]);
        let error = traces(text.as_bytes(), text.len()).unwrap_err();
        assert!(error.contains("line 1"), "{error}");
    }

    #[test]
    fn bytes_that_are_no_text_are_a_problem_wherever_they_are() {
        for start in ["", OWN, LOG, "{\n", "x\n"] {
            let bytes = [start.as_bytes(), b"\n\xFF\n"].concat();
            assert_eq!(traces(&bytes, 1000), Err(super::not_text()));
        }
    }

    #[test]
    fn everything_that_is_read_waits_for_room() {
        let blank = " ".repeat(usize::try_from(FREE).unwrap());
        let utf16 = format!("\u{feff}{OWN}\n{blank}");
        let utf16: Vec<u8> = utf16.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let own = format!("{OWN}{blank}\n{OWN}").into_bytes();
        let log = format!("{LOG}\n{LOG}{blank}").into_bytes();
        let over_lines = format!("[\n{blank}]").into_bytes();
        for bytes in [&own, &log, &over_lines, &utf16] {
            let (_kept, file) = file(bytes);
            assert_eq!(waits(|| read(shared_room(), &file).is_ok()), (true, true));
            assert_eq!(
                waits(|| text_in(shared_room(), &file).is_ok()),
                (true, true)
            );
        }
        for bytes in [&own, &utf16] {
            let (kept, _) = file(bytes);
            let path: &Path = kept.path();
            assert_eq!(waits(|| is_own_file(path)), (true, true));
        }
        let (_kept, event) = file(format!("{{}}{blank}").as_bytes());
        let tools = ToolMap::default();
        let context = Context {
            tools: &tools,
            harness: None,
        };
        let read = || read_event_files(&[(0, event.clone())], context).is_ok();
        assert_eq!(waits(read), (true, true));
        let export = include_str!("../tests/fixtures/otel_convention.json");
        let (_kept, export) = file(format!("{export}{blank}").as_bytes());
        let parts = [("part".to_owned(), export)];
        let read = || read_export_files(&parts, context).is_ok();
        assert_eq!(waits(read), (true, true));
    }

    #[test]
    fn a_text_takes_no_more_memory_than_its_size() {
        let text = "x".repeat(100_000);
        let (_kept, file) = file(text.as_bytes());
        assert_eq!(text_of(&file).unwrap().capacity(), text.len());
        let mut lines = Lines::new(open(&file).unwrap(), shared_room());
        let line = lines.line().unwrap().unwrap();
        assert_eq!(line.value[0].capacity(), text.len());
    }

    /// The values of these need up to 300 times more memory than their text.
    #[test]
    fn several_threads_need_no_more_memory_than_the_room_has() {
        if passed_alone("read::tests::several_threads_need_no_more_memory_than_the_room_has") {
            return;
        }
        let room = Room::new(16 << 20);
        let size = 8 * room.largest;
        for line in ["{\"a\":0}\n", "{\"role\":\"user\"}\n", "[[]]\n", "0\n"] {
            let count = size * 2 / 5 / memory_of(line.as_bytes());
            // Without an object at the start, such a file is not read any further.
            let text = format!("{{}}\n{}", line.repeat(usize::try_from(count).unwrap()));
            let (_kept, file) = file(text.as_bytes());
            let most = peak_of(|| {
                thread::scope(|scope| {
                    for _ in 0..6 {
                        scope.spawn(|| read(&room, &file).is_ok());
                    }
                });
            });
            assert!(most > size / 5 && most < size, "{line}: {most} of {size}");
        }
    }

    #[test]
    fn a_large_text_that_is_damaged_needs_no_memory_for_its_values() {
        if passed_alone("read::tests::a_large_text_that_is_damaged_needs_no_memory_for_its_values")
        {
            return;
        }
        let numbers = "0,".repeat(9 << 20);
        let cut = format!("[{numbers}");
        let of_text = peak_of(|| assert_eq!(parse_json(&cut), None));
        let not_json = Err(TraceError::NotJson.to_string());
        let of_file = peak_of(|| assert_eq!(traces(cut.as_bytes(), 10 * cut.len()), not_json));
        for most in [of_text, of_file] {
            assert!(most < 6 * cut.len() as u64, "{most}");
        }
        // What can be mended is still read.
        let value = parse_json(&format!("[{numbers}NaN]")).unwrap();
        assert_eq!(value.as_array().unwrap().last(), Some(&Value::Null));
    }

    #[test]
    fn a_file_without_objects_is_not_read_to_its_end() {
        let largest = 1000;
        for line in ["0\n", "[{}]\n", "\"{}\"\n"] {
            let rest = format!("{}{}", line.repeat(10), "[".repeat(largest + 1));
            assert_eq!(traces(rest.as_bytes(), largest), Ok(Vec::new()), "{line}");
            // Any of the first lines can show that it may be a trace.
            for start in ["{}\n", "{\n"] {
                let text = format!("{}{start}{rest}", line.repeat(9));
                assert_eq!(traces(text.as_bytes(), largest), Err(too_large()), "{line}");
            }
        }
    }

    #[test]
    fn a_list_on_one_line_is_read_whatever_empty_lines_are_around_it() {
        for text in [
            "LIST",
            "LIST\n",
            "LIST\n\n",
            "\nLIST",
            "\r\n\r\nLIST\r\n \n",
        ] {
            let text = text.replace("LIST", LIST);
            assert_eq!(traces(text.as_bytes(), 1000).unwrap().len(), 1, "{text:?}");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1000))]

        /// Reading a file line by line gives the same as reading its whole text at once.
        #[test]
        fn a_file_says_the_same_as_its_text(
            parts in prop::collection::vec(
                prop::sample::select(vec![
                    OWN, OWN, ROW, LOG, LIST, "\n", "\n", "\n", "\r\n", " ", "{", "}", "[", "]", ",", "1",
                    "NaN", "\"a", r#"{"harness": "h"}"#, r#"{"role": "assistant"}"#,
                    r#"{"messages": []}"#, "{\"messages\":\n[]}", r#"{"resourceSpans": []}"#,
                ]),
                0..14,
            ),
            mark in any::<bool>(),
        ) {
            let text = parts.concat();
            let tools = ToolMap::default();
            let context = Context { tools: &tools, harness: None };
            let expected = formats::read(&text, context);
            let start = if mark { "\u{feff}" } else { "" };
            let (_kept, file) = file(format!("{start}{text}").as_bytes());
            let found = read(&Room::new(1 << 20), &file);
            if let Some(content) = found.as_ref().ok().filter(|content| !content.traces.is_empty()) {
                prop_assert_eq!(&content.sha256, &sha256_hex(text.as_bytes()));
            }
            prop_assert_eq!(found.map(|content| content.traces), expected);
        }
    }
}
