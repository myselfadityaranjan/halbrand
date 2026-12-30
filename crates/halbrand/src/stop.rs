//! Stops a step from another thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::error::{Error, Result};

/// Stops the steps of a study from another thread. A step that is stopped stores no report.
#[derive(Debug, Clone, Default)]
pub struct StopSignal(Arc<AtomicBool>);

impl StopSignal {
    /// Makes the running step, and every later one, fail with [`Error::Stopped`].
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// The same signal for a handler of the system.
    #[cfg(feature = "cli")]
    pub(crate) fn shared(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.0)
    }

    pub(crate) fn flag(&self) -> &Arc<AtomicBool> {
        &self.0
    }

    /// Fails if the step should stop.
    pub(crate) fn check(&self) -> Result<()> {
        if self.0.load(Ordering::Relaxed) {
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
}
