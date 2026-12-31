//! Windows process & descendant WebView2 working-set measurement and idle memory trimming.
use serde::Serialize;
use tauri::State;

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MemoryStats {
    pub working_set_mb: f64,
    pub process_count: usize,
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MemoryTrimReport {
    pub before_mb: f64,
    pub after_mb: f64,
    pub reclaimed_mb: f64,
    pub process_count: usize,
}

#[cfg(windows)]
mod win {
    use std::collections::{HashMap, HashSet, VecDeque};

    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const INVALID_HANDLE_VALUE: isize = -1;
    const PROCESS_SET_QUOTA: u32 = 0x0100;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCountersEx {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetCurrentProcessId() -> u32;
        fn SetProcessWorkingSetSize(h_process: isize, min_size: usize, max_size: usize) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
        fn Process32FirstW(snapshot: isize, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snapshot: isize, entry: *mut ProcessEntry32W) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn CloseHandle(handle: isize) -> i32;
        fn K32GetProcessMemoryInfo(
            process: isize,
            counters: *mut ProcessMemoryCountersEx,
            cb: u32,
        ) -> i32;
    }

    fn descendant_pids(root_pid: u32) -> Vec<u32> {
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snap == INVALID_HANDLE_VALUE || snap == 0 {
            return Vec::new();
        }
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut entry = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0; 260],
        };
        if unsafe { Process32FirstW(snap, &mut entry) } != 0 {
            loop {
                children
                    .entry(entry.th32_parent_process_id)
                    .or_default()
                    .push(entry.th32_process_id);
                if unsafe { Process32NextW(snap, &mut entry) } == 0 {
                    break;
                }
            }
        }
        unsafe { CloseHandle(snap) };

        let mut seen = HashSet::new();
        seen.insert(root_pid);
        let mut out = Vec::new();
        let mut queue = VecDeque::new();
        queue.push_back((root_pid, 0u8));
        while let Some((pid, depth)) = queue.pop_front() {
            if depth >= 4 || out.len() >= 64 {
                continue;
            }
            if let Some(kids) = children.get(&pid) {
                for &kid in kids {
                    if seen.insert(kid) {
                        out.push(kid);
                        queue.push_back((kid, depth + 1));
                    }
                }
            }
        }
        out
    }

    // Bound by private_usage so shared msedge.dll isn't multi-counted across WebView2 children,
    // while still reflecting working-set trimming immediately.
    fn process_ws(handle: isize) -> usize {
        let mut counters = ProcessMemoryCountersEx {
            cb: std::mem::size_of::<ProcessMemoryCountersEx>() as u32,
            ..Default::default()
        };
        if unsafe { K32GetProcessMemoryInfo(handle, &mut counters, counters.cb) } != 0 {
            if counters.private_usage > 0 {
                counters.working_set_size.min(counters.private_usage)
            } else {
                counters.working_set_size
            }
        } else {
            0
        }
    }

    fn sum_tree(me: isize, kids: &[u32]) -> (usize, usize) {
        let mut total = process_ws(me);
        let mut count = 1usize;
        for &pid in kids {
            let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            if h != 0 {
                let ws = process_ws(h);
                if ws > 0 {
                    total = total.saturating_add(ws);
                    count += 1;
                }
                unsafe { CloseHandle(h) };
            }
        }
        (total, count)
    }

    pub fn stats() -> (usize, usize) {
        let me = unsafe { GetCurrentProcess() };
        let kids = descendant_pids(unsafe { GetCurrentProcessId() });
        sum_tree(me, &kids)
    }

    pub fn trim_all() -> (usize, usize, usize) {
        let me = unsafe { GetCurrentProcess() };
        let kids = descendant_pids(unsafe { GetCurrentProcessId() });
        let (before, _) = sum_tree(me, &kids);
        unsafe { SetProcessWorkingSetSize(me, usize::MAX, usize::MAX) };
        for &pid in &kids {
            let h = unsafe {
                OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)
            };
            if h != 0 {
                unsafe {
                    SetProcessWorkingSetSize(h, usize::MAX, usize::MAX);
                    CloseHandle(h);
                }
            }
        }
        let (after, count) = sum_tree(me, &kids);
        (before, after, count)
    }
}

fn to_mb(bytes: usize) -> f64 {
    ((bytes as f64) / (1024.0 * 1024.0) * 10.0).round() / 10.0
}

pub fn trim_now(native: &crate::native::Native) -> MemoryTrimReport {
    native.trim_idle_pools();
    #[cfg(windows)]
    {
        let (before, after, process_count) = win::trim_all();
        let before_mb = to_mb(before);
        let after_mb = to_mb(after);
        MemoryTrimReport {
            before_mb,
            after_mb,
            reclaimed_mb: ((before_mb - after_mb).max(0.0) * 10.0).round() / 10.0,
            process_count,
        }
    }
    #[cfg(not(windows))]
    {
        MemoryTrimReport {
            before_mb: 0.0,
            after_mb: 0.0,
            reclaimed_mb: 0.0,
            process_count: 1,
        }
    }
}

#[tauri::command]
pub fn memory_stats() -> MemoryStats {
    #[cfg(windows)]
    {
        let (bytes, process_count) = win::stats();
        MemoryStats {
            working_set_mb: to_mb(bytes),
            process_count,
        }
    }
    #[cfg(not(windows))]
    {
        MemoryStats {
            working_set_mb: 0.0,
            process_count: 1,
        }
    }
}

#[tauri::command]
pub fn trim_memory(native: State<'_, crate::native::Native>) -> MemoryTrimReport {
    trim_now(&native)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_positive_working_set_and_trims_safely() {
        let stats = memory_stats();
        #[cfg(windows)]
        {
            assert!(stats.working_set_mb > 0.0);
            assert!(stats.process_count >= 1);
        }
        let native = crate::native::Native::default();
        let report = trim_now(&native);
        assert!(report.after_mb >= 0.0);
        assert!(report.reclaimed_mb >= 0.0);
    }
}
