//! Keeps the memory of an import within bounds when several threads read large files.

use std::sync::{Condvar, Mutex, PoisonError};

/// The most bytes of text that are held at once: a whole file, or one line of a file whose lines
/// stand for themselves.
pub(crate) const LARGEST: u64 = 512 << 20;

/// All threads share this room, because they share the memory.
static ROOM: Room = Room::new(LARGEST);

/// Waits until there is room for so many bytes. A text that would need more than all of it is
/// read alone.
pub(crate) fn make_room(bytes: u64) -> Taken<'static> {
    ROOM.take(bytes)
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

/// A part of the room, which is free again once this is dropped. A thread must not hold two.
pub(crate) struct Taken<'a> {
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

    use super::Room;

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
