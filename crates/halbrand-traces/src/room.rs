//! Keeps the memory of an import within bounds, whatever the files hold.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// The most bytes of text that are read in one piece: a whole file, or one line of a file whose
/// lines stand for themselves.
const LARGEST: u64 = 512 << 20;
/// The most memory that one piece can need, and that all threads use at once.
const MEMORY: u64 = LARGEST * USUAL;
/// How many times more memory than its size a text and its values need, at most in most files.
const USUAL: u64 = 8;
/// How many times a text can be in memory: as bytes, as text, corrected, and in its values.
const COPIES: u64 = 4;

/// A text of this size is not looked at first. Its values need little, even if there are very many.
pub(crate) const SMALL: u64 = 1 << 20;

/// All threads share this room, because they share the memory.
static ROOM: Room = Room::new(MEMORY);

/// What one piece of text and its values can still take, and the room that they have. A thread must
/// not hold two of them, because it could wait for the room that it has itself.
pub(crate) struct Share {
    text: u64,
    needed: u64,
    room: Option<Taken<'static>>,
}

impl Share {
    /// A share that has no room until it needs some.
    pub(crate) fn new() -> Self {
        Self::with_most(LARGEST)
    }

    /// Waits until there is room for files that have so many bytes together. Large ones are read
    /// alone.
    pub(crate) fn of(size: u64) -> Self {
        let mut share = Self::new();
        share.expect(size);
        share
    }

    /// A share that can hold so many bytes of text.
    pub(crate) fn with_most(text: u64) -> Self {
        Self {
            text,
            needed: 0,
            room: None,
        }
    }

    /// How many bytes of text can still be read.
    pub(crate) fn text(&self) -> u64 {
        self.text
    }

    /// Waits until there is room for so many more bytes, if there is none yet.
    pub(crate) fn expect(&mut self, size: u64) {
        self.hold(self.needed.saturating_add(size.saturating_mul(USUAL)));
    }

    /// Counts a text before its values are read, or says that it is too large. If the values need
    /// more room than others, this waits for it.
    pub(crate) fn spend(&mut self, text: &[u8]) -> Result<(), String> {
        let left = self.text.checked_sub(text.len() as u64);
        self.text = left.ok_or_else(too_large)?;
        if self.text >= LARGEST - SMALL {
            return Ok(());
        }
        self.needed += memory_of(text);
        if self.needed > MEMORY {
            return Err(too_large());
        }
        self.hold(self.needed);
        Ok(())
    }

    fn hold(&mut self, bytes: u64) {
        match &mut self.room {
            Some(room) => room.grow(bytes),
            None => self.room = Some(ROOM.take(bytes)),
        }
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

/// About how much memory a JSON text and its values need, at most.
fn memory_of(text: &[u8]) -> u64 {
    let mut memory = text.len() as u64 * COPIES;
    let mut bytes = text.iter();
    while let Some(byte) = bytes.next() {
        memory += match byte {
            b'{' => 640,
            b'[' => 128,
            b',' => 64,
            b':' => 80,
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
    state: Mutex<State>,
    changed: Condvar,
}

struct State {
    free: u64,
    /// How many wait for more than they had.
    growing: usize,
}

impl Room {
    const fn new(size: u64) -> Self {
        Self {
            size,
            state: Mutex::new(State {
                free: size,
                growing: 0,
            }),
            changed: Condvar::new(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait_while<'a>(
        &self,
        state: MutexGuard<'a, State>,
        is_full: impl Fn(&mut State) -> bool,
    ) -> MutexGuard<'a, State> {
        let state = self.changed.wait_while(state, is_full);
        state.unwrap_or_else(PoisonError::into_inner)
    }

    fn take(&self, bytes: u64) -> Taken<'_> {
        let bytes = bytes.min(self.size);
        let is_full = |state: &mut State| state.growing > 0 || state.free < bytes;
        self.wait_while(self.state(), is_full).free -= bytes;
        Taken { room: self, bytes }
    }
}

/// A part of the room, which is free again once this is dropped.
struct Taken<'a> {
    room: &'a Room,
    bytes: u64,
}

impl Taken<'_> {
    /// Waits until this has so many bytes. It gives back what it has first, because two that wait
    /// must not keep what the other one needs. What it was for is still in memory, so nothing else
    /// starts until then.
    fn grow(&mut self, bytes: u64) {
        let room = self.room;
        let bytes = bytes.min(room.size);
        if bytes <= self.bytes {
            return;
        }
        let mut state = room.state();
        state.free += self.bytes;
        state.growing += 1;
        room.changed.notify_all();
        state = room.wait_while(state, |state| state.free < bytes);
        state.free -= bytes;
        state.growing -= 1;
        room.changed.notify_all();
        self.bytes = bytes;
    }
}

impl Drop for Taken<'_> {
    fn drop(&mut self) {
        self.room.state().free += self.bytes;
        self.room.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;
    use std::time::Duration;

    use super::{memory_of, too_large, Room, Share, MEMORY};

    #[test]
    fn small_values_need_far_more_memory_than_their_text() {
        let text = br#"{"a": [1, 2], "b": "[{,:\\\"{", "c": {}}"#;
        assert_eq!(
            memory_of(text),
            4 * text.len() as u64 + 2 * 640 + 128 + 3 * 64 + 3 * 80
        );
        assert_eq!(memory_of(b"\"never closed {{{{"), 4 * 18);
        assert_eq!(memory_of(b"\"\\"), 8);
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
        let most = usize::try_from(MEMORY / 644).unwrap();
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
        share.spend(&vec![b'{'; 1 << 20]).unwrap();
        assert_eq!(has(&share), Some(8000));
        share.spend(&[b'{'; 12]).unwrap();
        assert_eq!(has(&share), Some(8000));
        share.spend(&[b'{'; 12]).unwrap();
        assert_eq!(has(&share), Some(24 * 644));
        share.expect(1000);
        assert_eq!(has(&share), Some(24 * 644 + 8000));
        drop(share);
        assert_eq!(has(&Share::with_most(1)), None);
        assert_eq!(has(&Share::of(u64::MAX)), Some(MEMORY));
    }

    #[test]
    fn nothing_new_starts_while_one_waits_for_more() {
        let room = Room::new(100);
        let first = room.take(60);
        let started = AtomicU64::new(0);
        thread::scope(|scope| {
            scope.spawn(|| room.take(10).grow(50));
            while room.state().growing == 0 {
                thread::yield_now();
            }
            scope.spawn(|| {
                let _taken = room.take(20);
                started.store(1, Ordering::SeqCst);
            });
            // There is room for it, so it would be there by now.
            thread::sleep(Duration::from_millis(50));
            assert_eq!(started.load(Ordering::SeqCst), 0);
            drop(first);
        });
        assert_eq!(started.into_inner(), 1);
        assert_eq!(room.state().free, 100);
    }

    #[test]
    fn no_more_than_the_room_is_ever_held() {
        let room = Room::new(100);
        let (held, most) = (AtomicU64::new(0), AtomicU64::new(0));
        thread::scope(|scope| {
            for thread in 0..8 {
                let (room, held, most) = (&room, &held, &most);
                scope.spawn(move || {
                    let hold = |bytes| {
                        let now = held.fetch_add(bytes, Ordering::SeqCst) + bytes;
                        most.fetch_max(now, Ordering::SeqCst);
                        thread::yield_now();
                        held.fetch_sub(bytes, Ordering::SeqCst);
                    };
                    for round in 0..200 {
                        let bytes = (thread * 37 + round * 13) % 120;
                        let mut taken = room.take(bytes);
                        assert_eq!(taken.bytes, bytes.min(100));
                        hold(taken.bytes);
                        let more = (thread * 13 + round * 37) % 120;
                        taken.grow(more);
                        assert_eq!(taken.bytes, bytes.max(more).min(100));
                        hold(taken.bytes);
                    }
                });
            }
        });
        assert_eq!(most.into_inner(), 100);
        assert_eq!(room.state().free, 100);
    }
}
