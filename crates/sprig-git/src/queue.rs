//! The per-repository write queue (TDD §10.3): the writes of one
//! repository run one at a time, in the order they came. Reads do not use
//! it, so they run in parallel with each other and with a write.

use std::{
    collections::HashMap,
    sync::{Arc, Condvar, Mutex},
};

use crate::{RepoId, cli::lock};

/// The tickets of one repository: the first come is the first served.
#[derive(Default)]
struct Tickets {
    /// The ticket that the next write gets.
    next: u64,
    /// The ticket of the write that may run now.
    serving: u64,
}

#[derive(Default)]
struct Line {
    tickets: Mutex<Tickets>,
    turn: Condvar,
}

/// Lets the next write of a line run, also when the write panicked. The
/// last write of a line removes it from the queue (#154 review).
struct Done<'a> {
    queue: &'a WriteQueue,
    repo: &'a RepoId,
    line: &'a Line,
}

impl Drop for Done<'_> {
    fn drop(&mut self) {
        // Lock order: `lines`, then `tickets` (as in `run`).
        let mut lines = lock(&self.queue.lines);
        let mut tickets = lock(&self.line.tickets);
        tickets.serving += 1;
        if tickets.serving == tickets.next {
            // No write waits: every later write takes a ticket under the
            // `lines` lock, so it gets a new line.
            lines.remove(self.repo);
        }
        drop(tickets);
        drop(lines);
        self.line.turn.notify_all();
    }
}

/// One line of writes per repository that has writes.
#[derive(Default)]
pub(crate) struct WriteQueue {
    lines: Mutex<HashMap<RepoId, Arc<Line>>>,
}

impl WriteQueue {
    /// Run `write` when the writes of `repo` that came before it have
    /// ended. Blocks the calling thread until then. `write` must not call
    /// `run` for the same repository: it would wait for itself.
    pub(crate) fn run<T>(&self, repo: &RepoId, write: impl FnOnce() -> T) -> T {
        // The ticket is taken under the `lines` lock, so the last write of
        // a line cannot remove it between the look-up and the ticket.
        let (line, ticket) = {
            let mut lines = lock(&self.lines);
            let line = lines.entry(repo.clone()).or_default().clone();
            let mut tickets = lock(&line.tickets);
            let ticket = tickets.next;
            tickets.next += 1;
            drop(tickets);
            (line, ticket)
        };
        let mut tickets = lock(&line.tickets);
        while tickets.serving != ticket {
            tickets = line
                .turn
                .wait(tickets)
                .unwrap_or_else(|err| err.into_inner());
        }
        drop(tickets);
        let _done = Done {
            queue: self,
            repo,
            line: &line,
        };
        write()
    }

    /// The tickets given out for `repo` so far.
    #[cfg(test)]
    fn tickets(&self, repo: &RepoId) -> u64 {
        lock(&self.lines)
            .get(repo)
            .map_or(0, |line| lock(&line.tickets).next)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Barrier,
            atomic::{AtomicUsize, Ordering},
        },
        thread,
        time::Duration,
    };

    use super::*;

    /// Writes in the test: enough threads to make overlaps likely.
    const WRITERS: usize = 8;
    /// How long each write holds its turn.
    const WRITE_TIME: Duration = Duration::from_millis(5);

    #[test]
    fn writes_of_one_repository_never_overlap() {
        let queue = WriteQueue::default();
        let repo = RepoId::new("/w");
        let running = AtomicUsize::new(0);
        let most = AtomicUsize::new(0);
        let start = Barrier::new(WRITERS);
        thread::scope(|scope| {
            for _ in 0..WRITERS {
                scope.spawn(|| {
                    start.wait();
                    queue.run(&repo, || {
                        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                        most.fetch_max(now, Ordering::SeqCst);
                        thread::sleep(WRITE_TIME);
                        running.fetch_sub(1, Ordering::SeqCst);
                    });
                });
            }
        });
        assert_eq!(most.load(Ordering::SeqCst), 1);
        // The line went with its last write.
        assert!(lock(&queue.lines).is_empty());
    }

    #[test]
    fn writes_run_in_the_order_they_came() {
        let queue = WriteQueue::default();
        let repo = RepoId::new("/w");
        let order = Mutex::new(Vec::new());
        // The first write holds the line while the others queue up, one
        // after the other.
        let (held, release) = (Barrier::new(2), Barrier::new(2));
        thread::scope(|scope| {
            scope.spawn(|| {
                queue.run(&repo, || {
                    held.wait();
                    release.wait();
                    lock(&order).push(0);
                })
            });
            held.wait();
            for number in 1..WRITERS {
                let (queue, repo, order) = (&queue, &repo, &order);
                scope.spawn(move || queue.run(repo, || lock(order).push(number)));
                // The next thread starts when this one has its ticket.
                while queue.tickets(repo) <= number as u64 {
                    thread::yield_now();
                }
            }
            release.wait();
        });
        assert_eq!(*lock(&order), (0..WRITERS).collect::<Vec<_>>());
    }

    #[test]
    fn a_panic_in_a_write_lets_the_next_write_run() {
        let queue = WriteQueue::default();
        let repo = RepoId::new("/w");
        let failed = thread::scope(|scope| {
            scope
                .spawn(|| queue.run(&repo, || panic!("write failed")))
                .join()
        });
        assert!(failed.is_err());
        assert_eq!(queue.run(&repo, || 1), 1);
        assert!(lock(&queue.lines).is_empty());
    }

    #[test]
    fn repositories_have_their_own_lines() {
        let queue = WriteQueue::default();
        let (a, b) = (RepoId::new("/a"), RepoId::new("/b"));
        // A write of `b` runs while a write of `a` holds its line.
        queue.run(&a, || queue.run(&b, || ()));
    }
}
