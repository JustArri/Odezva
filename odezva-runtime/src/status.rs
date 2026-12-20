//! How busy a job service is, for clients that choose among several: its
//! queue against its worker slots, and the machine's load.

use serde::Serialize;
use std::fs;
use utoipa::ToSchema;

/// What `GET /api/status` answers.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ServiceStatus {
    /// This service's name for people: `--name`, or the machine's host name.
    pub name: String,
    pub version: String,
    /// Tells services apart, whatever address a client knows them by: new
    /// each time the service starts.
    pub instance: String,
    /// Jobs it runs at once.
    pub workers: usize,
    pub running: usize,
    /// Jobs waiting for a worker.
    pub queued: usize,
    pub machine: Machine,
}

/// The machine a job service runs on. Values it cannot read, such as on a
/// system without `/proc`, are absent.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Machine {
    /// Logical CPUs.
    pub cores: usize,
    /// The number of processes running or waiting for a CPU, averaged over
    /// the last minute; `cores` of it means every CPU busy.
    pub load: Option<f64>,
    /// Bytes.
    pub memory_total: Option<u64>,
    /// Bytes that can be had without swapping.
    pub memory_available: Option<u64>,
}

impl Machine {
    pub fn read() -> Self {
        let meminfo = fs::read_to_string("/proc/meminfo").ok();
        let field = |key: &str| {
            meminfo.as_deref()?.lines().find_map(|line| {
                let rest = line.strip_prefix(key)?.strip_prefix(':')?;
                let kib: u64 = rest.trim().strip_suffix("kB")?.trim().parse().ok()?;
                Some(kib * 1024)
            })
        };
        Self {
            cores: std::thread::available_parallelism().map_or(1, |n| n.get()),
            load: fs::read_to_string("/proc/loadavg")
                .ok()
                .and_then(|text| text.split_whitespace().next()?.parse().ok()),
            memory_total: field("MemTotal"),
            memory_available: field("MemAvailable"),
        }
    }
}

/// The machine's host name, or `None` where it cannot be read.
pub fn host_name() -> Option<String> {
    ["/proc/sys/kernel/hostname", "/etc/hostname"]
        .iter()
        .find_map(|path| fs::read_to_string(path).ok())
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_machine_reports_what_it_can() {
        let machine = Machine::read();
        assert!(machine.cores >= 1);
        if cfg!(target_os = "linux") {
            assert!(machine.load.is_some_and(|load| load >= 0.0));
            let (total, available) = (
                machine.memory_total.unwrap(),
                machine.memory_available.unwrap(),
            );
            assert!(available <= total && total > 0);
        }
    }
}
