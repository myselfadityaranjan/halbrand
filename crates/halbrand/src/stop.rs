//! Stops a step from another thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use crate::error::{Error, Result};

/// Stops steps from another thread. A step that is stopped stores no report. Every clone of a
/// signal is the same signal.
#[derive(Debug, Clone, Default)]
pub struct StopSignal {
    is_stopped: Arc<AtomicBool>,
    below: Flags,
    /// The `below` of every signal that this one stops with.
    above: Vec<Flags>,
}

/// The flags of all signals that stop with another one. None depends on a signal in between, which
/// can be gone.
#[derive(Debug, Clone, Default)]
struct Flags(Arc<Mutex<Vec<Weak<AtomicBool>>>>);

impl Flags {
    fn lock(&self) -> MutexGuard<'_, Vec<Weak<AtomicBool>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, flag: &Arc<AtomicBool>) {
        let mut flags = self.lock();
        flags.retain(|flag| flag.strong_count() > 0);
        flags.push(Arc::downgrade(flag));
    }
}

impl StopSignal {
    /// Makes the running step, and every later one, fail with [`Error::Stopped`].
    pub fn stop(&self) {
        self.is_stopped.store(true, Ordering::Relaxed);
        for flag in self.below.lock().iter().filter_map(Weak::upgrade) {
            flag.store(true, Ordering::Relaxed);
        }
    }

    /// A signal that this one stops too, and that stops nothing else.
    pub(crate) fn child(&self) -> Self {
        let mut above = self.above.clone();
        above.push(self.below.clone());
        let child = Self {
            above,
            ..Self::default()
        };
        for flags in &child.above {
            flags.add(&child.is_stopped);
        }
        // Looked at last, so that a stop at this moment is not missed.
        if self.check().is_err() {
            child.stop();
        }
        child
    }

    /// The flag of this signal for a handler of the system. It does not reach the children.
    #[cfg(feature = "cli")]
    pub(crate) fn shared(&self) -> Arc<AtomicBool> {
        Arc::clone(self.flag())
    }

    pub(crate) fn flag(&self) -> &Arc<AtomicBool> {
        &self.is_stopped
    }

    /// Fails if the step should stop.
    pub(crate) fn check(&self) -> Result<()> {
        if self.flag().load(Ordering::Relaxed) {
            Err(Error::Stopped)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::sync::Barrier;
    use std::{iter, thread};

    use super::StopSignal;

    #[test]
    fn every_copy_of_a_signal_stops_together() {
        let signal = StopSignal::default();
        let copy = signal.clone();
        assert!(copy.check().is_ok());
        assert!(!copy.flag().load(Ordering::Relaxed));
        signal.stop();
        assert!(copy.check().is_err());
        // The parts that search for a long time look at the flag.
        assert!(copy.flag().load(Ordering::Relaxed));
    }

    #[test]
    fn a_signal_stops_its_children_and_nothing_above_or_beside_it() {
        let signal = StopSignal::default();
        let (child, sibling) = (signal.child(), signal.child());
        let grandchild = child.child();
        let is_stopped = || [&signal, &sibling, &child, &grandchild].map(|s| s.check().is_err());
        child.stop();
        assert_eq!(is_stopped(), [false, false, true, true]);
        signal.stop();
        assert_eq!(is_stopped(), [true; 4]);
        assert!(signal.child().check().is_err());
    }

    #[test]
    fn a_signal_forgets_the_children_that_are_gone() {
        let signal = StopSignal::default();
        let kept = signal.child();
        for _ in 0..100 {
            signal.child();
        }
        assert!(signal.below.lock().len() <= 2);
        signal.stop();
        assert!(kept.check().is_err());
    }

    #[test]
    fn a_stop_reaches_a_child_that_is_made_at_the_same_moment() {
        for _ in 0..200 {
            let signal = StopSignal::default();
            let next = || signal.check().is_ok().then(|| signal.child());
            let started = Barrier::new(5);
            let children = thread::scope(|scope| {
                // Several threads wait for each other, so that each needs more time for a child.
                let makers = [(); 4].map(|()| {
                    scope.spawn(|| {
                        started.wait();
                        iter::from_fn(next).collect::<Vec<_>>()
                    })
                });
                started.wait();
                signal.stop();
                makers.map(|maker| maker.join().unwrap())
            });
            assert!(children.iter().flatten().all(|c| c.check().is_err()));
        }
    }
}
