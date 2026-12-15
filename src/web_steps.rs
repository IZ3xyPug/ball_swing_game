//! Warm-up work cut into short steps where background jobs share the game's one thread.
//!
//! On the web (and natively under `QUARTZ_WEB_PATHS=1`) the engine runs a background job between
//! ticks and never cuts it short, so a 500 ms warm-up held one frame for 500 ms. Work started
//! through [`WebSteps::run`] runs as many short queued jobs there, each a few milliseconds, and in
//! one go on a thread of its own everywhere else. Its state stays on the thread that runs it, so it
//! need not be `Send` (a GIF decoder's frame iterator is not).

use std::cell::RefCell;

use quartz::background::Background;
use web_time::{Duration, Instant};

/// A step: does a share of the work and says whether all of it is done.
type Step = Box<dyn FnMut() -> bool>;

thread_local! {
    /// Work between its steps on the web path, by ticket.
    static STEPPING: RefCell<Vec<(u64, Step)>> = const { RefCell::new(Vec::new()) };
    static NEXT_TICKET: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Runs warm-up work in short steps on the web, whole on a thread elsewhere.
pub struct WebSteps;

impl WebSteps {
    /// Time one step may take before it hands the page back. The engine gives waiting jobs 6 ms
    /// of each 16 ms frame and runs one more if any of it is left, so a step of this length keeps
    /// a frame within about 16 ms.
    pub const STEP: Duration = Duration::from_millis(5);

    /// Runs the work `start` returns until it says it is done. `start` runs where the steps will.
    pub fn run<S>(name: &'static str, start: impl FnOnce() -> S + Send + 'static)
    where
        S: FnMut() -> bool + 'static,
    {
        if Background::has_threads() {
            Background::run(name, move || {
                let mut step = start();
                while !step() {}
            });
            return;
        }
        Background::run(name, move || {
            // Started in a job of its own: starting may itself take a step's time.
            let step = start();
            let ticket = NEXT_TICKET.with(|next| {
                let ticket = next.get();
                next.set(ticket + 1);
                ticket
            });
            STEPPING.with(|stepping| stepping.borrow_mut().push((ticket, Box::new(step))));
            Self::queue_next(name, ticket);
        });
    }

    /// Runs `steps` one after another, each until it is done, in short steps on the web.
    pub fn run_each(name: &'static str, steps: Vec<Box<dyn FnOnce() + Send>>) {
        Self::run(name, move || {
            let mut waiting = steps.into_iter();
            move || waiting.next().is_none_or(|step| {
                step();
                false
            })
        });
    }

    /// `run_each`, except that a piece marked `true` waits, on the web, until `ready` says so: a
    /// piece that would otherwise build what another stepped job is building, whole, at once.
    pub fn run_each_after(name: &'static str, pieces: Vec<(bool, Box<dyn FnOnce() + Send>)>, ready: fn() -> bool) {
        let must_wait = !Background::has_threads();
        Self::run(name, move || {
            let mut waiting = pieces.into_iter().peekable();
            move || {
                if must_wait && waiting.peek().is_some_and(|(gated, _)| *gated) && !ready() {
                    return false;
                }
                waiting.next().is_none_or(|(_, piece)| {
                    piece();
                    false
                })
            }
        });
    }

    /// The deadline of one step started now.
    pub fn deadline() -> StepDeadline {
        StepDeadline { ends: Some(Instant::now() + Self::STEP) }
    }

    fn queue_next(name: &'static str, ticket: u64) {
        Background::run(name, move || {
            // Taken out while it runs: a step may start other stepped work.
            let taken = STEPPING.with(|stepping| {
                let mut stepping = stepping.borrow_mut();
                let at = stepping.iter().position(|(held, _)| *held == ticket)?;
                Some(stepping.swap_remove(at).1)
            });
            let Some(mut step) = taken else { return };
            if step() {
                return;
            }
            STEPPING.with(|stepping| stepping.borrow_mut().push((ticket, step)));
            Self::queue_next(name, ticket);
        });
    }
}

/// When the current step should hand the page back.
pub struct StepDeadline {
    ends: Option<Instant>,
}

impl StepDeadline {
    /// A deadline already past: a step given it does the least it can.
    #[cfg(test)]
    pub fn past() -> Self {
        Self { ends: Some(Instant::now()) }
    }

    /// No deadline: work given it runs to its end (on a thread of its own).
    pub fn never() -> Self {
        Self { ends: None }
    }

    /// Whether this step has had its time.
    pub fn is_past(&self) -> bool {
        self.ends.is_some_and(|ends| Instant::now() >= ends)
    }
}

#[cfg(test)]
mod tests {
    use super::WebSteps;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn stepped_work_runs_to_its_end_in_order() {
        let count = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&count);
        let (sender, receiver) = std::sync::mpsc::channel();
        WebSteps::run("web_steps_test", move || {
            let mut n = 0;
            move || {
                assert_eq!(seen.fetch_add(1, Ordering::SeqCst), n, "steps run in order");
                n += 1;
                let done = n == 5;
                if done {
                    let _ = sender.send(n);
                }
                done
            }
        });
        // With threads the work runs on its own; on the web path, between ticks.
        while quartz::background::Background::waiting() > 0 {
            quartz::background::Background::run_waiting();
        }
        assert_eq!(receiver.recv_timeout(std::time::Duration::from_secs(5)), Ok(5));
        assert_eq!(count.load(Ordering::SeqCst), 5);
    }
}
