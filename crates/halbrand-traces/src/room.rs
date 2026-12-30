//! Keeps the memory of an import within bounds, whatever the files hold.

use std::sync::{Condvar, Mutex, PoisonError};

/// The most bytes of text that are read in one piece: a whole file, or one line of a file whose
/// lines stand for themselves.
const LARGEST: u64 = 512 << 20;
/// The most memory that the values in one piece can need, and that all threads use at once.
const MEMORY: u64 = LARGEST * PARSED;
/// How many times more memory the values in a text need than the text, at most in most files.
const PARSED: u64 = 8;
/// The values in a text of this size always fit. An object with one field needs about 90 times
/// more memory than its text.
const SMALL: u64 = 8 << 20;

/// All threads share this room, because they share the memory.
static ROOM: Room = Room::new(MEMORY);

/// What one piece of text and its values can still take, and the room that they have. A thread must
/// not hold two of them, because it could wait for the room that it has itself.
pub(crate) struct Share {
    text: u64,
    memory: u64,
    room: Option<Taken<'static>>,
}

impl Share {
    /// Waits until there is room for files that have so many bytes together. Large ones are read
    /// alone.
    pub(crate) fn of(size: u64) -> Self {
        Self {
            room: Some(ROOM.take(size.saturating_mul(PARSED))),
            ..Self::with_most(LARGEST)
        }
    }

    /// The share of something whose size is not known yet. It has no room until it needs some.
    pub(crate) fn with_most(text: u64) -> Self {
        Self {
            text,
            memory: MEMORY,
            room: None,
        }
    }

    /// How many bytes of text can still be read.
    pub(crate) fn text(&self) -> u64 {
        self.text
    }

    /// Counts a text before its values are read, or says that it is too large. If the values need
    /// more room than others, this waits for it.
    pub(crate) fn spend(&mut self, text: &[u8]) -> Result<(), String> {
        let left = |left: u64, needed: u64| left.checked_sub(needed).ok_or_else(too_large);
        self.text = left(self.text, text.len() as u64)?;
        if self.text >= LARGEST - SMALL {
            return Ok(());
        }
        self.memory = left(self.memory, memory_of(text))?;
        let needed = MEMORY - self.memory;
        if self.room.as_ref().is_none_or(|room| room.bytes < needed) {
            // Two threads that wait must not keep what the other one needs.
            self.room = None;
            self.room = Some(ROOM.take(needed));
        }
        Ok(())
    }
}

pub(crate) fn too_large() -> String {
    format!(
        "it holds more in one piece than can be read at once, which is {} MB of text, or less if \
         the text has very many small values. Write one file for each run, or use the .eval file \
         of a log of Inspect",
        LARGEST >> 20
    )
}

/// About how much memory the values in a JSON text need, besides the text in them.
fn memory_of(text: &[u8]) -> u64 {
    let mut bytes = text.iter();
    let mut memory = 0;
    while let Some(byte) = bytes.next() {
        memory += match byte {
            b'{' => 640,
            b'[' => 128,
            b',' => 64,
            b'"' => {
                while let Some(byte) = bytes.next() {
                    match byte {
                        b'"' => break,
                        b'\\' => _ = bytes.next(),
                        _ => {}
                    }
                }
                0
            }
            _ => 0,
        };
    }
    memory
}

struct Room {
    size: u64,
    free: Mutex<u64>,
    changed: Condvar,
}

impl Room {
    const fn new(size: u64) -> Self {
        Self {
            size,
            free: Mutex::new(size),
            changed: Condvar::new(),
        }
    }

    fn take(&self, bytes: u64) -> Taken<'_> {
        let bytes = bytes.min(self.size);
        let free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        let enough = self.changed.wait_while(free, |free| *free < bytes);
        *enough.unwrap_or_else(PoisonError::into_inner) -= bytes;
        Taken { room: self, bytes }
    }
}

/// A part of the room, which is free again once this is dropped.
struct Taken<'a> {
    room: &'a Room,
    bytes: u64,
}

impl Drop for Taken<'_> {
    fn drop(&mut self) {
        let free = self.room.free.lock();
        *free.unwrap_or_else(PoisonError::into_inner) += self.bytes;
        self.room.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;

    use super::{memory_of, too_large, Room, Share, MEMORY};

    #[test]
    fn small_values_need_far_more_memory_than_their_text() {
        assert_eq!(
            memory_of(br#"{"a": [1, 2], "b": "[{,\\\"{", "c": {}}"#),
            2 * 640 + 128 + 3 * 64
        );
        assert_eq!(memory_of(b"\"never closed {{{{"), 0);
        assert_eq!(memory_of(b"\"\\"), 0);
    }

    #[test]
    fn a_share_is_for_all_text_that_is_read() {
        let mut share = Share::with_most(5);
        assert_eq!(share.spend(b"123"), Ok(()));
        assert_eq!(share.text(), 2);
        assert_eq!(share.spend(b"123"), Err(too_large()));
    }

    #[test]
    fn a_share_is_for_all_values_that_are_read() {
        let mut share = Share::with_most(100 << 20);
        let most = usize::try_from(MEMORY / 640).unwrap();
        assert_eq!(share.spend(&vec![b'{'; most - 1]), Ok(()));
        assert_eq!(share.spend(b"{"), Ok(()));
        assert_eq!(share.spend(b"{"), Err(too_large()));
    }

    #[test]
    fn values_that_need_more_room_get_it() {
        let has = |share: &Share| share.room.as_ref().map(|room| room.bytes);
        let mut share = Share::of(1000);
        assert_eq!(has(&share), Some(8000));
        // Small files are not looked at.
        share.spend(&vec![b'{'; 8 << 20]).unwrap();
        assert_eq!(has(&share), Some(8000));
        share.spend(&[b'{'; 12]).unwrap();
        assert_eq!(has(&share), Some(8000));
        share.spend(&[b'{'; 12]).unwrap();
        assert_eq!(has(&share), Some(24 * 640));
        drop(share);
        assert_eq!(has(&Share::with_most(1)), None);
        assert_eq!(has(&Share::of(u64::MAX)), Some(MEMORY));
    }

    #[test]
    fn no_more_than_the_room_is_ever_held() {
        let room = Room::new(100);
        let (held, most) = (AtomicU64::new(0), AtomicU64::new(0));
        thread::scope(|scope| {
            for thread in 0..8 {
                let (room, held, most) = (&room, &held, &most);
                scope.spawn(move || {
                    for round in 0..200 {
                        let bytes = (thread * 37 + round * 13) % 120;
                        let taken = room.take(bytes);
                        assert_eq!(taken.bytes, bytes.min(100));
                        let now = held.fetch_add(taken.bytes, Ordering::SeqCst) + taken.bytes;
                        most.fetch_max(now, Ordering::SeqCst);
                        thread::yield_now();
                        held.fetch_sub(taken.bytes, Ordering::SeqCst);
                    }
                });
            }
        });
        assert_eq!(most.into_inner(), 100);
        assert_eq!(room.free.into_inner().unwrap(), 100);
    }
}
