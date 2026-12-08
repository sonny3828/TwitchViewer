use crate::models::state::MemoryMetrics;

#[cfg(windows)]
pub fn current_process_memory() -> MemoryMetrics {
    use std::mem::size_of;
    use windows::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;

    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    counters.cb = cb;

    let ok = unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
            cb,
        )
        .as_bool()
    };

    if ok {
        const MIB: f64 = 1024.0 * 1024.0;
        MemoryMetrics {
            working_set_mb: ((counters.WorkingSetSize as f64 / MIB) * 10.0).round() / 10.0,
            private_bytes_mb: ((counters.PrivateUsage as f64 / MIB) * 10.0).round() / 10.0,
        }
    } else {
        MemoryMetrics::default()
    }
}

#[cfg(target_os = "linux")]
pub fn current_process_memory() -> MemoryMetrics {
    if let Ok(statm) = std::fs::read_to_string("/proc/self/statm") {
        let mut parts = statm.split_whitespace();
        let _size_pages = parts.next();
        let rss_pages = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        let shared_pages = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        let page_size: u64 = 4096;
        const MIB: f64 = 1024.0 * 1024.0;
        let rss_mb = ((rss_pages.saturating_mul(page_size) as f64 / MIB) * 10.0).round() / 10.0;
        let priv_pages = rss_pages.saturating_sub(shared_pages);
        let priv_mb = ((priv_pages.saturating_mul(page_size) as f64 / MIB) * 10.0).round() / 10.0;
        return MemoryMetrics {
            working_set_mb: rss_mb,
            private_bytes_mb: priv_mb,
        };
    }
    MemoryMetrics::default()
}

#[cfg(all(not(windows), not(target_os = "linux")))]
pub fn current_process_memory() -> MemoryMetrics {
    MemoryMetrics::default()
}
