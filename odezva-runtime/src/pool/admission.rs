//! Which queued jobs start, and what the others wait for: a job starts when
//! a worker is free and what it claims fits beside the running jobs, so
//! that no job slows the running ones down.
//!
//! - A job claims CPU cores as its solver says: one, or all but a quarter,
//!   which jobs of one core, such as GPU jobs, may use beside it.
//! - A job whose runs fill a GPU starts only on a GPU that runs nothing;
//!   jobs that share one start on a GPU no such job fills.
//! - A job starts only while the machine has memory free. When it runs
//!   short, a job also waits for the jobs just started to take their own
//!   first. With nothing of this service running, a job starts whatever
//!   the memory.
//!
//! A job may pass one queued before it that waits, but only for something
//! else: a job never passes one that waits for what it needs too.

use odezva_core::{
    data::capability::{CoreUse, GpuUse},
    jobs::QueueWait,
};

/// What a queued job needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Want {
    pub gpu: GpuUse,
    pub cores: CoreUse,
}

/// What a running job holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    /// The GPU it steps on, as its worker names it, and how it uses it.
    pub gpu: Option<(String, GpuUse)>,
    pub cores: CoreUse,
    /// Whether it may still be taking its memory.
    pub settling: bool,
}

/// The machine, as admission sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
    pub cores: usize,
    pub memory: Memory,
}

/// How much memory the machine has free, against the reserve a job needs
/// to start beside others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Memory {
    Plenty,
    /// Above the reserve, but not by much: jobs just started may still
    /// take it.
    Short,
    /// Below the reserve.
    Low,
}

impl Room {
    /// The cores a job of `cores` use claims on this machine.
    fn claim(&self, cores: CoreUse) -> usize {
        match cores {
            CoreUse::One => 1,
            CoreUse::All => (self.cores - self.cores / 4).max(1),
        }
    }
}

/// For each queued job, in queue order: the free worker that starts it, as
/// an index into `idle`, or what it waits for. `idle` holds the GPU each
/// free worker steps on.
pub fn arrange(
    waiting: &[Want],
    running: &[Held],
    idle: &[String],
    room: Room,
) -> Vec<Result<usize, QueueWait>> {
    let mut running = running.to_vec();
    let mut free: Vec<Option<&String>> = idle.iter().map(Some).collect();
    // What jobs earlier in the queue wait for, which later ones may not
    // take from them.
    let mut memory_held = false;
    let mut all_cores_held = false;
    let mut gpu_held = false;

    waiting
        .iter()
        .map(|want| {
            let worker = |gpu: &dyn Fn(&str) -> bool| {
                free.iter()
                    .position(|slot| slot.is_some_and(|name| gpu(name)))
            };
            if free.iter().all(Option::is_none) {
                return Err(QueueWait::Worker);
            }

            if memory_held
                || (!running.is_empty()
                    && match room.memory {
                        Memory::Plenty => false,
                        Memory::Short => running.iter().any(|held| held.settling),
                        Memory::Low => true,
                    })
            {
                memory_held = true;
                return Err(QueueWait::Memory);
            }

            let claimed = |of: Option<CoreUse>| -> usize {
                running
                    .iter()
                    .filter(|held| of.is_none_or(|of| held.cores == of))
                    .map(|held| room.claim(held.cores))
                    .sum()
            };
            let claim = room.claim(want.cores);
            let fits = claimed(None) + claim <= room.cores;
            let cores_free = match want.cores {
                CoreUse::All => fits && !all_cores_held,
                // Beside a waiting job of all cores, only what it leaves.
                CoreUse::One => {
                    fits && (!all_cores_held
                        || claimed(Some(CoreUse::One)) + claim
                            <= room.cores - room.claim(CoreUse::All))
                }
            };
            if !cores_free {
                if want.cores == CoreUse::All {
                    all_cores_held = true;
                }
                return Err(QueueWait::Cores);
            }

            let uses = |name: &str| -> Vec<GpuUse> {
                running
                    .iter()
                    .filter_map(|held| held.gpu.as_ref())
                    .filter(|(gpu, _)| gpu == name)
                    .map(|&(_, used)| used)
                    .collect()
            };
            let at = match want.gpu {
                GpuUse::None => worker(&|_| true),
                _ if gpu_held => None,
                GpuUse::Shared => worker(&|name| !uses(name).contains(&GpuUse::Whole)),
                GpuUse::Whole => worker(&|name| uses(name).is_empty()),
            };
            let Some(at) = at else {
                if want.gpu == GpuUse::Whole {
                    gpu_held = true;
                }
                return Err(QueueWait::Gpu);
            };

            let gpu = free[at].take().expect("a free worker");
            running.push(Held {
                gpu: (want.gpu != GpuUse::None).then(|| (gpu.clone(), want.gpu)),
                cores: want.cores,
                settling: true,
            });
            Ok(at)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CPU: Want = Want {
        gpu: GpuUse::None,
        cores: CoreUse::All,
    };
    const ONE: Want = Want {
        gpu: GpuUse::None,
        cores: CoreUse::One,
    };
    const WHOLE: Want = Want {
        gpu: GpuUse::Whole,
        cores: CoreUse::One,
    };
    const SHARED: Want = Want {
        gpu: GpuUse::Shared,
        cores: CoreUse::One,
    };
    const ROOM: Room = Room {
        cores: 32,
        memory: Memory::Plenty,
    };

    fn held(want: Want) -> Held {
        Held {
            gpu: (want.gpu != GpuUse::None).then(|| (String::new(), want.gpu)),
            cores: want.cores,
            settling: false,
        }
    }

    fn idle(workers: usize) -> Vec<String> {
        vec![String::new(); workers]
    }

    #[test]
    fn jobs_of_all_cores_run_one_at_a_time() {
        let plan = arrange(&[CPU, CPU, ONE], &[], &idle(4), ROOM);
        assert_eq!(plan, [Ok(0), Err(QueueWait::Cores), Ok(1)]);
    }

    #[test]
    fn jobs_of_one_core_run_beside_one_of_all_cores() {
        let plan = arrange(&[ONE, WHOLE], &[held(CPU)], &idle(3), ROOM);
        assert_eq!(plan, [Ok(0), Ok(1)]);
    }

    #[test]
    fn a_job_of_one_core_passes_one_of_all_cores_only_into_what_it_leaves() {
        let room = Room {
            cores: 8,
            memory: Memory::Plenty,
        };
        // A job of all cores claims 6 of 8, leaving 2.
        let plan = arrange(&[CPU, ONE], &[held(CPU), held(ONE)], &idle(2), room);
        assert_eq!(plan, [Err(QueueWait::Cores), Ok(0)]);
        let plan = arrange(
            &[CPU, ONE],
            &[held(CPU), held(ONE), held(ONE)],
            &idle(2),
            room,
        );
        assert_eq!(plan, [Err(QueueWait::Cores), Err(QueueWait::Cores)]);
        // Waiting for one-core jobs to end, the job of all cores is not
        // passed by more of them.
        let ones = vec![held(ONE); 3];
        let plan = arrange(&[CPU, ONE], &ones, &idle(2), room);
        assert_eq!(plan, [Err(QueueWait::Cores), Err(QueueWait::Cores)]);
    }

    #[test]
    fn a_job_filling_a_gpu_waits_for_it_and_holds_later_gpu_jobs() {
        let plan = arrange(&[WHOLE, SHARED, ONE], &[held(SHARED)], &idle(3), ROOM);
        assert_eq!(plan, [Err(QueueWait::Gpu), Err(QueueWait::Gpu), Ok(0)]);
        // Jobs that share a GPU run together.
        let shared = vec![held(SHARED); 2];
        assert_eq!(arrange(&[SHARED], &shared, &idle(1), ROOM), [Ok(0)]);
    }

    #[test]
    fn each_gpu_takes_its_own_job_that_fills_it() {
        let workers = ["a".to_owned(), "b".to_owned()];
        let running = [Held {
            gpu: Some(("a".into(), GpuUse::Whole)),
            cores: CoreUse::One,
            settling: false,
        }];
        assert_eq!(arrange(&[WHOLE], &running, &workers, ROOM), [Ok(1)]);
    }

    #[test]
    fn short_memory_holds_jobs_while_one_takes_its_own() {
        let room = Room {
            cores: 32,
            memory: Memory::Short,
        };
        let plan = arrange(&[ONE, SHARED], &[held(CPU)], &idle(3), room);
        assert_eq!(plan, [Ok(0), Err(QueueWait::Memory)]);
    }

    #[test]
    fn low_memory_holds_every_job_while_one_runs() {
        let room = Room {
            cores: 32,
            memory: Memory::Low,
        };
        let plan = arrange(&[ONE, SHARED], &[held(CPU)], &idle(3), room);
        assert_eq!(plan, [Err(QueueWait::Memory), Err(QueueWait::Memory)]);
        // With nothing running, a job starts all the same.
        assert_eq!(arrange(&[CPU], &[], &idle(1), room), [Ok(0)]);
    }

    #[test]
    fn without_a_free_worker_every_job_waits_for_one() {
        let plan = arrange(&[ONE, CPU], &[held(ONE)], &[], ROOM);
        assert_eq!(plan, [Err(QueueWait::Worker), Err(QueueWait::Worker)]);
    }
}
