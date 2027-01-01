use crate::constants;
use crate::logger::{self, OptimizationAreaLog, OptimizationLog};
use crate::types::{MemoryAreas, MemoryUnit, OptimizationReason};
use crate::win32::{
    self, MemoryCombineInformationEx, OsVersion, SystemFileCacheInformation32,
    SystemFileCacheInformation64,
};
use std::collections::BTreeSet;
use std::ffi::c_void;
use std::fmt;
use std::mem::size_of;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct MemorySize {
    pub bytes: u64,
    pub value: f64,
    pub unit: MemoryUnit,
    pub percentage: u8,
}

impl MemorySize {
    pub fn from_bytes(bytes: u64, percentage: u8) -> Self {
        let (value, unit) = bytes_to_unit(bytes);
        Self {
            bytes,
            value,
            unit,
            percentage,
        }
    }
}

impl fmt::Display for MemorySize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.1} {} ({}%)", self.value, self.unit, self.percentage)
    }
}

#[derive(Clone, Debug)]
pub struct MemoryStats {
    pub total: MemorySize,
    pub used: MemorySize,
    pub free: MemorySize,
}

impl MemoryStats {
    pub fn new(free_bytes: u64, total_bytes: u64, used_pct: Option<u8>) -> Self {
        let used_bytes = total_bytes.saturating_sub(free_bytes);
        let pct = match used_pct {
            Some(p) => p.min(100),
            None => {
                if total_bytes > 0 {
                    ((used_bytes as f64 * 100.0) / total_bytes as f64) as u8
                } else {
                    0
                }
            }
        };
        let free_pct = 100u8.saturating_sub(pct);

        Self {
            total: MemorySize::from_bytes(total_bytes, 100),
            used: MemorySize::from_bytes(used_bytes, pct),
            free: MemorySize::from_bytes(free_bytes, free_pct),
        }
    }
}

#[derive(Clone, Debug)]
pub struct MemorySnapshot {
    pub physical: MemoryStats,
    pub virtual_mem: MemoryStats,
}

impl Default for MemorySnapshot {
    fn default() -> Self {
        Self {
            physical: MemoryStats::new(0, 0, Some(0)),
            virtual_mem: MemoryStats::new(0, 0, Some(0)),
        }
    }
}

impl MemorySnapshot {
    pub fn capture() -> Self {
        match win32::query_memory_status() {
            Ok(st) => Self {
                physical: MemoryStats::new(
                    st.ullAvailPhys,
                    st.ullTotalPhys,
                    Some(st.dwMemoryLoad.min(100) as u8),
                ),
                virtual_mem: MemoryStats::new(st.ullAvailPageFile, st.ullTotalPageFile, None),
            },
            Err(err) => {
                logger::error(&err);
                Self::default()
            }
        }
    }
}

fn bytes_to_unit(bytes: u64) -> (f64, MemoryUnit) {
    const UNITS: [MemoryUnit; 7] = [
        MemoryUnit::B,
        MemoryUnit::KB,
        MemoryUnit::MB,
        MemoryUnit::GB,
        MemoryUnit::TB,
        MemoryUnit::PB,
        MemoryUnit::EB,
    ];
    if bytes == 0 {
        return (0.0, MemoryUnit::B);
    }
    let mut val = bytes as f64;
    let mut idx = 0usize;
    while val >= 1024.0 && idx + 1 < UNITS.len() {
        val /= 1024.0;
        idx += 1;
    }
    (val, UNITS[idx])
}

pub fn optimize<F>(
    reason: OptimizationReason,
    areas: MemoryAreas,
    exclusions: &BTreeSet<String>,
    mut on_progress: F,
) where
    F: FnMut(u8, &str),
{
    if areas.is_empty() {
        return;
    }

    let os = OsVersion::current();
    let mut step = 0u8;
    let mut ok_logs = Vec::new();
    let mut err_logs = Vec::new();
    let mut ok_time = Duration::ZERO;
    let mut err_time = Duration::ZERO;

    let mut run_step = |label: &str, f: &dyn Fn() -> Result<(), String>| {
        step = step.saturating_add(1);
        on_progress(step, label);
        let started = Instant::now();
        let res = f();
        let elapsed = started.elapsed();
        let duration_str = format!("{:.1} seconds", elapsed.as_secs_f64());

        match res {
            Ok(()) => {
                ok_time += elapsed;
                ok_logs.push(OptimizationAreaLog {
                    name: label.to_string(),
                    duration: duration_str,
                    error: None,
                });
            }
            Err(err) => {
                err_time += elapsed;
                err_logs.push(OptimizationAreaLog {
                    name: label.to_string(),
                    duration: duration_str,
                    error: Some(err),
                });
            }
        }
        std::thread::sleep(Duration::from_millis(60));
    };

    if areas.contains(MemoryAreas::WORKING_SET) {
        run_step("Working Set", &|| optimize_working_set(os, exclusions));
    }

    if areas.contains(MemoryAreas::SYSTEM_FILE_CACHE) {
        run_step("System File Cache", &|| optimize_system_file_cache(os));
    }

    if areas.contains(MemoryAreas::MODIFIED_PAGE_LIST) {
        run_step("Modified Page List", &|| optimize_modified_page_list(os));
    }

    if areas.contains(MemoryAreas::STANDBY_LIST)
        || areas.contains(MemoryAreas::STANDBY_LIST_LOW_PRIORITY)
    {
        let low_prio = areas.contains(MemoryAreas::STANDBY_LIST_LOW_PRIORITY)
            && !areas.contains(MemoryAreas::STANDBY_LIST);
        let label = if low_prio {
            "Standby List (Low Priority)"
        } else {
            "Standby List"
        };
        run_step(label, &|| optimize_standby_list(os, low_prio));
    }

    if areas.contains(MemoryAreas::COMBINED_PAGE_LIST) {
        run_step("Combined Page List", &|| optimize_combined_page_list(os));
    }

    if areas.contains(MemoryAreas::REGISTRY_CACHE) {
        run_step("Registry Cache", &|| optimize_registry_cache(os));
    }

    if areas.contains(MemoryAreas::MODIFIED_FILE_CACHE) {
        run_step("Modified File Cache", &|| optimize_modified_file_cache(os));
    }

    step = step.saturating_add(1);
    on_progress(step, "Garbage Collector");
    win32::empty_self_working_set();

    let reason_str = reason.to_string();
    if !ok_logs.is_empty() {
        let log_entry = OptimizationLog {
            reason: reason_str.clone(),
            duration: format!("{:.1} seconds", ok_time.as_secs_f64()),
            memory_areas: ok_logs,
        };
        logger::log(logger::LogLevel::Info, "Memory optimized", Some(&log_entry));
    }

    if !err_logs.is_empty() {
        let log_entry = OptimizationLog {
            reason: reason_str,
            duration: format!("{:.1} seconds", err_time.as_secs_f64()),
            memory_areas: err_logs,
        };
        logger::log(
            logger::LogLevel::Error,
            "Memory optimization error",
            Some(&log_entry),
        );
    }
}

fn optimize_working_set(os: OsVersion, exclusions: &BTreeSet<String>) -> Result<(), String> {
    if !os.is_xp_or_greater() {
        return Err("Working Set optimization requires Windows XP or greater".to_string());
    }

    if win32::enable_privilege(constants::SE_DEBUG_PRIVILEGE).is_ok() {
        win32::empty_working_sets_with_exclusions(exclusions)
    } else if exclusions.is_empty() {
        win32::enable_privilege(constants::SE_PROFILE_SINGLE_PROCESS_PRIVILEGE)?;
        let cmd = constants::MEMORY_EMPTY_WORKING_SETS;
        win32::nt_set_system_information(
            constants::SYSTEM_MEMORY_LIST_INFORMATION,
            &cmd as *const i32 as *const c_void,
            size_of::<i32>() as u32,
        )
    } else {
        Err("SeDebugPrivilege required when process exclusions are configured".to_string())
    }
}

fn optimize_system_file_cache(os: OsVersion) -> Result<(), String> {
    if !os.is_xp_or_greater() {
        return Err("System File Cache optimization requires Windows XP or greater".to_string());
    }

    win32::enable_privilege(constants::SE_INCREASE_QUOTA_PRIVILEGE)?;

    if os.is_64bit {
        let info = SystemFileCacheInformation64 {
            current_size: 0,
            peak_size: 0,
            page_fault_count: 0,
            minimum_working_set: -1,
            maximum_working_set: -1,
            current_size_including_transition_in_pages: 0,
            peak_size_including_transition_in_pages: 0,
            transition_repurpose_count: 0,
            flags: 0,
        };
        win32::nt_set_system_information(
            constants::SYSTEM_FILE_CACHE_INFORMATION,
            &info as *const SystemFileCacheInformation64 as *const c_void,
            size_of::<SystemFileCacheInformation64>() as u32,
        )?;
    } else {
        let info = SystemFileCacheInformation32 {
            current_size: 0,
            peak_size: 0,
            page_fault_count: 0,
            minimum_working_set: i32::MAX,
            maximum_working_set: i32::MAX,
            current_size_including_transition_in_pages: 0,
            peak_size_including_transition_in_pages: 0,
            transition_repurpose_count: 0,
            flags: 0,
        };
        win32::nt_set_system_information(
            constants::SYSTEM_FILE_CACHE_INFORMATION,
            &info as *const SystemFileCacheInformation32 as *const c_void,
            size_of::<SystemFileCacheInformation32>() as u32,
        )?;
    }

    win32::set_system_file_cache_flush()
}

fn optimize_modified_page_list(os: OsVersion) -> Result<(), String> {
    if !os.is_vista_or_greater() {
        return Err("Modified Page List optimization requires Windows Vista or greater".to_string());
    }
    win32::enable_privilege(constants::SE_PROFILE_SINGLE_PROCESS_PRIVILEGE)?;
    let cmd = constants::MEMORY_FLUSH_MODIFIED_LIST;
    win32::nt_set_system_information(
        constants::SYSTEM_MEMORY_LIST_INFORMATION,
        &cmd as *const i32 as *const c_void,
        size_of::<i32>() as u32,
    )
}

fn optimize_standby_list(os: OsVersion, low_priority: bool) -> Result<(), String> {
    if !os.is_vista_or_greater() {
        return Err("Standby List optimization requires Windows Vista or greater".to_string());
    }
    win32::enable_privilege(constants::SE_PROFILE_SINGLE_PROCESS_PRIVILEGE)?;
    let cmd = if low_priority {
        constants::MEMORY_PURGE_LOW_PRIORITY_STANDBY_LIST
    } else {
        constants::MEMORY_PURGE_STANDBY_LIST
    };
    win32::nt_set_system_information(
        constants::SYSTEM_MEMORY_LIST_INFORMATION,
        &cmd as *const i32 as *const c_void,
        size_of::<i32>() as u32,
    )
}

fn optimize_combined_page_list(os: OsVersion) -> Result<(), String> {
    if !os.is_win8_or_greater() {
        return Err("Combined Page List optimization requires Windows 8 or greater".to_string());
    }
    win32::enable_privilege(constants::SE_PROFILE_SINGLE_PROCESS_PRIVILEGE)?;
    let info = MemoryCombineInformationEx {
        handle: 0,
        pages_combined: 0,
        flags: 0,
    };
    win32::nt_set_system_information(
        constants::SYSTEM_COMBINE_PHYSICAL_MEMORY_INFORMATION,
        &info as *const MemoryCombineInformationEx as *const c_void,
        size_of::<MemoryCombineInformationEx>() as u32,
    )
}

fn optimize_registry_cache(os: OsVersion) -> Result<(), String> {
    if !os.is_win81_or_greater() {
        return Err("Registry Cache optimization requires Windows 8.1 or greater".to_string());
    }
    win32::nt_set_system_information(
        constants::SYSTEM_REGISTRY_RECONCILIATION_INFORMATION,
        std::ptr::null(),
        0,
    )
}

fn optimize_modified_file_cache(os: OsVersion) -> Result<(), String> {
    if !os.is_xp_or_greater() {
        return Err("Modified File Cache optimization requires Windows XP or greater".to_string());
    }
    win32::flush_fixed_volumes(os)
}
