//! Says how far a long command is.

use std::io::{self, IsTerminal, Stderr, Write};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Commands that end sooner say nothing.
const PATIENCE: Duration = Duration::from_secs(1);

/// One line on a terminal, which goes away when the command is done.
pub struct Progress<W: Write> {
    what: &'static str,
    since: Instant,
    /// Where the line goes, and how long it is by now. A file or another program gets no line.
    line: Option<Mutex<(W, usize)>>,
}

impl Progress<Stderr> {
    pub fn of(what: &'static str) -> Self {
        let out = io::stderr();
        let is_seen = out.is_terminal();
        Self::new(what, Instant::now(), is_seen.then_some(out))
    }
}

impl<W: Write> Progress<W> {
    fn new(what: &'static str, since: Instant, out: Option<W>) -> Self {
        let line = out.map(|out| Mutex::new((out, 0)));
        Self { what, since, line }
    }

    pub fn say(&self, percent: u8) {
        let Some(line) = &self.line else {
            return;
        };
        if self.since.elapsed() < PATIENCE {
            return;
        }
        let mut line = line.lock().unwrap_or_else(PoisonError::into_inner);
        let text = format!("{}: {percent:>3}%", self.what);
        // Nothing is lost if this cannot be written.
        let _ = write!(line.0, "\r{text}").and_then(|()| line.0.flush());
        line.1 = text.chars().count();
    }
}

impl<W: Write> Drop for Progress<W> {
    fn drop(&mut self) {
        let line = self.line.as_mut().map(Mutex::get_mut);
        if let Some(Ok((out, length @ 1..))) = line {
            let blank = " ".repeat(*length);
            let _ = write!(out, "\r{blank}\r").and_then(|()| out.flush());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(since: Instant) -> String {
        let mut out = Vec::new();
        let progress = Progress::new("Checking", since, Some(&mut out));
        progress.say(7);
        progress.say(100);
        drop(progress);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn only_a_long_command_says_how_far_it_is() {
        let long_ago = Instant::now().checked_sub(PATIENCE).unwrap();
        let line = "\rChecking:   7%\rChecking: 100%\r              \r";
        assert_eq!(shown(long_ago), line);
        assert_eq!(shown(Instant::now() + 60 * PATIENCE), "");
    }
}
