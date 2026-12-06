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

#[cfg(not(windows))]
pub fn current_process_memory() -> MemoryMetrics {
    MemoryMetrics::default()
}
