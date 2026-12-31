use std::time::{Duration, Instant};

use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System};

const MIN_SAMPLE_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessUsage {
    /// Share of all logical cores, `None` until two samples exist.
    pub cpu_pct: Option<f32>,
    pub memory_bytes: u64,
}

/// Traffic counters of one QUIC connection, growing since it was opened.
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkStats {
    pub uptime_ms: u64,
    pub tx_bytes: u64,
    pub rx_bytes: u64,
    pub tx_packets: u64,
    pub rx_packets: u64,
    pub lost_packets: u64,
    pub rtt_ms: u32,
}

impl LinkStats {
    pub fn from_connection(conn: &quinn::Connection, uptime: Duration) -> Self {
        let stats = conn.stats();
        Self {
            uptime_ms: uptime.as_millis() as u64,
            tx_bytes: stats.udp_tx.bytes,
            rx_bytes: stats.udp_rx.bytes,
            tx_packets: stats.udp_tx.datagrams,
            rx_packets: stats.udp_rx.datagrams,
            lost_packets: stats.path.lost_packets,
            rtt_ms: stats.path.rtt.as_millis() as u32,
        }
    }
}

pub struct ProcessMonitor {
    /// `None` where the OS offers no process information.
    system: Option<System>,
    include_children: bool,
    last: Option<(Instant, ProcessUsage)>,
}

impl ProcessMonitor {
    /// `include_children` also counts helper processes such as the GUI webview.
    pub fn new(include_children: bool) -> Self {
        Self {
            system: System::new().ok(),
            include_children,
            last: None,
        }
    }

    pub fn sample(&mut self) -> ProcessUsage {
        if let Some((at, usage)) = self.last {
            if at.elapsed() < MIN_SAMPLE_INTERVAL {
                return usage;
            }
        }
        let Some(system) = self.system.as_mut() else {
            return ProcessUsage::default();
        };
        let root = Pid::from_u32(std::process::id());
        let only_root = [root];
        let targets = if self.include_children {
            ProcessesToUpdate::All
        } else {
            ProcessesToUpdate::Some(&only_root)
        };
        system.refresh_processes_specifics(
            targets,
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory(),
        );

        let mut cpu = 0.0;
        let mut memory_bytes = 0;
        for (pid, process) in system.processes() {
            // Linux lists threads as processes; counting them would repeat memory.
            if process.thread_kind().is_some() {
                continue;
            }
            if *pid == root || (self.include_children && descends_from(system, process, root)) {
                cpu += process.cpu_usage();
                memory_bytes += private_memory(pid.as_u32()).unwrap_or_else(|| process.memory());
            }
        }
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let usage = ProcessUsage {
            cpu_pct: self.last.map(|_| cpu / cores as f32),
            memory_bytes,
        };
        self.last = Some((Instant::now(), usage));
        usage
    }
}

/// Private working set, the figure Task Manager shows. The plain working set counts
/// shared pages in every process, which inflates the sum over the webview processes.
#[cfg(windows)]
fn private_memory(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    // SAFETY: the handle is checked and closed, and `size` matches the passed buffer.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut counters: PROCESS_MEMORY_COUNTERS_EX2 = std::mem::zeroed();
        let size = std::mem::size_of_val(&counters) as u32;
        let ok = GetProcessMemoryInfo(handle, std::ptr::from_mut(&mut counters).cast(), size);
        CloseHandle(handle);
        // Windows versions without this counter fail the call.
        (ok != 0).then_some(counters.PrivateWorkingSetSize as u64)
    }
}

#[cfg(not(windows))]
fn private_memory(_pid: u32) -> Option<u64> {
    None
}

fn descends_from(system: &System, process: &Process, root: Pid) -> bool {
    let Some(root_started) = system.process(root).map(Process::start_time) else {
        return false;
    };
    let mut current = process;
    for _ in 0..8 {
        // An older process with this parent PID belongs to a reused PID.
        if current.start_time() < root_started {
            return false;
        }
        let Some(parent) = current.parent() else {
            return false;
        };
        if parent == root {
            return true;
        }
        match system.process(parent) {
            Some(next) => current = next,
            None => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_processes_count_only_when_requested() {
        let mut command = if cfg!(windows) {
            let mut command = std::process::Command::new("ping");
            command.args(["-n", "10", "127.0.0.1"]);
            command
        } else {
            let mut command = std::process::Command::new("sleep");
            command.arg("10");
            command
        };
        let mut child = command.stdout(std::process::Stdio::null()).spawn().unwrap();

        let mut with_children = ProcessMonitor::new(true);
        let mut alone = ProcessMonitor::new(false);
        let total = with_children.sample().memory_bytes;
        let own = alone.sample().memory_bytes;
        child.kill().unwrap();
        child.wait().unwrap();

        assert!(own > 0);
        // The test process may grow between the samples, but by less than the child uses.
        assert!(total > own, "total {total}, own {own}");
    }
}
