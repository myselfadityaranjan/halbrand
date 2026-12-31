//! Keeps the memory of an import within bounds, whatever the files hold.

use std::borrow::Borrow;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};

use memchr::memchr2;

/// How many times more memory than its size a text and its values need, at most in most files.
const USUAL: u64 = 8;
/// How many times a text can be in memory: as bytes, as text, corrected, and in its values.
const COPIES: u64 = 4;
/// What an empty object needs.
const OBJECT: u64 = 640;
/// What one byte of a text can need.
const MOST: u64 = OBJECT + COPIES;
/// A text of this size needs no room. Its values need little, even if there are very many.
pub(crate) const FREE: u64 = 1 << 16;

/// The most bytes of text that are read in one piece.
pub(crate) const LARGEST: u64 = 512 << 20;

/// The room that all threads of this process share, because they share the memory.
pub(crate) fn shared_room() -> &'static Room {
    static FIRST: SharedRoom = SharedRoom::new();
    FIRST.of(this_process())
}

/// WebAssembly has no processes, and to ask for the number of one would stop it.
fn this_process() -> u32 {
    if cfg!(target_family = "wasm") {
        1
    } else {
        std::process::id()
    }
}

/// The room of one process. A fork copies how much room the other threads hold, but not the threads
/// that would give it back, so the new process needs another room.
struct SharedRoom {
    /// The number of the process, or 0 if none has used the room yet.
    process: AtomicU32,
    room: Room,
    after_fork: OnceLock<Box<SharedRoom>>,
}

impl SharedRoom {
    const fn new() -> Self {
        Self {
            process: AtomicU32::new(0),
            room: Room::new(LARGEST),
            after_fork: OnceLock::new(),
        }
    }

    fn of(&self, process: u32) -> &Room {
        const ANY: Ordering = Ordering::Relaxed;
        match self.process.compare_exchange(0, process, ANY, ANY) {
            Err(other) if other != process => {
                let after_fork = self.after_fork.get_or_init(|| Box::new(Self::new()));
                after_fork.of(process)
            }
            _ => &self.room,
        }
    }
}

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
    /// the values need more room than others and it is not free, the texts are dropped and read
    /// again later, because a thread that waits must not hold anything. So it must not have other
    /// texts either.
    pub(crate) fn read<T: AsRef<[String]>>(
        &self,
        size: u64,
        mut read: impl FnMut() -> Result<T, String>,
    ) -> Result<Held<'_, T>, String> {
        if size > self.largest {
            return Err(too_large());
        }
        let all = self.largest * USUAL;
        let mut bytes = if size > FREE { size * USUAL } else { 0 };
        loop {
            let mut room = self.take(bytes);
            let value = read()?;
            let texts = value.as_ref();
            let size: u64 = texts.iter().map(|text| text.len() as u64).sum();
            if size > self.largest {
                return Err(too_large());
            }
            // To look at every byte takes time, so small texts get the most that they can need.
            let most = size * MOST;
            if size <= FREE || most <= all / 4 && room.grows_to(most) {
                return Ok(Held { value, room });
            }
            bytes = texts.iter().map(|text| memory_of(text.as_bytes())).sum();
            if bytes > all {
                return Err(too_large());
            }
            if room.grows_to(bytes) {
                return Ok(Held { value, room });
            }
        }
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

impl Taken<'_> {
    /// Takes more room if it is free now.
    fn grows_to(&mut self, bytes: u64) -> bool {
        let more = bytes.saturating_sub(self.bytes);
        let mut free = self.room.free();
        let is_free = more <= *free;
        if is_free {
            *free -= more;
            self.bytes += more;
        }
        is_free
    }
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
        LARGEST >> 20
    )
}

/// About how much memory a text of one or more JSON values needs with them, at most.
pub(crate) fn memory_of(text: &[u8]) -> u64 {
    let mut memory = text.len() as u64 * COPIES;
    let mut rest = text;
    while let Some((byte, after)) = rest.split_first() {
        rest = after;
        memory += match byte {
            b'{' => OBJECT,
            b'[' | b',' | b'\n' => 128,
            b':' => 80,
            b'"' => {
                rest = after_string(rest);
                0
            }
            _ => 0,
        };
    }
    memory
}

fn after_string(mut text: &[u8]) -> &[u8] {
    while let Some(at) = memchr2(b'"', b'\\', text) {
        if text[at] == b'"' {
            return &text[at + 1..];
        }
        text = text.get(at + 2..).unwrap_or_default();
    }
    &[]
}

/// What `read` returns, and whether it waited for the room that all threads share.
#[cfg(test)]
pub(crate) fn waits<T: Send>(read: impl FnOnce() -> T + Send) -> (bool, T) {
    let all = shared_room().read(LARGEST, || Ok([String::new()]));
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

    use proptest::prelude::*;

    use super::{memory_of, too_large, Room, SharedRoom, FREE, LARGEST};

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

    proptest! {
        #[test]
        fn what_strings_hold_needs_no_more_memory(text in r#"[\{\[,:\n"\\a]{0,30}"#) {
            let mut bytes = text.bytes();
            let mut expected = 4 * text.len() as u64;
            let mut is_in_string = false;
            while let Some(byte) = bytes.next() {
                match byte {
                    b'"' => is_in_string = !is_in_string,
                    b'\\' if is_in_string => _ = bytes.next(),
                    b'{' if !is_in_string => expected += 640,
                    b'[' | b',' | b'\n' if !is_in_string => expected += 128,
                    b':' if !is_in_string => expected += 80,
                    _ => {}
                }
            }
            prop_assert_eq!(memory_of(text.as_bytes()), expected);
        }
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
        // Small texts get the most that they can need, if there is far more.
        let roomy = Room::new(1 << 25);
        let most = 644 * (FREE + 1);
        assert_eq!(read(&roomy, free + 1, &[text(free + 1)]), Ok((1, most)));
        let texts = [text(2 * free)];
        assert_eq!(read(&roomy, 2 * free, &texts), Ok((1, 16 * FREE)));
        // Nobody else has the room, so nothing is read again.
        let several = [braces(100), text(free), text(1)];
        let needed = 4 * (FREE + 101) + 640 * 100;
        assert_eq!(read(&room, 1, &several), Ok((1, needed)));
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
    fn a_forked_process_does_not_wait_for_what_another_one_holds() {
        let shared = SharedRoom::new();
        let all = shared.of(7).read(LARGEST, || Ok([String::new()]));
        for process in [8, 9, 8] {
            let text = ["x".repeat(1 << 17)];
            assert_eq!(read(shared.of(process), 1 << 17, &text), Ok((1, 644 << 17)));
        }
        assert_eq!(*shared.of(7).free(), 0);
        drop(all);
        assert_eq!(*shared.of(7).free(), 8 * LARGEST);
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
