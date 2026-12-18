//! Worker threads kept for a whole run, so a step's loops split among them
//! without starting threads each time: starting and joining a dozen costs
//! about a millisecond, as much as stepping tens of thousands of points.
//!
//! Workers spin for a millisecond between jobs, since the next one usually
//! follows within it, and then sleep until one comes.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// How long a waiting thread spins before it sleeps: longer than the
/// work a step does between its loops, which otherwise finds the workers
/// asleep and waits some tens of microseconds for each to wake.
const SPIN: Duration = Duration::from_millis(1);

/// Spins until it is time to sleep, reading the clock every so many spins.
struct Spinner {
    spins: usize,
    start: Option<Instant>,
}

impl Spinner {
    fn new() -> Self {
        Self {
            spins: 0,
            start: None,
        }
    }

    /// Spins once and says so, or says that it is time to sleep.
    fn spin(&mut self) -> bool {
        self.spins += 1;
        let keep = !self.spins.is_multiple_of(64)
            || self.start.get_or_insert_with(Instant::now).elapsed() < SPIN;
        if keep {
            std::hint::spin_loop();
        }
        keep
    }
}

/// A job's tasks, its lifetime erased: [`Pool::run`] does not return
/// before every worker is done with it.
#[derive(Clone, Copy)]
struct Job(*const (dyn Fn(usize) + Sync));

// The job is `Sync`, and outlives its use (see `Job`).
unsafe impl Send for Job {}

struct Shared {
    /// Raised for each job; a worker takes a job whose number it has not
    /// seen.
    generation: AtomicU64,
    job: Mutex<Option<Job>>,
    tasks: AtomicUsize,
    /// The next task to take.
    next: AtomicUsize,
    /// Workers still on the current job.
    busy: AtomicUsize,
    panicked: AtomicBool,
    stop: AtomicBool,
    /// Wakes sleeping workers, and the caller waiting for them.
    lock: Mutex<()>,
    wake: Condvar,
    done: Condvar,
}

/// Threads that run a job's tasks together with the calling thread.
pub struct Pool {
    threads: usize,
    /// Started on the first job that needs them.
    workers: OnceLock<(Arc<Shared>, Vec<JoinHandle<()>>)>,
}

impl Pool {
    /// A pool of `threads` threads, the caller's included.
    pub fn new(threads: usize) -> Self {
        Self {
            threads: threads.max(1),
            workers: OnceLock::new(),
        }
    }

    pub fn threads(&self) -> usize {
        self.threads
    }

    /// Runs `task(k)` for every k in `0..tasks`, spread over the pool, and
    /// returns when all are done. A panicking task panics here.
    pub fn run(&self, tasks: usize, task: &(dyn Fn(usize) + Sync)) {
        if self.threads == 1 || tasks <= 1 {
            (0..tasks).for_each(task);
            return;
        }
        let (shared, _) = self.workers.get_or_init(|| start(self.threads - 1));
        // Erased: every worker is done with it before this returns.
        let job: *const (dyn Fn(usize) + Sync + '_) = task;
        let job = Job(unsafe {
            std::mem::transmute::<
                *const (dyn Fn(usize) + Sync + '_),
                *const (dyn Fn(usize) + Sync + 'static),
            >(job)
        });
        *shared.job.lock().expect("the pool's job") = Some(job);
        shared.tasks.store(tasks, Ordering::Relaxed);
        shared.next.store(0, Ordering::Relaxed);
        shared.busy.store(self.threads - 1, Ordering::Relaxed);
        shared.generation.fetch_add(1, Ordering::Release);
        {
            let _guard = shared.lock.lock().expect("the pool's lock");
            shared.wake.notify_all();
        }
        let mine = catch_unwind(AssertUnwindSafe(|| take(shared, task)));
        // Wait for the workers, spinning first.
        let mut spinner = Spinner::new();
        while shared.busy.load(Ordering::Acquire) != 0 {
            if !spinner.spin() {
                let guard = shared.lock.lock().expect("the pool's lock");
                if shared.busy.load(Ordering::Acquire) != 0 {
                    drop(shared.done.wait(guard).expect("the pool's lock"));
                }
            }
        }
        *shared.job.lock().expect("the pool's job") = None;
        // Cleared before either panic, so the pool's next run starts clean.
        let panicked = shared.panicked.swap(false, Ordering::Relaxed);
        if let Err(panic) = mine {
            std::panic::resume_unwind(panic);
        }
        if panicked {
            panic!("a task of the pool panicked");
        }
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        if let Some((shared, workers)) = self.workers.take() {
            shared.stop.store(true, Ordering::Release);
            {
                let _guard = shared.lock.lock().expect("the pool's lock");
                shared.wake.notify_all();
            }
            for worker in workers {
                let _ = worker.join();
            }
        }
    }
}

/// Takes tasks until there are none left.
fn take(shared: &Shared, task: &(dyn Fn(usize) + Sync)) {
    let tasks = shared.tasks.load(Ordering::Relaxed);
    loop {
        let k = shared.next.fetch_add(1, Ordering::Relaxed);
        if k >= tasks {
            break;
        }
        task(k);
    }
}

fn start(workers: usize) -> (Arc<Shared>, Vec<JoinHandle<()>>) {
    let shared = Arc::new(Shared {
        generation: AtomicU64::new(0),
        job: Mutex::new(None),
        tasks: AtomicUsize::new(0),
        next: AtomicUsize::new(0),
        busy: AtomicUsize::new(0),
        panicked: AtomicBool::new(false),
        stop: AtomicBool::new(false),
        lock: Mutex::new(()),
        wake: Condvar::new(),
        done: Condvar::new(),
    });
    let handles = (0..workers)
        .map(|_| {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || work(&shared))
        })
        .collect();
    (shared, handles)
}

fn work(shared: &Shared) {
    let mut seen = 0;
    loop {
        // Wait for a new job, spinning first.
        let mut spinner = Spinner::new();
        loop {
            if shared.stop.load(Ordering::Acquire) {
                return;
            }
            if shared.generation.load(Ordering::Acquire) != seen {
                break;
            }
            if !spinner.spin() {
                let guard = shared.lock.lock().expect("the pool's lock");
                if shared.generation.load(Ordering::Acquire) == seen
                    && !shared.stop.load(Ordering::Acquire)
                {
                    drop(shared.wake.wait(guard).expect("the pool's lock"));
                }
            }
        }
        seen = shared.generation.load(Ordering::Acquire);
        let job = shared.job.lock().expect("the pool's job").expect("a job");
        // The caller keeps the job alive until `busy` reaches 0.
        let task = unsafe { &*job.0 };
        if catch_unwind(AssertUnwindSafe(|| take(shared, task))).is_err() {
            shared.panicked.store(true, Ordering::Relaxed);
        }
        if shared.busy.fetch_sub(1, Ordering::AcqRel) == 1 {
            let _guard = shared.lock.lock().expect("the pool's lock");
            shared.done.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Pool;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn every_task_runs_once_in_every_job() {
        let pool = Pool::new(4);
        for tasks in [0, 1, 3, 4, 17, 1000] {
            let counts: Vec<AtomicUsize> = (0..tasks).map(|_| AtomicUsize::new(0)).collect();
            for _ in 0..50 {
                pool.run(tasks, &|k| {
                    counts[k].fetch_add(1, Ordering::Relaxed);
                });
            }
            assert!(
                counts
                    .iter()
                    .all(|count| count.load(Ordering::Relaxed) == 50)
            );
        }
    }

    #[test]
    fn a_panicking_task_panics_the_caller_and_the_pool_goes_on() {
        let pool = Pool::new(3);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pool.run(8, &|k| assert!(k != 5, "task 5"));
        }));
        assert!(result.is_err());
        let total = AtomicUsize::new(0);
        pool.run(8, &|k| {
            total.fetch_add(k, Ordering::Relaxed);
        });
        assert_eq!(total.load(Ordering::Relaxed), 28);
    }
}
