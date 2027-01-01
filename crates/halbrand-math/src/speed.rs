//! For the tests of several crates: whether some work takes far too long if there is much of it.

use std::hint::black_box;
use std::time::{Duration, Instant};

/// Fails if the time for `work` grows with the square of its input. `many` must hold sixteen times
/// as much as `few`.
///
/// If the time grows with the input, `many` once takes about as long as `few` sixteen times, on a
/// fast computer and on a busy one. If it grows with the square, it takes sixteen times as long.
pub fn assert_no_square<I: ?Sized, T>(what: &str, few: &I, many: &I, work: impl Fn(&I) -> T) {
    let time = |input: &I, times: usize| -> Duration {
        let start = Instant::now();
        for _ in 0..times {
            black_box(work(input));
        }
        start.elapsed()
    };
    // Another program can slow down one of the two, so one good try is enough.
    let mut tries = (0..5).map(|_| (time(few, 16), time(many, 1)));
    assert!(
        tries.any(|(few, many)| many < 4 * few),
        "{what} takes too long"
    );
}
