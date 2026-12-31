//! Unpacks ZIP files, with a limit on how much comes out.

use std::collections::BTreeMap;
use std::io::{BufReader, Read};
use std::ops::Bound;

use flate2::read::DeflateDecoder;
use rawzip::{CompressionMethod, FileReader, ZipArchive, ZipArchiveEntryWayfinder};
use ruzstd::decoding::StreamingDecoder;
use sha2::{Digest as _, Sha256};

use crate::room::shared_room;

/// How many times larger than the file its parts can be. Text of agents gets about 10 times
/// smaller, or 100 times if it repeats itself.
const MOST_PACKED: u64 = 1000;
/// What the parts of any file can hold together.
const LEAST_UNPACKED: u64 = 1 << 30;

/// The most bytes that the name and the other details before a part can have.
const LONGEST_HEADER: usize = 1 << 17;

/// Whether a file that starts with these bytes is a ZIP file.
pub(crate) fn is_archive(start: &[u8]) -> bool {
    // The second one is a file without parts.
    start.starts_with(b"PK\x03\x04") || start.starts_with(b"PK\x05\x06")
}

/// A ZIP file whose parts are read one by one.
pub(crate) struct Archive {
    file: ZipArchive<FileReader>,
    parts: BTreeMap<String, Part>,
    /// How many bytes can still be unpacked.
    left: u64,
    /// The checksum of all parts that were read.
    pub sha256: Sha256,
}

struct Part {
    place: ZipArchiveEntryWayfinder,
    method: CompressionMethod,
    is_encrypted: bool,
}

impl Archive {
    pub(crate) fn open(file: std::fs::File) -> Result<Self, String> {
        let damaged = |problem: rawzip::Error| format!("it is a damaged ZIP file ({problem})");
        let size = file.metadata().map_or(0, |data| data.len());
        let mut buffer = vec![0; rawzip::RECOMMENDED_BUFFER_SIZE];
        let file = ZipArchive::from_file(file, &mut buffer).map_err(damaged)?;
        let mut parts = BTreeMap::new();
        let mut count = 0;
        let mut header = vec![0; LONGEST_HEADER];
        let mut entries = file.entries(&mut buffer);
        while let Some(entry) = entries.next_entry().map_err(damaged)? {
            count += 1;
            // If a name is there twice, the later part replaced the earlier one.
            let name = String::from_utf8_lossy(entry.file_path().as_bytes()).into_owned();
            let content = file.get_entry(entry.wayfinder());
            let content = content.and_then(|content| content.local_header(&mut header));
            // Otherwise a sample with a damaged name would be missing without a word.
            if content.is_ok_and(|c| c.file_path().as_bytes() != entry.file_path().as_bytes()) {
                return Err(format!(
                    "it is a damaged ZIP file (its part {name} has two names)"
                ));
            }
            let part = Part {
                place: entry.wayfinder(),
                method: entry.compression_method(),
                is_encrypted: entry.flags().is_encrypted(),
            };
            parts.insert(name, part);
        }
        if count != file.entries_hint() {
            return Err("it is a damaged ZIP file (its list of parts is not complete)".to_owned());
        }
        Ok(Self {
            file,
            parts,
            left: LEAST_UNPACKED.saturating_add(size.saturating_mul(MOST_PACKED)),
            sha256: Sha256::new(),
        })
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.parts.contains_key(name)
    }

    /// The names of all parts that start like this.
    pub(crate) fn names(&self, start: &str) -> Vec<String> {
        let from = (Bound::Included(start), Bound::Unbounded);
        let names = self.parts.range::<str, _>(from).map(|(name, _)| name);
        names
            .take_while(|name| name.starts_with(start))
            .cloned()
            .collect()
    }

    /// Hands the text of one part to `read`, or says why there is none.
    pub(crate) fn read<T>(
        &mut self,
        name: &str,
        read: impl FnOnce(&str) -> T,
    ) -> Result<T, String> {
        let part = self.parts.get(name).ok_or("it is missing")?;
        let size = part.place.uncompressed_size_hint();
        let left = self.left.checked_sub(size);
        self.left = left.ok_or("the file holds far more than its size allows")?;
        let held = shared_room().read(size, || Ok([self.unpack(part)?]))?;
        let [text] = &held.value;
        self.sha256.update(text);
        Ok(read(text))
    }

    fn unpack(&self, part: &Part) -> Result<String, String> {
        if part.is_encrypted {
            return Err("it is encrypted".to_owned());
        }
        let entry = self.file.get_entry(part.place);
        let entry = entry.map_err(|problem| problem.to_string())?;
        let packed = BufReader::new(entry.reader());
        let unpacked: Box<dyn Read> = match part.method {
            CompressionMethod::STORE => Box::new(packed),
            CompressionMethod::DEFLATE => Box::new(DeflateDecoder::new(packed)),
            CompressionMethod::ZSTD => {
                let decoder = StreamingDecoder::new(packed);
                Box::new(decoder.map_err(|problem| problem.to_string())?)
            }
            other => {
                let name = other.name().unwrap_or("unknown");
                return Err(format!(
                    "it is packed in a way that Halbrand does not know ({name})"
                ));
            }
        };
        // This also stops as soon as more comes out than the list of parts says.
        let mut unpacked = entry.verifying_reader(unpacked);
        let mut bytes = Vec::new();
        let read = unpacked.read_to_end(&mut bytes);
        read.map_err(|problem| problem.to_string())?;
        String::from_utf8(bytes).map_err(|_| "it is not text in UTF-8".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use rawzip::ZipArchiveWriter;

    use super::Archive;
    use crate::room::{waits, FREE};

    fn archive(names: &[&str], text: &str) -> Archive {
        let mut writer = ZipArchiveWriter::new(Vec::new());
        for name in names {
            let (mut entry, config) = writer.new_file(name).start().unwrap();
            let mut content = config.wrap(&mut entry);
            content.write_all(text.as_bytes()).unwrap();
            let (_, descriptor) = content.finish().unwrap();
            entry.finish(descriptor).unwrap();
        }
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&writer.finish().unwrap()).unwrap();
        Archive::open(file).unwrap()
    }

    #[test]
    fn a_large_part_waits_for_room() {
        let text = "x".repeat(usize::try_from(FREE).unwrap() + 1);
        let mut archive = archive(&["a"], &text);
        let read = || archive.read("a", |read| read == text);
        assert_eq!(waits(read), (true, Ok(true)));
    }

    /// Many parts can share the same few bytes, so the size of each one says too little.
    #[test]
    fn a_file_cannot_hold_far_more_than_its_size_allows() {
        let mut archive = archive(&["a", "b", "c"], "12345");
        archive.left = 11;
        assert_eq!(archive.names(""), ["a", "b", "c"]);
        for name in ["a", "b"] {
            assert_eq!(archive.read(name, str::to_owned).unwrap(), "12345");
        }
        let problem = archive.read("c", str::to_owned).unwrap_err();
        assert_eq!(problem, "the file holds far more than its size allows");
        assert_eq!(
            archive.read("d", str::to_owned).unwrap_err(),
            "it is missing"
        );
    }
}
