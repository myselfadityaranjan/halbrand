//! Keeps the memory of an import within bounds, whatever the files hold.

use std::borrow::Borrow;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// How many times more memory than its size a text and its values need, at most in most files.
const USUAL: u64 = 8;
/// How many times a text can be in memory: as bytes, as text, corrected, and in its values.
const COPIES: u64 = 4;
/// A text of this size needs no room. Its values need little, even if there are very many.
pub(crate) const FREE: u64 = 1 << 16;

/// All threads share this room, because they share the memory.
pub(crate) static ROOM: Room = Room::new(512 << 20);

/// The memory for texts and their values.
pub(crate) struct Room {
    /// The most bytes of text that are read in one piece: a whole file, or one line of a file whose
    /// lines stand for themselves.
    pub largest: u64,
    free: Mutex<u64>,
    changed: Condvar,
}

/// Texts or their values, which have their room until this is dropped.
pub(crate) struct Held<'a, T> {
    pub value: T,
    room: Taken<'a>,
}

impl<T> Borrow<T> for Held<'_, T> {
    fn borrow(&self) -> &T {
        &self.value
    }
}

impl<'a, T> Held<'a, T> {
    /// Puts what was made from the value in its place.
    pub(crate) fn try_map<U, E>(
        self,
        make: impl FnOnce(T) -> Result<U, E>,
    ) -> Result<Held<'a, U>, E> {
        let Self { value, room } = self;
        let value = make(value)?;
        Ok(Held { value, room })
    }
}

impl Room {
    pub(crate) const fn new(largest: u64) -> Self {
        Self {
            largest,
            free: Mutex::new(largest * USUAL),
            changed: Condvar::new(),
        }
    }

    /// Reads texts of about `size` bytes together once there is room for them and their values. If
    /// the values need more room than others, the texts are dropped and read again later, because
    /// a thread that waits must not hold anything. So it must not have other texts either.
    pub(crate) fn read<T: AsRef<[String]>>(
        &self,
        size: u64,
        mut read: impl FnMut() -> Result<T, String>,
    ) -> Result<Held<'_, T>, String> {
        if size > self.largest {
            return Err(too_large());
        }
        let mut bytes = if size > FREE { size * USUAL } else { 0 };
        loop {
            let room = self.take(bytes);
            let value = read()?;
            let needed = self.needed(value.as_ref())?;
            if needed <= bytes {
                return Ok(Held { value, room });
            }
            bytes = needed;
        }
    }

    /// How much room these texts need, unless it is more than there is.
    fn needed(&self, texts: &[String]) -> Result<u64, String> {
        let size: u64 = texts.iter().map(|text| text.len() as u64).sum();
        if size <= FREE.min(self.largest) {
            return Ok(0);
        }
        let needed = texts.iter().map(|text| memory_of(text.as_bytes())).sum();
        if size > self.largest || needed > self.largest * USUAL {
            return Err(too_large());
        }
        Ok(needed)
    }

    fn free(&self) -> MutexGuard<'_, u64> {
        self.free.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn take(&self, bytes: u64) -> Taken<'_> {
        if bytes > 0 {
            let free = self.changed.wait_while(self.free(), |free| *free < bytes);
            *free.unwrap_or_else(PoisonError::into_inner) -= bytes;
        }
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
        if self.bytes > 0 {
            *self.room.free() += self.bytes;
            self.room.changed.notify_all();
        }
    }
}

pub(crate) fn too_large() -> String {
    format!(
        "it holds more in one piece than can be read at once, which is {} MB of text, or less if \
         the text has very many small values. Write one file for each run, or use the .eval file \
         of a log of Inspect",
        ROOM.largest >> 20
    )
}

/// About how much memory a text of one or more JSON values needs with them, at most.
pub(crate) fn memory_of(text: &[u8]) -> u64 {
    let mut memory = text.len() as u64 * COPIES;
    let mut bytes = text.iter();
    while let Some(byte) = bytes.next() {
        memory += match byte {
            b'{' => 640,
            b'[' | b',' | b'\n' => 128,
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

/// What `read` returns, and whether it waited for the room that all threads share.
#[cfg(test)]
pub(crate) fn waits<T: Send>(read: impl FnOnce() -> T + Send) -> (bool, T) {
    let all = ROOM.read(ROOM.largest, || Ok([String::new()]));
    std::thread::scope(|scope| {
        let reader = scope.spawn(read);
        std::thread::sleep(std::time::Duration::from_millis(100));
        let waits = !reader.is_finished();
        drop(all);
        (waits, reader.join().unwrap())
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;

    use super::{memory_of, too_large, Room, FREE};

    #[test]
    fn small_values_need_far_more_memory_than_their_text() {
        let text = b"{\"a\": [1, 2], \"b\": \"[{,:\\\\\\\"{\", \"c\": {}}\n";
        assert_eq!(
            memory_of(text),
            4 * text.len() as u64 + 2 * 640 + 128 + 4 * 128 + 3 * 80
        );
        assert_eq!(memory_of(b"\"never closed {{{{"), 4 * 18);
        assert_eq!(memory_of(b"\"\\"), 8);
    }

    /// Reads texts and says how often, and how much room they got.
    fn read(room: &Room, size: usize, texts: &[String]) -> Result<(usize, u64), String> {
        let mut times = 0;
        let held = room.read(size as u64, || {
            times += 1;
            Ok(texts)
        })?;
        assert_eq!(held.value, texts);
        assert_eq!(held.room.bytes + *room.free(), 8 * room.largest);
        let bytes = held.room.bytes;
        Ok((times, bytes))
    }

    #[test]
    fn texts_get_the_room_that_their_values_need() {
        let room = Room::new(1 << 20);
        let free = usize::try_from(FREE).unwrap();
        let braces = |count| "{".repeat(count);
        let text = |size| "x".repeat(size);
        assert_eq!(read(&room, free, &[braces(free)]), Ok((1, 0)));
        assert_eq!(
            read(&room, free + 1, &[text(free + 1)]),
            Ok((1, 8 * (FREE + 1)))
        );
        // The second time there is enough room for all of them.
        let several = [braces(100), text(free), text(1)];
        let needed = 4 * (FREE + 101) + 640 * 100;
        assert_eq!(read(&room, 1, &several), Ok((2, needed)));
        assert_eq!(*room.free(), 8 << 20);
    }

    #[test]
    fn what_needs_more_than_there_is_gets_nothing() {
        let room = Room::new(1 << 20);
        let most = 1 << 20;
        let text = |size| ["x".repeat(size)];
        assert_eq!(read(&room, most, &text(most)), Ok((1, 8 << 20)));
        assert_eq!(read(&room, most + 1, &[]), Err(too_large()));
        // The size can be wrong, because files change.
        assert_eq!(read(&room, 1, &text(most + 1)), Err(too_large()));
        assert_eq!(read(&Room::new(5), 1, &text(6)), Err(too_large()));
        // Or there are too many values.
        let braces = ["{".repeat(1 << 17)];
        assert_eq!(read(&room, 1 << 17, &braces), Err(too_large()));
        assert_eq!(*room.free(), 8 << 20);
    }

    #[test]
    fn no_more_than_the_room_is_ever_held() {
        let room = Room::new(1 << 20);
        let (held, most) = (AtomicU64::new(0), AtomicU64::new(0));
        let hold = |bytes| {
            let now = held.fetch_add(bytes, Ordering::SeqCst) + bytes;
            most.fetch_max(now, Ordering::SeqCst);
            thread::yield_now();
            held.fetch_sub(bytes, Ordering::SeqCst);
        };
        thread::scope(|scope| {
            for thread in 0..8 {
                let (room, hold) = (&room, &hold);
                scope.spawn(move || {
                    for round in 1..50 {
                        let count = (thread * 37 + round * 13) % 120 * 100;
                        let text = "{".repeat(count) + &" ".repeat(1 << 17);
                        let size = text.len() as u64;
                        let texts = room.read(size, || {
                            hold(size);
                            Ok([text.clone()])
                        });
                        let texts = texts.unwrap();
                        hold(memory_of(texts.value[0].as_bytes()));
                    }
                });
            }
        });
        let most = most.into_inner();
        assert!(most > 7 << 20 && most <= 8 << 20, "{most}");
        assert_eq!(*room.free(), 8 << 20);
    }
}
