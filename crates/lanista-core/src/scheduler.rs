//! Runs jobs again and again in the background, each in its own thread.

use parking_lot::{Condvar, Mutex};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

type Work = Box<dyn Fn() -> anyhow::Result<()> + Send>;

#[derive(Default)]
struct Stop {
    stopped: Mutex<bool>,
    changed: Condvar,
}

#[derive(Default)]
pub struct Scheduler {
    stop: Arc<Stop>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    started: bool,
    waiting: Vec<(String, Duration, Work)>,
    threads: Vec<JoinHandle<()>>,
}

impl Scheduler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a job. It runs for the first time at `start`, or now if that was already called, and then every `interval`.
    pub fn register(
        &self,
        name: &str,
        interval: Duration,
        work: impl Fn() -> anyhow::Result<()> + Send + 'static,
    ) {
        let mut state = self.state.lock();
        state
            .waiting
            .push((name.to_owned(), interval, Box::new(work)));
        if state.started {
            self.launch(&mut state);
        }
    }

    pub fn start(&self) {
        let mut state = self.state.lock();
        state.started = true;
        self.launch(&mut state);
    }

    fn launch(&self, state: &mut State) {
        for (name, interval, work) in std::mem::take(&mut state.waiting) {
            let stop = self.stop.clone();
            let thread = std::thread::Builder::new()
                .name(name.chars().take(15).collect())
                .spawn(move || {
                    tracing::info!("scheduler: starting job {name:?} (interval: {interval:?})");
                    loop {
                        match catch_unwind(AssertUnwindSafe(&work)) {
                            Ok(Ok(())) => {}
                            Ok(Err(e)) => tracing::error!("scheduler: job {name:?} error: {e:#}"),
                            Err(_) => tracing::error!("scheduler: panic in job {name:?}"),
                        }
                        let mut stopped = stop.stopped.lock();
                        if !*stopped {
                            stop.changed.wait_while_for(&mut stopped, |s| !*s, interval);
                        }
                        if *stopped {
                            return tracing::info!("scheduler: stopping job {name:?}");
                        }
                    }
                });
            match thread {
                Ok(t) => state.threads.push(t),
                Err(e) => tracing::error!("scheduler: cannot start a thread: {e}"),
            }
        }
    }

    /// Ends all jobs, and waits for those that are at work.
    pub fn stop(&self) {
        *self.stop.stopped.lock() = true;
        self.stop.changed.notify_all();
        for t in std::mem::take(&mut self.state.lock().threads) {
            let _ = t.join(); // a panic was already logged
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn repeats_and_survives_a_panic() {
        let s = Scheduler::new();
        let runs = Arc::new(AtomicUsize::new(0));
        let count = runs.clone();
        s.register("test", Duration::from_millis(5), move || {
            assert!(
                count.fetch_add(1, Ordering::SeqCst) != 1,
                "the second run fails"
            );
            Ok(())
        });
        assert_eq!(runs.load(Ordering::SeqCst), 0);
        s.start();
        while runs.load(Ordering::SeqCst) < 4 {
            std::thread::sleep(Duration::from_millis(1));
        }
        s.stop();
        let end = runs.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(runs.load(Ordering::SeqCst), end);
    }
}
