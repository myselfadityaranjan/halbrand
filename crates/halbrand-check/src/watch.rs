//! Lets somebody else stop a long calculation, and see how far it is.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

/// Who waits for a long calculation.
#[derive(Clone, Copy)]
pub struct Watch<'a> {
    /// Another thread sets this when nobody waits for the result any more.
    pub stop: &'a AtomicBool,
    /// Hears how much is done, in percent, each time that grows. Only one thread calls it at a time.
    pub progress: &'a (dyn Fn(u8) + Sync),
}

/// Counts the parts of a calculation that are done.
pub(crate) struct Work<'a> {
    watch: Watch<'a>,
    parts: usize,
    /// How many parts are done, and the last percentage that was said.
    done: Mutex<(usize, u8)>,
}

impl<'a> Work<'a> {
    pub fn new(watch: Watch<'a>, parts: usize) -> Self {
        Self {
            watch,
            parts,
            done: Mutex::new((0, 0)),
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.watch.stop.load(Ordering::Relaxed)
    }

    pub fn done(&self, parts: usize) {
        let mut done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        done.0 = self.parts.min(done.0 + parts);
        let percent = (100 * done.0).checked_div(self.parts).unwrap_or(100) as u8;
        if percent > done.1 && !self.is_stopped() {
            done.1 = percent;
            (self.watch.progress)(percent);
        }
    }

    pub fn all_done(&self) {
        self.done(self.parts);
    }
}

/// Calculates without anyone who watches.
pub(crate) fn unwatched<T>(calculate: impl FnOnce(Watch) -> T) -> T {
    calculate(Watch {
        stop: &AtomicBool::new(false),
        progress: &|_| (),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(parts: usize, steps: &[usize]) -> Vec<u8> {
        let said = Mutex::new(Vec::new());
        let progress = |percent| said.lock().unwrap().push(percent);
        let watch = Watch {
            stop: &AtomicBool::new(false),
            progress: &progress,
        };
        let work = Work::new(watch, parts);
        steps.iter().for_each(|parts| work.done(*parts));
        work.all_done();
        said.into_inner().unwrap()
    }

    #[test]
    fn progress_only_grows_and_ends_at_100() {
        assert_eq!(said(4, &[1, 1, 1]), [25, 50, 75, 100]);
        assert_eq!(said(1000, &[4, 4, 4, 0, 1]), [1, 100]);
        assert_eq!(said(3, &[1, 50, 1]), [33, 100]);
        assert_eq!(said(0, &[]), [100]);
    }

    #[test]
    fn nobody_hears_of_progress_after_a_stop() {
        let stop = AtomicBool::new(true);
        let progress = |percent| panic!("{percent}% is done");
        let watch = Watch {
            stop: &stop,
            progress: &progress,
        };
        Work::new(watch, 1).all_done();
    }
}
