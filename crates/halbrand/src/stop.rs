//! Stops a step from another thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use crate::error::{Error, Result};

/// Stops steps from another thread. A step that is stopped stores no report. Every clone of a
/// signal is the same signal.
#[derive(Debug, Clone, Default)]
pub struct StopSignal(Arc<Shared>);

#[derive(Debug, Default)]
struct Shared {
    is_stopped: Arc<AtomicBool>,
    /// Signals that stop with this one, but not the other way round.
    children: Mutex<Vec<Weak<Shared>>>,
}

impl Shared {
    fn stop(&self) {
        self.is_stopped.store(true, Ordering::Relaxed);
        let children = self.children.lock();
        let children = children.unwrap_or_else(PoisonError::into_inner);
        for child in children.iter().filter_map(Weak::upgrade) {
            child.stop();
        }
    }
}

impl StopSignal {
    /// Makes the running step, and every later one, fail with [`Error::Stopped`].
    pub fn stop(&self) {
        self.0.stop();
    }

    /// A signal that this one stops too, and that stops nothing else.
    pub(crate) fn child(&self) -> Self {
        let children = self.0.children.lock();
        let mut children = children.unwrap_or_else(PoisonError::into_inner);
        children.retain(|child| child.strong_count() > 0);
        // Read under the lock, so that a stop at this moment is not missed.
        let is_stopped = AtomicBool::new(self.check().is_err());
        let child = Arc::new(Shared {
            is_stopped: Arc::new(is_stopped),
            children: Mutex::default(),
        });
        children.push(Arc::downgrade(&child));
        Self(child)
    }

    /// The flag of this signal for a handler of the system. It does not reach the children.
    #[cfg(feature = "cli")]
    pub(crate) fn shared(&self) -> Arc<AtomicBool> {
        Arc::clone(self.flag())
    }

    pub(crate) fn flag(&self) -> &Arc<AtomicBool> {
        &self.0.is_stopped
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
        assert!(signal.0.children.lock().unwrap().len() <= 2);
        signal.stop();
        assert!(kept.check().is_err());
    }
}
