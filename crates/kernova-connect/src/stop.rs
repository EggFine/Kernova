//! Stopping something that waits on another thread.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Shared between whoever may stop something and the thread that does it.
#[derive(Clone, Default)]
pub(crate) struct Stop(Arc<Mutex<State>>);

type Then = Box<dyn FnOnce() + Send>;

enum State {
    Going(Vec<Then>),
    Stopped,
}

impl Default for State {
    fn default() -> Self {
        State::Going(Vec::new())
    }
}

impl Stop {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Has `then` done when it is stopped, or at once if it is already.
    pub(crate) fn then(&self, then: impl FnOnce() + Send + 'static) {
        let mut state = self.state();
        match &mut *state {
            State::Going(all) => all.push(Box::new(then)),
            State::Stopped => {
                drop(state);
                then();
            }
        }
    }

    pub(crate) fn stop(&self) {
        let before = std::mem::replace(&mut *self.state(), State::Stopped);
        if let State::Going(all) = before {
            all.into_iter().for_each(|then| then());
        }
    }

    pub(crate) fn is_stopped(&self) -> bool {
        matches!(*self.state(), State::Stopped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn everything_is_done_once() {
        let done = Arc::new(AtomicU32::new(0));
        let count = || {
            let done = done.clone();
            move || {
                done.fetch_add(1, Ordering::Relaxed);
            }
        };
        let stop = Stop::default();
        stop.then(count());
        assert!(!stop.is_stopped() && done.load(Ordering::Relaxed) == 0);
        stop.clone().stop();
        stop.stop();
        assert!(stop.is_stopped() && done.load(Ordering::Relaxed) == 1);
        stop.then(count());
        assert_eq!(done.load(Ordering::Relaxed), 2);
    }
}
