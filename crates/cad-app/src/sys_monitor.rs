//! 系统与当前进程资源占用采样（Windows 原生 API / Linux `/proc` / macOS sysctl+mach）。
//!
//! 面板打开时每约 500ms 采样一次：系统 CPU、物理内存、提交内存、系统盘占用，
//! 以及 RustCAD 当前进程的 CPU、工作集/私有内存、峰值工作集、句柄数和运行时间。

use std::time::Instant;

/// 一次采样得到的资源快照（容量单位：字节）。
#[derive(Debug, Clone)]
pub(crate) struct ResourceSnapshot {
    /// CPU 需要两次采样求差值；首次采样时为 `false`。
    pub cpu_ready: bool,
    pub sys_cpu_percent: f32,
    pub logical_cpus: usize,
    pub sys_mem_used: u64,
    pub sys_mem_total: u64,
    pub sys_commit_used: u64,
    pub sys_commit_total: u64,
    pub disk_used: u64,
    pub disk_total: u64,
    pub proc_cpu_percent: f32,
    pub proc_working_set: u64,
    pub proc_private: u64,
    pub proc_peak_working_set: u64,
    pub proc_handles: u32,
    pub uptime_secs: u64,
    /// 非 Windows 平台可能无法采集完整数据。
    pub supported: bool,
}

impl Default for ResourceSnapshot {
    fn default() -> Self {
        Self {
            cpu_ready: false,
            sys_cpu_percent: 0.0,
            logical_cpus: 1,
            sys_mem_used: 0,
            sys_mem_total: 0,
            sys_commit_used: 0,
            sys_commit_total: 0,
            disk_used: 0,
            disk_total: 0,
            proc_cpu_percent: 0.0,
            proc_working_set: 0,
            proc_private: 0,
            proc_peak_working_set: 0,
            proc_handles: 0,
            uptime_secs: 0,
            supported: false,
        }
    }
}

/// 格式化字节数为易读文本。
pub(crate) fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let value = bytes as f64;
    if value >= GB {
        format!("{:.2} GB", value / GB)
    } else if value >= MB {
        format!("{:.1} MB", value / MB)
    } else if value >= KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{bytes} B")
    }
}

/// 格式化运行时长 `HH:MM:SS`。
pub(crate) fn format_uptime(secs: u64) -> String {
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    let seconds = secs % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

/// 百分比（0..=1 可超范围时自动钳制）用于进度条。
pub(crate) fn usage_ratio(used: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        (used as f64 / total as f64).clamp(0.0, 1.0) as f32
    }
}

pub(crate) fn percent_ratio(percent: f32) -> f32 {
    (percent / 100.0).clamp(0.0, 1.0)
}

/// 采样器：保存上一次 CPU 计数用于计算区间占用率。
pub(crate) struct SysMonitor {
    started: Instant,
    last_sample: Option<Instant>,
    snapshot: ResourceSnapshot,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    last_counters: Option<RawCounters>,
}

impl SysMonitor {
    pub(crate) fn new() -> Self {
        let mut monitor = Self {
            started: Instant::now(),
            last_sample: None,
            snapshot: ResourceSnapshot::default(),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            last_counters: None,
        };
        monitor.sample_now();
        monitor
    }

    /// 若距上次采样不足 400ms 则跳过；否则重新采样（供面板每帧调用）。
    pub(crate) fn refresh(&mut self) {
        if let Some(last) = self.last_sample {
            if last.elapsed().as_millis() < 400 {
                return;
            }
        }
        self.sample_now();
    }

    pub(crate) fn snapshot(&self) -> &ResourceSnapshot {
        &self.snapshot
    }

    fn sample_now(&mut self) {
        let uptime_secs = self.started.elapsed().as_secs();
        let elapsed_secs = self
            .last_sample
            .map(|instant| instant.elapsed().as_secs_f64())
            .unwrap_or(0.0);
        #[cfg(windows)]
        {
            let (snapshot, counters) = windows_impl::sample(self.last_counters, elapsed_secs);
            self.snapshot = snapshot;
            self.snapshot.uptime_secs = uptime_secs;
            self.last_counters = Some(counters);
        }
        #[cfg(target_os = "linux")]
        {
            let (snapshot, counters) = linux_impl::sample(self.last_counters, elapsed_secs);
            self.snapshot = snapshot;
            self.snapshot.uptime_secs = uptime_secs;
            self.last_counters = Some(counters);
        }
        #[cfg(target_os = "macos")]
        {
            let (snapshot, counters) = macos_impl::sample(self.last_counters, elapsed_secs);
            self.snapshot = snapshot;
            self.snapshot.uptime_secs = uptime_secs;
            self.last_counters = Some(counters);
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        {
            self.snapshot = ResourceSnapshot {
                logical_cpus: std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(1),
                uptime_secs,
                supported: false,
                ..ResourceSnapshot::default()
            };
        }
        self.last_sample = Some(Instant::now());
    }
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
#[derive(Clone, Copy)]
struct RawCounters {
    sys_idle: u64,
    sys_kernel: u64,
    sys_user: u64,
    proc_kernel: u64,
    proc_user: u64,
}

// ---------- Linux /proc 纯文本解析（同时供跨平台单元测试验证）----------

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProcStatCpu {
    pub idle: u64,
    pub system: u64,
    pub user: u64,
}

#[cfg(any(target_os = "linux", test))]
/// 解析 `/proc/stat` 首行 `cpu ...` 计数（user nice system idle iowait irq softirq steal）。
pub(crate) fn parse_proc_stat_cpu(text: &str) -> Option<ProcStatCpu> {
    let line = text.lines().find(|line| line.starts_with("cpu "))?;
    let values: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .take(8)
        .filter_map(|value| value.parse::<u64>().ok())
        .collect();
    if values.len() < 4 {
        return None;
    }
    let get = |index: usize| values.get(index).copied().unwrap_or(0);
    Some(ProcStatCpu {
        idle: get(3).saturating_add(get(4)),
        user: get(0).saturating_add(get(1)),
        system: get(2)
            .saturating_add(get(5))
            .saturating_add(get(6))
            .saturating_add(get(7)),
    })
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProcSelfCpu {
    pub user: u64,
    pub kernel: u64,
}

#[cfg(any(target_os = "linux", test))]
/// 解析 `/proc/self/stat` 的 utime / stime（需要先跳过 `(comm)` 字段）。
pub(crate) fn parse_proc_self_cpu(text: &str) -> Option<ProcSelfCpu> {
    let close = text.rfind(')')?;
    let fields: Vec<&str> = text[close + 1..].split_whitespace().collect();
    // ')' 之后第 1 个字段是 state（原字段 3），utime 为字段 14（下标 11），stime 为字段 15（下标 12）
    let user = fields.get(11)?.parse::<u64>().ok()?;
    let kernel = fields.get(12)?.parse::<u64>().ok()?;
    Some(ProcSelfCpu { user, kernel })
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LinuxMemInfo {
    pub total: u64,
    pub available: u64,
    pub commit_limit: u64,
    pub committed: u64,
}

#[cfg(any(target_os = "linux", test))]
/// 解析 `/proc/meminfo` 中的内存/提交字段（返回字节）。
pub(crate) fn parse_proc_meminfo(text: &str) -> LinuxMemInfo {
    let mut info = LinuxMemInfo::default();
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let kb = rest
            .split_whitespace()
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        let bytes = kb.saturating_mul(1024);
        match key.trim() {
            "MemTotal" => info.total = bytes,
            "MemAvailable" => info.available = bytes,
            "CommitLimit" => info.commit_limit = bytes,
            "Committed_AS" => info.committed = bytes,
            _ => {}
        }
    }
    info
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LinuxSelfStatus {
    pub rss: u64,
    pub peak_rss: u64,
    pub rss_anon: u64,
    pub vm_data: u64,
}

#[cfg(any(target_os = "linux", test))]
/// 解析 `/proc/self/status` 的 VmRSS / VmHWM / RssAnon / VmData（返回字节）。
pub(crate) fn parse_proc_self_status(text: &str) -> LinuxSelfStatus {
    let mut status = LinuxSelfStatus::default();
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let kb = rest
            .split_whitespace()
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        let bytes = kb.saturating_mul(1024);
        match key.trim() {
            "VmRSS" => status.rss = bytes,
            "VmHWM" => status.peak_rss = bytes,
            "RssAnon" => status.rss_anon = bytes,
            "VmData" => status.vm_data = bytes,
            _ => {}
        }
    }
    status
}

/// Linux 资源采样：/proc + statvfs，无需守护进程或额外运行时。
#[cfg(target_os = "linux")]
mod linux_impl {
    use super::{
        RawCounters, ResourceSnapshot, parse_proc_meminfo, parse_proc_self_cpu,
        parse_proc_self_status, parse_proc_stat_cpu,
    };
    use std::ffi::CString;

    pub(super) fn sample(
        last: Option<RawCounters>,
        _elapsed_secs: f64,
    ) -> (ResourceSnapshot, RawCounters) {
        let mut snapshot = ResourceSnapshot {
            logical_cpus: std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1),
            supported: true,
            ..ResourceSnapshot::default()
        };

        let cpu = std::fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|text| parse_proc_stat_cpu(&text))
            .unwrap_or_default();
        let proc_cpu = std::fs::read_to_string("/proc/self/stat")
            .ok()
            .and_then(|text| parse_proc_self_cpu(&text))
            .unwrap_or_default();
        let memory = std::fs::read_to_string("/proc/meminfo")
            .ok()
            .map(|text| parse_proc_meminfo(&text))
            .unwrap_or_default();
        snapshot.sys_mem_total = memory.total;
        snapshot.sys_mem_used = memory.total.saturating_sub(memory.available);
        snapshot.sys_commit_total = memory.commit_limit;
        snapshot.sys_commit_used = memory.committed;
        let status = std::fs::read_to_string("/proc/self/status")
            .ok()
            .map(|text| parse_proc_self_status(&text))
            .unwrap_or_default();
        snapshot.proc_working_set = status.rss;
        snapshot.proc_peak_working_set = status.peak_rss;
        snapshot.proc_private = if status.rss_anon > 0 {
            status.rss_anon
        } else {
            status.vm_data
        };
        snapshot.proc_handles = std::fs::read_dir("/proc/self/fd")
            .map(|entries| entries.count() as u32)
            .unwrap_or(0);

        // 根分区磁盘占用（statvfs）；失败时面板显示为不可用
        if let Ok(root) = CString::new("/") {
            unsafe {
                let mut stat: libc::statvfs = std::mem::zeroed();
                if libc::statvfs(root.as_ptr(), &mut stat) == 0 {
                    let block_size = if stat.f_frsize > 0 {
                        stat.f_frsize as u64
                    } else {
                        stat.f_bsize as u64
                    };
                    snapshot.disk_total = (stat.f_blocks as u64).saturating_mul(block_size);
                    let free = (stat.f_bfree as u64).saturating_mul(block_size);
                    snapshot.disk_used = snapshot.disk_total.saturating_sub(free);
                }
            }
        }

        let current = RawCounters {
            sys_idle: cpu.idle,
            sys_kernel: cpu.system,
            sys_user: cpu.user,
            proc_kernel: proc_cpu.kernel,
            proc_user: proc_cpu.user,
        };
        if let Some(prev) = last {
            let delta_idle = current.sys_idle.saturating_sub(prev.sys_idle);
            let delta_kernel = current.sys_kernel.saturating_sub(prev.sys_kernel);
            let delta_user = current.sys_user.saturating_sub(prev.sys_user);
            let total = delta_kernel.saturating_add(delta_user);
            if total > 0 {
                let busy = total.saturating_sub(delta_idle);
                snapshot.sys_cpu_percent = (busy as f64 / total as f64 * 100.0) as f32;
                let proc_delta = current
                    .proc_kernel
                    .saturating_sub(prev.proc_kernel)
                    .saturating_add(current.proc_user.saturating_sub(prev.proc_user));
                snapshot.proc_cpu_percent = (proc_delta as f64 / total as f64 * 100.0) as f32;
                snapshot.cpu_ready = true;
            }
        }
        (snapshot, current)
    }
}

/// macOS 资源采样：mach host_statistics / sysctl / getrusage / statvfs。
#[cfg(target_os = "macos")]
mod macos_impl {
    use super::{RawCounters, ResourceSnapshot};
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct HostCpuLoadInfo {
        cpu_ticks: [u32; 4],
    }

    unsafe extern "C" {
        fn mach_host_self() -> libc::mach_port_t;
    }

    fn sysctl_u64(name: &std::ffi::CStr) -> Option<u64> {
        let mut value: u64 = 0;
        let mut size = size_of::<u64>();
        let ok = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                &mut value as *mut u64 as *mut c_void,
                &mut size,
                std::ptr::null_mut(),
                0,
            ) == 0
        };
        (ok && size == size_of::<u64>()).then_some(value)
    }

    fn system_cpu_ticks() -> Option<HostCpuLoadInfo> {
        unsafe {
            let host = mach_host_self();
            let mut info = HostCpuLoadInfo::default();
            let mut count = libc::HOST_CPU_LOAD_INFO_COUNT;
            let result = libc::host_statistics(
                host,
                libc::HOST_CPU_LOAD_INFO,
                &mut info as *mut HostCpuLoadInfo as libc::host_info_t,
                &mut count,
            );
            (result == libc::KERN_SUCCESS).then_some(info)
        }
    }

    fn system_memory_used() -> u64 {
        let Some(total) = sysctl_u64(c"hw.memsize") else {
            return 0;
        };
        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if page_size <= 0 {
            return 0;
        }
        let page_size = page_size as u64;
        unsafe {
            let host = mach_host_self();
            let mut info: libc::vm_statistics64 = zeroed();
            let mut count = libc::HOST_VM_INFO64_COUNT;
            let result = libc::host_statistics64(
                host,
                libc::HOST_VM_INFO64,
                &mut info as *mut libc::vm_statistics64 as libc::host_info64_t,
                &mut count,
            );
            if result != libc::KERN_SUCCESS {
                return 0;
            }
            let used_pages = info.active_count as u64
                + info.wire_count as u64
                + info.compressor_page_count as u64;
            used_pages.saturating_mul(page_size).min(total)
        }
    }

    pub(super) fn sample(
        last: Option<RawCounters>,
        elapsed_secs: f64,
    ) -> (ResourceSnapshot, RawCounters) {
        let logical_cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        let mut snapshot = ResourceSnapshot {
            logical_cpus,
            supported: true,
            ..ResourceSnapshot::default()
        };

        if let Some(total) = sysctl_u64(c"hw.memsize") {
            snapshot.sys_mem_total = total;
            snapshot.sys_mem_used = system_memory_used();
        }

        // 根分区磁盘占用
        unsafe {
            let root = c"/";
            let mut stat: libc::statvfs = zeroed();
            if libc::statvfs(root.as_ptr(), &mut stat) == 0 {
                let block_size = if stat.f_frsize > 0 {
                    stat.f_frsize as u64
                } else {
                    stat.f_bsize as u64
                };
                snapshot.disk_total = (stat.f_blocks as u64).saturating_mul(block_size);
                let free = (stat.f_bfree as u64).saturating_mul(block_size);
                snapshot.disk_used = snapshot.disk_total.saturating_sub(free);
            }
        }

        // 当前进程 CPU 时间（微秒）与峰值内存（macOS 上 ru_maxrss 单位为字节）
        let mut proc_user_us = 0u64;
        let mut proc_kernel_us = 0u64;
        let mut peak_rss = 0u64;
        unsafe {
            let mut usage: libc::rusage = zeroed();
            if libc::getrusage(libc::RUSAGE_SELF, &mut usage) == 0 {
                proc_user_us = (usage.ru_utime.tv_sec as u64)
                    .saturating_mul(1_000_000)
                    .saturating_add(usage.ru_utime.tv_usec as u64);
                proc_kernel_us = (usage.ru_stime.tv_sec as u64)
                    .saturating_mul(1_000_000)
                    .saturating_add(usage.ru_stime.tv_usec as u64);
                peak_rss = usage.ru_maxrss.max(0) as u64;
            }
            let mut info: libc::rusage_info_v4 = zeroed();
            let mut buffer: libc::rusage_info_t =
                &mut info as *mut libc::rusage_info_v4 as *mut c_void;
            if libc::proc_pid_rusage(std::process::id() as i32, libc::RUSAGE_INFO_V4, &mut buffer)
                == 0
            {
                snapshot.proc_working_set = info.ri_resident_size;
                snapshot.proc_private = info.ri_phys_footprint;
                snapshot.proc_peak_working_set = info.ri_lifetime_max_phys_footprint;
            }
            if snapshot.proc_peak_working_set == 0 {
                snapshot.proc_peak_working_set = peak_rss;
            }
            if snapshot.proc_working_set == 0 {
                snapshot.proc_working_set = peak_rss;
            }
        }
        snapshot.proc_handles = std::fs::read_dir("/dev/fd")
            .map(|entries| entries.count() as u32)
            .unwrap_or(0);

        let cpu = system_cpu_ticks().unwrap_or_default();
        let current = RawCounters {
            sys_idle: cpu.cpu_ticks[2] as u64,
            sys_kernel: cpu.cpu_ticks[1] as u64,
            sys_user: (cpu.cpu_ticks[0] as u64).saturating_add(cpu.cpu_ticks[3] as u64),
            proc_kernel: proc_kernel_us,
            proc_user: proc_user_us,
        };
        if let Some(prev) = last {
            let delta_idle = current.sys_idle.saturating_sub(prev.sys_idle);
            let delta_kernel = current.sys_kernel.saturating_sub(prev.sys_kernel);
            let delta_user = current.sys_user.saturating_sub(prev.sys_user);
            let total = delta_idle
                .saturating_add(delta_kernel)
                .saturating_add(delta_user);
            if total > 0 {
                let busy = total.saturating_sub(delta_idle);
                snapshot.sys_cpu_percent = (busy as f64 / total as f64 * 100.0) as f32;
                snapshot.cpu_ready = true;
            }
            let proc_delta_us = current
                .proc_kernel
                .saturating_sub(prev.proc_kernel)
                .saturating_add(current.proc_user.saturating_sub(prev.proc_user));
            if elapsed_secs > 0.0 && logical_cpus > 0 {
                snapshot.proc_cpu_percent =
                    ((proc_delta_us as f64 / 1_000_000.0) / elapsed_secs / logical_cpus as f64
                        * 100.0) as f32;
            }
        }
        (snapshot, current)
    }
}

#[cfg(windows)]
mod windows_impl {
    use super::{RawCounters, ResourceSnapshot};
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    impl FileTime {
        fn value(self) -> u64 {
            ((self.high as u64) << 32) | self.low as u64
        }
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct MemoryStatusEx {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct ProcessMemoryCountersEx {
        cb: u32,
        page_fault_count: u32,
        peak_working_set: usize,
        working_set: usize,
        quota_peak_paged: usize,
        quota_paged: usize,
        quota_peak_non_paged: usize,
        quota_non_paged: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
        fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
        fn GetProcessTimes(
            process: *mut c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
        fn GetProcessHandleCount(process: *mut c_void, count: *mut u32) -> i32;
        fn GetDiskFreeSpaceExW(
            directory: *const u16,
            free_available: *mut u64,
            total_bytes: *mut u64,
            total_free: *mut u64,
        ) -> i32;
    }

    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCountersEx,
            cb: u32,
        ) -> i32;
    }

    pub(super) fn sample(
        last: Option<RawCounters>,
        _elapsed_secs: f64,
    ) -> (ResourceSnapshot, RawCounters) {
        let mut snapshot = ResourceSnapshot {
            logical_cpus: std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1),
            supported: true,
            ..ResourceSnapshot::default()
        };
        unsafe {
            let process = GetCurrentProcess();

            // 系统内存
            let mut memory: MemoryStatusEx = zeroed();
            memory.length = size_of::<MemoryStatusEx>() as u32;
            if GlobalMemoryStatusEx(&mut memory) != 0 {
                snapshot.sys_mem_total = memory.total_phys;
                snapshot.sys_mem_used = memory.total_phys.saturating_sub(memory.avail_phys);
                snapshot.sys_commit_total = memory.total_page_file;
                snapshot.sys_commit_used = memory
                    .total_page_file
                    .saturating_sub(memory.avail_page_file);
            }

            // 系统 CPU（idle / kernel / user）
            let mut idle = FileTime::default();
            let mut kernel = FileTime::default();
            let mut user = FileTime::default();
            let sys_ok = GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0;

            // 当前进程 CPU
            let mut creation = FileTime::default();
            let mut exit = FileTime::default();
            let mut proc_kernel = FileTime::default();
            let mut proc_user = FileTime::default();
            let proc_ok = GetProcessTimes(
                process,
                &mut creation,
                &mut exit,
                &mut proc_kernel,
                &mut proc_user,
            ) != 0;

            // 当前进程内存
            let mut counters: ProcessMemoryCountersEx = zeroed();
            counters.cb = size_of::<ProcessMemoryCountersEx>() as u32;
            if GetProcessMemoryInfo(process, &mut counters, counters.cb) != 0 {
                snapshot.proc_working_set = counters.working_set as u64;
                snapshot.proc_private = counters.private_usage as u64;
                snapshot.proc_peak_working_set = counters.peak_working_set as u64;
            }

            // 当前进程句柄数
            let mut handles = 0u32;
            if GetProcessHandleCount(process, &mut handles) != 0 {
                snapshot.proc_handles = handles;
            }

            // 系统盘（SystemDrive，默认 C:）
            let system_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
            let root: Vec<u16> = format!("{system_drive}\\")
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let mut free_available = 0u64;
            let mut total_bytes = 0u64;
            let mut total_free = 0u64;
            if GetDiskFreeSpaceExW(
                root.as_ptr(),
                &mut free_available,
                &mut total_bytes,
                &mut total_free,
            ) != 0
            {
                snapshot.disk_total = total_bytes;
                snapshot.disk_used = total_bytes.saturating_sub(total_free);
            }

            let current = RawCounters {
                sys_idle: if sys_ok { idle.value() } else { 0 },
                sys_kernel: if sys_ok { kernel.value() } else { 0 },
                sys_user: if sys_ok { user.value() } else { 0 },
                proc_kernel: if proc_ok { proc_kernel.value() } else { 0 },
                proc_user: if proc_ok { proc_user.value() } else { 0 },
            };

            if let Some(prev) = last {
                let delta_idle = current.sys_idle.saturating_sub(prev.sys_idle);
                let delta_kernel = current.sys_kernel.saturating_sub(prev.sys_kernel);
                let delta_user = current.sys_user.saturating_sub(prev.sys_user);
                // GetSystemTimes 的 kernel 时间包含 idle 时间
                let total = delta_kernel.saturating_add(delta_user);
                if total > 0 {
                    let busy = total.saturating_sub(delta_idle);
                    snapshot.sys_cpu_percent = (busy as f64 / total as f64 * 100.0) as f32;
                    let proc_delta = current
                        .proc_kernel
                        .saturating_sub(prev.proc_kernel)
                        .saturating_add(current.proc_user.saturating_sub(prev.proc_user));
                    snapshot.proc_cpu_percent = (proc_delta as f64 / total as f64 * 100.0) as f32;
                    snapshot.cpu_ready = true;
                }
            }
            (snapshot, current)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bytes_and_uptime() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_bytes(3 * 1024 * 1024 * 1024), "3.00 GB");
        assert_eq!(format_uptime(0), "00:00:00");
        assert_eq!(format_uptime(3661), "01:01:01");
        assert_eq!(format_uptime(90_000), "25:00:00");
    }

    #[test]
    fn usage_ratio_handles_zero_and_clamps() {
        assert_eq!(usage_ratio(5, 0), 0.0);
        assert!((usage_ratio(1, 4) - 0.25).abs() < 1e-6);
        assert_eq!(usage_ratio(10, 5), 1.0);
        assert_eq!(percent_ratio(50.0), 0.5);
        assert_eq!(percent_ratio(200.0), 1.0);
    }

    #[test]
    fn parses_linux_proc_formats() {
        let stat = "cpu  100 20 30 400 50 6 7 8 0 0\ncpu0 1 2 3 4\n";
        let cpu = parse_proc_stat_cpu(stat).expect("cpu");
        assert_eq!(cpu.user, 120);
        assert_eq!(cpu.system, 51);
        assert_eq!(cpu.idle, 450);

        let self_stat = "1234 (my (odd) comm) S 1 2 3 4 5 6 7 8 9 10 11 12 13 900 45 0 0\n";
        // ')' 后字段：S(0) 1 2 3 4 5 6 7 8 9 11(11) 12(12) 13 900 45
        let proc = parse_proc_self_cpu(self_stat).expect("self stat");
        assert_eq!(proc.user, 11);
        assert_eq!(proc.kernel, 12);

        let meminfo = "MemTotal:       16384000 kB\nMemAvailable:    8192000 kB\nCommitLimit:    8192000 kB\nCommitted_AS:   2048000 kB\n";
        let mem = parse_proc_meminfo(meminfo);
        assert_eq!(mem.total, 16384000 * 1024);
        assert_eq!(mem.available, 8192000 * 1024);
        assert_eq!(mem.commit_limit, 8192000 * 1024);
        assert_eq!(mem.committed, 2048000 * 1024);

        let status = "Name:\tRustCAD\nVmHWM:\t 204800 kB\nVmRSS:\t 102400 kB\nRssAnon:\t  51200 kB\nVmData:\t  60000 kB\n";
        let st = parse_proc_self_status(status);
        assert_eq!(st.rss, 102400 * 1024);
        assert_eq!(st.peak_rss, 204800 * 1024);
        assert_eq!(st.rss_anon, 51200 * 1024);
        assert_eq!(st.vm_data, 60000 * 1024);
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn samples_system_and_process_resources() {
        let mut monitor = SysMonitor::new();
        std::thread::sleep(std::time::Duration::from_millis(450));
        monitor.refresh();
        let snapshot = monitor.snapshot();
        assert!(snapshot.supported);
        assert!(snapshot.sys_mem_total > 0);
        assert!(snapshot.sys_mem_used > 0 && snapshot.sys_mem_used <= snapshot.sys_mem_total);
        assert!(snapshot.proc_working_set > 0);
        assert!(snapshot.proc_private > 0);
        assert!(snapshot.proc_handles > 0);
        assert!(snapshot.logical_cpus >= 1);
        assert!(
            snapshot.cpu_ready,
            "CPU delta should be available after refresh"
        );
        assert!(snapshot.sys_cpu_percent.is_finite() && snapshot.sys_cpu_percent >= 0.0);
        assert!(snapshot.proc_cpu_percent.is_finite() && snapshot.proc_cpu_percent >= 0.0);
        if snapshot.disk_total > 0 {
            assert!(snapshot.disk_used <= snapshot.disk_total);
        }
    }
}
