//! Reads off the engine thread.
//!
//! The engine has a single thread. An `open` or a `readdir` that stays pending (a macOS access prompt left unanswered,
//! a silent network volume, a FIFO put in place of a file) would freeze it entirely: no more `hello`, no more
//! snapshots. Every access to a path the engine did not create itself therefore goes through this module: a small pool of
//! dedicated threads, which hand their result back to the engine thread through a message.
//!
//! Guarantees:
//! * a key never has more than one task in flight: asking again for the same read does not create a new thread;
//! * the number of threads is bounded (`threads_max`), blocked threads included; a blocked thread is never replaced beyond that;
//! * a domain (a protected folder, a volume) never occupies more than `domain_max` threads at a time. A thread is "stuck"
//!   after `stuck_after` without returning; when `domain_max` threads are stuck in a domain, its other reads are
//!   refused on the spot, without a thread, and the requester retries later. Reads of another domain are not affected;
//! * some threads are kept back (`reserve`) for the reads a person is waiting for;
//! * the waiting queue is bounded.
use crate::util::lock;
use std::collections::{HashSet, VecDeque};
use std::path::{Component, Path};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Continuation of a read, run on the engine thread with the result.
pub type Continuation<C> = Box<dyn FnOnce(&mut C) + Send + 'static>;

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Background reads working in parallel.
    pub workers: usize,
    /// All threads, stuck ones included.
    pub threads_max: usize,
    /// Threads never lent to background reads: they stay available for the reads a person is waiting for (`call`).
    pub reserve: usize,
    /// A read longer than this no longer counts as a working thread: another one may start.
    pub slow_after: Duration,
    pub stuck_after: Duration,
    /// Reads in flight in a single domain, at most. A third one waits (or is refused if the first two are stuck).
    pub domain_max: usize,
    pub queue_max: usize,
    pub idle_exit: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            workers: 4,
            threads_max: 10,
            reserve: 3,
            slow_after: Duration::from_millis(150),
            stuck_after: Duration::from_millis(1_000),
            domain_max: 2,
            queue_max: 512,
            idle_exit: Duration::from_secs(5),
        }
    }
}

/// Outcome of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Submit {
    Accepted,
    /// Same key already in flight: its result will come, nothing more to do.
    Joined,
    /// Domain stuck, queue full or no thread left: nothing is started, the continuation is never called.
    Rejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallError {
    /// No answer within the delay: the read continues on its thread, its result is ignored.
    Timeout,
    /// Refused outright (domain stuck, same read already in flight) or lost.
    Busy,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GuardStats {
    pub threads: usize,
    pub stuck: usize,
    pub queued: usize,
    pub rejected: u64,
    pub spawned: u64,
}

struct Job<C> {
    key: String,
    domain: String,
    urgent: bool,
    /// `true`: read. `false`: refused, returns the failure continuation.
    run: Box<dyn FnOnce(bool) -> Option<Continuation<C>> + Send>,
}

struct Running {
    worker: u64,
    domain: String,
    urgent: bool,
    since: Instant,
}

struct State<C> {
    /// Reads a person is waiting for: they always go first.
    urgent: VecDeque<Job<C>>,
    queue: VecDeque<Job<C>>,
    keys: HashSet<String>,
    running: Vec<Running>,
    threads: usize,
    idle: usize,
    next_worker: u64,
    rejected: u64,
    spawned: u64,
}

struct Shared<C> {
    state: Mutex<State<C>>,
    wake: Condvar,
    limits: Limits,
    sink: Arc<dyn Fn(Continuation<C>) + Send + Sync>,
}

pub struct Guard<C: 'static> {
    shared: Arc<Shared<C>>,
}

impl<C: 'static> Clone for Guard<C> {
    fn clone(&self) -> Guard<C> {
        Guard {
            shared: self.shared.clone(),
        }
    }
}

/// What gets stuck together: a protected folder of the home folder (`/Users/<name>/Documents`), a volume
/// (`/Volumes/<name>`), elsewhere the folder that contains the path (its neighbours share its fate).
pub fn domain_of(path: &Path) -> String {
    let parts: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    let take = match parts.first().map(String::as_str) {
        Some("Volumes") => 2,
        Some("Users") => 3,
        _ => parts.len().saturating_sub(1),
    };
    format!(
        "/{}",
        parts
            .iter()
            .take(take)
            .cloned()
            .collect::<Vec<_>>()
            .join("/")
    )
}

impl<C: 'static> State<C> {
    fn stuck_in(&self, domain: &str, after: Duration) -> usize {
        self.running
            .iter()
            .filter(|r| r.domain == domain && r.since.elapsed() >= after)
            .count()
    }

    fn stuck_total(&self, after: Duration) -> usize {
        self.running
            .iter()
            .filter(|r| r.since.elapsed() >= after)
            .count()
    }

    fn queued(&self) -> usize {
        self.urgent.len() + self.queue.len()
    }

    fn running_in(&self, domain: &str) -> usize {
        self.running.iter().filter(|r| r.domain == domain).count()
    }

    /// A background read may start: few live background reads, and threads kept back for the awaited reads.
    fn background_may_start(&self, limits: &Limits) -> bool {
        let background = self.running.iter().filter(|r| !r.urgent);
        let brisk = background
            .clone()
            .filter(|r| r.since.elapsed() < limits.slow_after)
            .count();
        brisk < limits.workers
            && background.count() < limits.threads_max.saturating_sub(limits.reserve)
    }

    /// Next read to start: the ones a person is waiting for first, then the first background one whose domain is not
    /// full. A read whose domain is full of stuck reads is returned so that it can be refused.
    fn next_job(&mut self, limits: &Limits) -> Pop<C> {
        if let Some(job) = self.urgent.pop_front() {
            return Pop::Run(job);
        }
        if self.queue.is_empty() {
            return Pop::Nothing;
        }
        let may_start = self.background_may_start(limits);
        let mut pick: Option<(usize, bool)> = None;
        for (i, job) in self.queue.iter().enumerate() {
            if self.running_in(&job.domain) >= limits.domain_max {
                if self.stuck_in(&job.domain, limits.stuck_after) >= limits.domain_max {
                    pick = Some((i, false));
                    break;
                }
            } else if may_start {
                pick = Some((i, true));
                break;
            }
        }
        match pick {
            Some((i, run)) => {
                let job = self.queue.remove(i).expect("valid index");
                if run {
                    Pop::Run(job)
                } else {
                    Pop::Reject(job)
                }
            }
            None => Pop::Nothing,
        }
    }

    /// A read may start or be refused right away.
    fn work_waiting(&self, limits: &Limits) -> bool {
        if !self.urgent.is_empty() {
            return true;
        }
        let may_start = self.background_may_start(limits);
        self.queue.iter().any(|job| {
            if self.running_in(&job.domain) >= limits.domain_max {
                self.stuck_in(&job.domain, limits.stuck_after) >= limits.domain_max
            } else {
                may_start
            }
        })
    }
}

enum Pop<C> {
    Run(Job<C>),
    Reject(Job<C>),
    Nothing,
}

impl<C: 'static> Guard<C> {
    pub fn new(sink: Arc<dyn Fn(Continuation<C>) + Send + Sync>) -> Guard<C> {
        Guard::with_limits(sink, Limits::default())
    }

    pub fn with_limits(
        sink: Arc<dyn Fn(Continuation<C>) + Send + Sync>,
        limits: Limits,
    ) -> Guard<C> {
        let state = State {
            urgent: VecDeque::new(),
            queue: VecDeque::new(),
            keys: HashSet::new(),
            running: Vec::new(),
            threads: 0,
            idle: 0,
            next_worker: 0,
            rejected: 0,
            spawned: 0,
        };
        Guard {
            shared: Arc::new(Shared {
                state: Mutex::new(state),
                wake: Condvar::new(),
                limits,
                sink,
            }),
        }
    }

    pub fn stats(&self) -> GuardStats {
        let st = lock(&self.shared.state);
        GuardStats {
            threads: st.threads,
            stuck: st.stuck_total(self.shared.limits.stuck_after),
            queued: st.queued(),
            rejected: st.rejected,
            spawned: st.spawned,
        }
    }

    /// Reads are waiting for a thread: the engine thread must come back (`pump`).
    pub fn has_backlog(&self) -> bool {
        lock(&self.shared.state).queued() > 0
    }

    /// Runs `work` on a dedicated thread; `then` receives `Some(result)` on the engine thread, or `None` if the read was
    /// refused after waiting in the queue (domain became stuck) or `work` panicked. Nothing is called if the answer is `Rejected`.
    pub fn submit<T: Send + 'static>(
        &self,
        key: String,
        path: &Path,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut C, Option<T>) + Send + 'static,
    ) -> Submit {
        self.submit_as(key, path, false, work, then)
    }

    /// Like `submit`, for work a person is waiting for (a request parked until a process run is back, `runs.rs`): it goes ahead
    /// of the background reads and takes the threads kept for such work, so slow reads elsewhere never hold it back.
    pub fn submit_waited<T: Send + 'static>(
        &self,
        key: String,
        path: &Path,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut C, Option<T>) + Send + 'static,
    ) -> Submit {
        self.submit_as(key, path, true, work, then)
    }

    fn submit_as<T: Send + 'static>(
        &self,
        key: String,
        path: &Path,
        urgent: bool,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut C, Option<T>) + Send + 'static,
    ) -> Submit {
        let run = Box::new(move |run: bool| -> Option<Continuation<C>> {
            // A panic in `work` ends it as "nothing came back": the continuation still runs (its key is freed and whoever waits
            // is answered), and the thread lives on. (The release build aborts on a panic: this is for every other build.)
            let value = run
                .then(|| std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).ok())
                .flatten();
            Some(Box::new(move |c: &mut C| then(c, value)))
        });
        self.enqueue(Job {
            key,
            domain: domain_of(path),
            urgent,
            run,
        })
    }

    fn enqueue(&self, job: Job<C>) -> Submit {
        let limits = self.shared.limits;
        let mut st = lock(&self.shared.state);
        if st.keys.contains(&job.key) {
            return Submit::Joined;
        }
        if st.stuck_in(&job.domain, limits.stuck_after) >= limits.domain_max
            || st.queued() >= limits.queue_max
            || (job.urgent && st.running_in(&job.domain) >= limits.domain_max)
        {
            st.rejected += 1;
            return Submit::Rejected;
        }
        st.keys.insert(job.key.clone());
        let urgent = job.urgent;
        if urgent {
            st.urgent.push_back(job);
        } else {
            st.queue.push_back(job);
        }
        if !self.provision(&mut st) && st.threads == 0 {
            // No thread and no way to start one: the read would never happen.
            let job = if urgent {
                st.urgent.pop_back()
            } else {
                st.queue.pop_back()
            };
            if let Some(job) = job {
                st.keys.remove(&job.key);
                st.rejected += 1;
            }
            return Submit::Rejected;
        }
        Submit::Accepted
    }

    /// Wakes the free threads or starts one, within the permitted threads. Returns false if nothing could start.
    fn provision(&self, st: &mut State<C>) -> bool {
        let limits = self.shared.limits;
        if !st.work_waiting(&limits) {
            return true;
        }
        if st.idle > 0 {
            self.shared.wake.notify_all();
            return true;
        }
        if st.threads >= limits.threads_max {
            return false;
        }
        st.next_worker += 1;
        let id = st.next_worker;
        st.threads += 1;
        let shared = self.shared.clone();
        match std::thread::Builder::new()
            .name("shelltown-guard".into())
            .stack_size(256 * 1024)
            .spawn(move || worker(shared, id))
        {
            Ok(_) => {
                st.spawned += 1;
                true
            }
            Err(_) => {
                st.threads -= 1;
                false
            }
        }
    }

    /// To be called from time to time from the engine thread: some reads have become slow, the queue may move again.
    pub fn pump(&self) {
        let mut st = lock(&self.shared.state);
        self.provision(&mut st);
    }

    /// Like `submit`, but waits for the result at most `budget`. For a person's requests, who is waiting for an answer:
    /// the engine thread never loses more than `budget`, and nothing at all if the domain is already stuck. These reads go
    /// ahead of the queue and have reserved threads.
    pub fn call<T: Send + 'static>(
        &self,
        key: String,
        path: &Path,
        budget: Duration,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, CallError> {
        let (tx, rx) = mpsc::channel::<T>();
        let run = Box::new(move |run: bool| -> Option<Continuation<C>> {
            if run {
                // A panic in `work` is a lost answer (`Busy`), never a dead thread.
                if let Ok(value) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
                    let _ = tx.send(value);
                }
            }
            None
        });
        match self.enqueue(Job {
            key,
            domain: domain_of(path),
            urgent: true,
            run,
        }) {
            Submit::Accepted => {}
            Submit::Joined | Submit::Rejected => return Err(CallError::Busy),
        }
        match rx.recv_timeout(budget) {
            Ok(value) => Ok(value),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(CallError::Timeout),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(CallError::Busy),
        }
    }
}

/// A thread that has pending work but is held back by the background-read limit rechecks at this pace.
const RECHECK: Duration = Duration::from_millis(40);

fn worker<C: 'static>(shared: Arc<Shared<C>>, id: u64) {
    let limits = shared.limits;
    loop {
        let job = {
            let mut st = lock(&shared.state);
            let mut idle_since = Instant::now();
            loop {
                match st.next_job(&limits) {
                    Pop::Run(job) => {
                        st.running.push(Running {
                            worker: id,
                            domain: job.domain.clone(),
                            urgent: job.urgent,
                            since: Instant::now(),
                        });
                        break Some(job);
                    }
                    Pop::Reject(job) => {
                        // Its domain is full of stuck reads: refused, the requester will retry.
                        st.keys.remove(&job.key);
                        st.rejected += 1;
                        let failed = (job.run)(false);
                        drop(st);
                        if let Some(failed) = failed {
                            (shared.sink)(failed);
                        }
                        st = lock(&shared.state);
                        idle_since = Instant::now();
                        continue;
                    }
                    Pop::Nothing => {}
                }
                let waiting = st.queued() > 0;
                if !waiting && idle_since.elapsed() >= limits.idle_exit {
                    st.threads -= 1;
                    break None;
                }
                st.idle += 1;
                let nap = if waiting {
                    RECHECK
                } else {
                    limits
                        .idle_exit
                        .saturating_sub(idle_since.elapsed())
                        .max(Duration::from_millis(1))
                };
                let (guard, _) = shared
                    .wake
                    .wait_timeout(st, nap)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                st = guard;
                st.idle -= 1;
            }
        };
        let Some(job) = job else { return };
        let done = (job.run)(true);
        {
            let mut st = lock(&shared.state);
            st.running.retain(|r| r.worker != id);
            st.keys.remove(&job.key);
        }
        if let Some(done) = done {
            (shared.sink)(done);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    type G = Guard<Vec<String>>;

    fn guard(limits: Limits) -> (G, mpsc::Receiver<Continuation<Vec<String>>>) {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        (
            Guard::with_limits(Arc::new(move |c| drop(lock(&tx).send(c))), limits),
            rx,
        )
    }

    fn quick() -> Limits {
        Limits {
            slow_after: Duration::from_millis(10),
            stuck_after: Duration::from_millis(30),
            idle_exit: Duration::from_millis(200),
            ..Limits::default()
        }
    }

    fn run(rx: &mpsc::Receiver<Continuation<Vec<String>>>) -> Vec<String> {
        let mut log = Vec::new();
        (rx.recv_timeout(Duration::from_secs(2))
            .expect("a continuation was expected"))(&mut log);
        log
    }

    #[test]
    fn a_read_returns_its_result_to_the_engine_thread() {
        let (g, rx) = guard(quick());
        assert_eq!(
            g.submit(
                "a".into(),
                Path::new("/tmp/x"),
                || 41 + 1,
                |log: &mut Vec<String>, v| log.push(format!("{v:?}"))
            ),
            Submit::Accepted
        );
        assert_eq!(run(&rx), vec!["Some(42)".to_string()]);
    }

    #[test]
    fn the_same_key_is_never_run_twice_at_once() {
        let (g, rx) = guard(quick());
        let (release, wait) = mpsc::channel::<()>();
        assert_eq!(
            g.submit(
                "k".into(),
                Path::new("/tmp/x"),
                move || {
                    let _ = wait.recv();
                },
                |_, _| {}
            ),
            Submit::Accepted
        );
        for _ in 0..50 {
            assert_eq!(
                g.submit("k".into(), Path::new("/tmp/x"), || (), |_, _| {}),
                Submit::Joined
            );
        }
        assert_eq!(g.stats().threads, 1);
        drop(release);
        let _ = run(&rx);
        assert_eq!(
            g.submit("k".into(), Path::new("/tmp/x"), || (), |_, _| {}),
            Submit::Accepted
        );
    }

    #[test]
    fn stuck_threads_never_pile_up_and_do_not_stop_other_domains() {
        let limits = quick();
        let (g, rx) = guard(limits);
        let (release, wait) = mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        let blocked = Arc::new(AtomicUsize::new(0));
        let mut accepted = 0;
        for i in 0..200 {
            let wait = wait.clone();
            let blocked = blocked.clone();
            let path = format!("/Users/moi/Documents/projet-{i}");
            // Several times per thread: a stuck read is counted as stuck after `stuck_after`.
            if g.submit(
                format!("p{i}"),
                Path::new(&path),
                move || {
                    blocked.fetch_add(1, Ordering::SeqCst);
                    let _ = lock(&wait).recv();
                },
                |_, _| {},
            ) == Submit::Accepted
            {
                accepted += 1;
            }
            if i == 1 {
                std::thread::sleep(limits.stuck_after * 3);
            }
        }
        std::thread::sleep(limits.stuck_after * 3);
        let stats = g.stats();
        // The domain is stuck by two reads: no other one gets in, nor starts a thread.
        assert!(stats.threads <= limits.threads_max, "{stats:?}");
        assert!(
            accepted <= 2 + limits.workers,
            "{accepted} reads accepted for a stuck domain"
        );
        assert!(blocked.load(Ordering::SeqCst) <= 2 + limits.workers);
        assert!(stats.rejected >= 190 - limits.workers as u64, "{stats:?}");
        // Another domain keeps reading.
        assert_eq!(
            g.submit(
                "autre".into(),
                Path::new("/Users/moi/Code/projet"),
                || 7,
                |log: &mut Vec<String>, v| log.push(format!("{v:?}"))
            ),
            Submit::Accepted
        );
        let mut found = false;
        for _ in 0..4 {
            let mut log = Vec::new();
            (rx.recv_timeout(Duration::from_secs(2)).unwrap())(&mut log);
            found |= log == vec!["Some(7)".to_string()];
            if found {
                break;
            }
        }
        assert!(found, "the read of another domain should have succeeded");
        // Once released, the stuck threads return their result and the domain resumes.
        drop(release);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(
            g.submit(
                "apres".into(),
                Path::new("/Users/moi/Documents/autre"),
                || (),
                |_, _| {}
            ),
            Submit::Accepted
        );
    }

    #[test]
    fn a_bounded_call_gives_up_after_its_budget_then_fails_fast() {
        let limits = quick();
        let (g, _rx) = guard(limits);
        let (release, wait) = mpsc::channel::<()>();
        let started = Instant::now();
        let first = g.call(
            "c1".into(),
            Path::new("/Volumes/reseau/a"),
            Duration::from_millis(40),
            move || {
                let _ = wait.recv();
            },
        );
        assert_eq!(first, Err(CallError::Timeout));
        assert!(started.elapsed() < Duration::from_millis(400));
        // Same read still in flight: refused right away.
        let again = Instant::now();
        assert_eq!(
            g.call(
                "c1".into(),
                Path::new("/Volumes/reseau/a"),
                Duration::from_millis(40),
                || ()
            ),
            Err(CallError::Busy)
        );
        assert!(again.elapsed() < Duration::from_millis(20));
        // Another volume reads normally.
        assert_eq!(
            g.call(
                "c2".into(),
                Path::new("/Volumes/autre/b"),
                Duration::from_millis(500),
                || 5
            ),
            Ok(5)
        );
        drop(release);
    }

    #[test]
    fn a_bounded_call_is_not_starved_by_slow_background_reads() {
        let limits = Limits {
            workers: 2,
            ..quick()
        };
        let (g, _rx) = guard(limits);
        let (release, wait) = mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        // The two "free" threads are taken by reads that never finish, and others wait in the queue.
        for i in 0..6 {
            let wait = wait.clone();
            g.submit(
                format!("lent{i}"),
                Path::new(&format!("/Users/moi/Documents/p{i}")),
                move || {
                    let _ = lock(&wait).recv();
                },
                |_, _| {},
            );
        }
        std::thread::sleep(limits.slow_after * 3);
        let started = Instant::now();
        assert_eq!(
            g.call(
                "vite".into(),
                Path::new("/Users/moi/Code/x"),
                Duration::from_millis(500),
                || 3
            ),
            Ok(3)
        );
        assert!(
            started.elapsed() < Duration::from_millis(100),
            "{:?}",
            started.elapsed()
        );
        drop(release);
    }

    #[test]
    fn background_reads_never_take_the_threads_kept_for_calls() {
        let limits = Limits {
            workers: 20,
            ..quick()
        };
        let (g, _rx) = guard(limits);
        let (release, wait) = mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        for i in 0..40 {
            let wait = wait.clone();
            // One domain per read: none is refused as stuck.
            g.submit(
                format!("fond{i}"),
                Path::new(&format!("/Volumes/v{i}/x")),
                move || {
                    let _ = lock(&wait).recv();
                },
                |_, _| {},
            );
        }
        std::thread::sleep(limits.slow_after * 3);
        let stats = g.stats();
        assert!(
            stats.stuck <= limits.threads_max - limits.reserve,
            "{stats:?}"
        );
        assert_eq!(
            g.call(
                "attendue".into(),
                Path::new("/Users/moi/Code/x"),
                Duration::from_millis(300),
                || 9
            ),
            Ok(9)
        );
        drop(release);
    }

    /// Bug review, item 3: work that panics ends as "nothing came back", its key is freed, and the thread lives on.
    #[test]
    fn a_panicking_work_answers_none_frees_its_key_and_the_thread_goes_on() {
        let (g, rx) = guard(quick());
        assert_eq!(
            g.submit(
                "p".into(),
                Path::new("/tmp/x"),
                || -> u32 { panic!("a parser that panics") },
                |log: &mut Vec<String>, v| log.push(format!("{v:?}"))
            ),
            Submit::Accepted
        );
        assert_eq!(run(&rx), vec!["None".to_string()]);
        assert_eq!(
            g.submit(
                "p".into(),
                Path::new("/tmp/x"),
                || 3,
                |log: &mut Vec<String>, v| log.push(format!("{v:?}"))
            ),
            Submit::Accepted,
            "the same key again: the first one was freed"
        );
        assert_eq!(run(&rx), vec!["Some(3)".to_string()]);
        assert_eq!(
            g.call(
                "c".into(),
                Path::new("/tmp/y"),
                Duration::from_millis(500),
                || -> u32 { panic!("again") }
            ),
            Err(CallError::Busy)
        );
    }

    /// Bug review, item 3: work a person waits for (`submit_waited`) is never held back by slow background reads.
    #[test]
    fn work_a_person_waits_for_passes_slow_background_reads() {
        let limits = Limits {
            workers: 2,
            ..quick()
        };
        let (g, rx) = guard(limits);
        let (release, wait) = mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        for i in 0..12 {
            let wait = wait.clone();
            g.submit(
                format!("slow{i}"),
                Path::new(&format!("/Volumes/v{i}/x")),
                move || {
                    let _ = lock(&wait).recv();
                },
                |_, _| {},
            );
        }
        std::thread::sleep(limits.slow_after * 3);
        let started = Instant::now();
        assert_eq!(
            g.submit_waited(
                "run".into(),
                Path::new("/run/agents/x"),
                || 7,
                |log: &mut Vec<String>, v| log.push(format!("{v:?}"))
            ),
            Submit::Accepted
        );
        let mut seen = Vec::new();
        while seen != vec!["Some(7)".to_string()] {
            seen.clear();
            (rx.recv_timeout(Duration::from_secs(2))
                .expect("the waited work came back"))(&mut seen);
        }
        assert!(
            started.elapsed() < Duration::from_millis(300),
            "{:?}",
            started.elapsed()
        );
        drop(release);
    }

    #[test]
    fn domains_group_protected_folders_and_volumes() {
        assert_eq!(
            domain_of(Path::new("/Users/moi/Documents/a/b")),
            "/Users/moi/Documents"
        );
        assert_eq!(domain_of(Path::new("/Users/moi/Code/a")), "/Users/moi/Code");
        assert_eq!(
            domain_of(Path::new("/Volumes/Disque/x/y")),
            "/Volumes/Disque"
        );
        assert_eq!(domain_of(Path::new("/private/var/x")), "/private/var");
        assert_eq!(domain_of(Path::new("/opt/projets/a/b")), "/opt/projets/a");
    }
}
