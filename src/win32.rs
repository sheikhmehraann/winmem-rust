use crate::constants;
use crate::types::Priority;
use std::collections::BTreeSet;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_SUCCESS, GENERIC_READ, GENERIC_WRITE,
    HANDLE, INVALID_HANDLE_VALUE, LUID,
};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FlushFileBuffers, GetDriveTypeW, GetLogicalDriveStringsW, FILE_ATTRIBUTE_NORMAL,
    FILE_FLAG_NO_BUFFERING, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetCurrentThread, OpenProcess, OpenProcessToken,
    SetPriorityClass, SetProcessPriorityBoost, SetThreadPriority, HIGH_PRIORITY_CLASS,
    IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_QUERY_INFORMATION, PROCESS_SET_QUOTA,
    THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_IDLE,
    THREAD_PRIORITY_NORMAL,
};

const DRIVE_FIXED: u32 = 3;
const ERROR_NOT_ALL_ASSIGNED: u32 = 1300;

#[repr(C, packed(1))]
pub struct MemoryCombineInformationEx {
    pub handle: isize,
    pub pages_combined: isize,
    pub flags: i64,
}

#[repr(C, packed(1))]
pub struct SystemFileCacheInformation32 {
    pub current_size: i32,
    pub peak_size: i32,
    pub page_fault_count: i32,
    pub minimum_working_set: i32,
    pub maximum_working_set: i32,
    pub current_size_including_transition_in_pages: i32,
    pub peak_size_including_transition_in_pages: i32,
    pub transition_repurpose_count: i32,
    pub flags: i32,
}

#[repr(C, packed(1))]
pub struct SystemFileCacheInformation64 {
    pub current_size: i64,
    pub peak_size: i64,
    pub page_fault_count: i64,
    pub minimum_working_set: i64,
    pub maximum_working_set: i64,
    pub current_size_including_transition_in_pages: i64,
    pub peak_size_including_transition_in_pages: i64,
    pub transition_repurpose_count: i64,
    pub flags: i64,
}

#[repr(C)]
struct RtlOsVersionInfoW {
    os_version_info_size: u32,
    major_version: u32,
    minor_version: u32,
    build_number: u32,
    platform_id: u32,
    sz_csd_version: [u16; 128],
}

#[link(name = "ntdll")]
extern "system" {
    fn NtSetSystemInformation(
        system_information_class: i32,
        system_information: *const c_void,
        system_information_length: u32,
    ) -> i32;

    fn RtlGetVersion(lp_version_information: *mut RtlOsVersionInfoW) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn SetSystemFileCacheSize(
        minimum_file_cache_size: usize,
        maximum_file_cache_size: usize,
        flags: u32,
    ) -> i32;
}

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

#[derive(Clone, Copy, Debug)]
pub struct OsVersion {
    pub major: u32,
    pub minor: u32,
    pub is_64bit: bool,
}

impl OsVersion {
    pub fn current() -> Self {
        let mut info: RtlOsVersionInfoW = unsafe { zeroed() };
        info.os_version_info_size = size_of::<RtlOsVersionInfoW>() as u32;
        let status = unsafe { RtlGetVersion(&mut info) };
        let (major, minor) = if status == 0 {
            (info.major_version, info.minor_version)
        } else {
            (10, 0)
        };
        Self {
            major,
            minor,
            is_64bit: cfg!(target_pointer_width = "64"),
        }
    }

    pub fn is_xp_or_greater(self) -> bool {
        self.major > 5 || (self.major == 5 && self.minor >= 1)
    }

    pub fn is_vista_or_greater(self) -> bool {
        self.major >= 6
    }

    pub fn is_win7_or_greater(self) -> bool {
        self.major > 6 || (self.major == 6 && self.minor >= 1)
    }

    pub fn is_win8_or_greater(self) -> bool {
        self.major > 6 || (self.major == 6 && self.minor >= 2)
    }

    pub fn is_win81_or_greater(self) -> bool {
        self.major > 6 || (self.major == 6 && self.minor >= 3)
    }
}

pub fn query_memory_status() -> Result<MEMORYSTATUSEX, String> {
    let mut status: MEMORYSTATUSEX = unsafe { zeroed() };
    status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    if ok == 0 {
        return Err(format!("GlobalMemoryStatusEx failed: {}", last_error()));
    }
    Ok(status)
}

pub fn enable_privilege(name: &str) -> Result<(), String> {
    let mut token: HANDLE = null_mut();
    let ok = unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_ADJUST_PRIVILEGES,
            &mut token,
        )
    };
    if ok == 0 {
        return Err(format!("OpenProcessToken failed: {}", last_error()));
    }

    let wide = to_wide(name);
    let mut luid: LUID = unsafe { zeroed() };
    let lookup_ok = unsafe { LookupPrivilegeValueW(null(), wide.as_ptr(), &mut luid) };
    if lookup_ok == 0 {
        let err = last_error();
        unsafe { CloseHandle(token) };
        return Err(format!("LookupPrivilegeValueW({name}) failed: {err}"));
    }

    let mut tp = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };

    let adj_ok = unsafe { AdjustTokenPrivileges(token, 0, &mut tp, 0, null_mut(), null_mut()) };
    let err = last_error();
    unsafe { CloseHandle(token) };

    if adj_ok == 0 || err == ERROR_NOT_ALL_ASSIGNED {
        return Err(format!(
            "administrator privileges required ({name}), error {err}"
        ));
    }

    Ok(())
}

pub fn nt_set_system_information(class: i32, data: *const c_void, len: u32) -> Result<(), String> {
    let status = unsafe { NtSetSystemInformation(class, data, len) };
    if status != 0 {
        return Err(format!(
            "NtSetSystemInformation(class={class}) returned NTSTATUS 0x{:08X}",
            status as u32
        ));
    }
    Ok(())
}

pub fn set_system_file_cache_flush() -> Result<(), String> {
    let flush = usize::MAX;
    let ok = unsafe { SetSystemFileCacheSize(flush, flush, 0) };
    if ok == 0 {
        return Err(format!("SetSystemFileCacheSize failed: {}", last_error()));
    }
    Ok(())
}

pub fn empty_working_sets_with_exclusions(exclusions: &BTreeSet<String>) -> Result<(), String> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(format!(
            "CreateToolhelp32Snapshot failed: {}",
            last_error()
        ));
    }

    let self_pid = unsafe { GetCurrentProcessId() };
    let mut fg_pid = 0u32;
    unsafe {
        let hwnd = GetForegroundWindow();
        if !hwnd.is_null() {
            GetWindowThreadProcessId(hwnd, &mut fg_pid);
        }
    }
    let mut entry: PROCESSENTRY32W = unsafe { zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;

    let mut errors = Vec::new();
    let mut processed = 0u32;
    let mut has_entry = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;

    while has_entry {
        let exe_name = from_wide(&entry.szExeFile);
        let normalized = normalize_process_name(&exe_name);
        let is_critical = matches!(
            normalized.as_str(),
            "csrss"
                | "dwm"
                | "smss"
                | "wininit"
                | "winlogon"
                | "audiodg"
                | "fontdrvhost"
                | "explorer"
                | "sihost"
                | "shellexperiencehost"
                | "startmenuexperiencehost"
                | "textinputhost"
        );

        if entry.th32ProcessID != 0
            && entry.th32ProcessID != 4
            && entry.th32ProcessID != self_pid
            && entry.th32ProcessID != fg_pid
            && !is_critical
            && !exclusions.contains(&normalized)
        {
            let handle = unsafe {
                OpenProcess(
                    PROCESS_QUERY_INFORMATION | PROCESS_SET_QUOTA,
                    0,
                    entry.th32ProcessID,
                )
            };
            if !handle.is_null() {
                let ok = unsafe { EmptyWorkingSet(handle) };
                if ok == 0 {
                    let err = last_error();
                    if err != ERROR_ACCESS_DENIED {
                        errors.push(format!("{exe_name}: error {err}"));
                    }
                }
                unsafe { CloseHandle(handle) };
                processed += 1;
                if processed % 3 == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
            }
        }

        has_entry = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }

    unsafe { CloseHandle(snapshot) };

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join(" | "))
    }
}

pub fn list_running_process_names() -> Vec<String> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Vec::new();
    }

    let mut names = BTreeSet::new();
    let mut entry: PROCESSENTRY32W = unsafe { zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    let mut has_entry = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;

    while has_entry {
        if entry.th32ProcessID != 0 && entry.th32ProcessID != 4 {
            let norm = normalize_process_name(&from_wide(&entry.szExeFile));
            if !norm.is_empty() {
                names.insert(norm);
            }
        }
        has_entry = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }

    unsafe { CloseHandle(snapshot) };
    names.into_iter().collect()
}

pub fn flush_fixed_volumes(os: OsVersion) -> Result<(), String> {
    let mut buf = vec![0u16; 512];
    let len = unsafe { GetLogicalDriveStringsW(buf.len() as u32, buf.as_mut_ptr()) };
    if len == 0 {
        return Err(format!(
            "GetLogicalDriveStringsW failed: {}",
            last_error()
        ));
    }

    let sys_drive = std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".to_string())
        .trim_end_matches(['\\', ':'])
        .to_ascii_uppercase();

    let mut idx = 0usize;
    let total = len as usize;
    while idx < total {
        let slice = &buf[idx..total];
        let end = slice.iter().position(|&c| c == 0).unwrap_or(0);
        if end == 0 {
            break;
        }
        let drive = from_wide(&slice[..end]);
        idx += end + 1;

        let wide_drive = to_wide(&drive);
        let dtype = unsafe { GetDriveTypeW(wide_drive.as_ptr()) };
        if dtype != DRIVE_FIXED {
            continue;
        }

        let letter = drive.trim_end_matches(['\\', ':']);
        if letter.is_empty() {
            continue;
        }
        let volume_path = to_wide(&format!(r"\\.\{letter}:"));
        let handle = unsafe {
            CreateFileW(
                volume_path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_NO_BUFFERING,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            continue;
        }

        let mut bytes_returned: u32 = 0;
        if os.is_win7_or_greater() {
            let dummy: u8 = 0;
            unsafe {
                DeviceIoControl(
                    handle,
                    constants::IOCTL_RESET_WRITE_ORDER,
                    &dummy as *const u8 as *const c_void,
                    1,
                    null_mut(),
                    0,
                    &mut bytes_returned,
                    null_mut(),
                );
            }
            if os.is_win8_or_greater() {
                unsafe {
                    DeviceIoControl(
                        handle,
                        constants::FSCTL_DISCARD_VOLUME_CACHE,
                        null(),
                        0,
                        null_mut(),
                        0,
                        &mut bytes_returned,
                        null_mut(),
                    );
                }
            }
        }

        // Synchronous FlushFileBuffers on the live OS volume stalls all disk I/O across the PC.
        if !letter.eq_ignore_ascii_case(&sys_drive) {
            let flushed = unsafe { FlushFileBuffers(handle) };
            let err = last_error();
            if flushed == 0 && err != ERROR_SUCCESS {
                unsafe { CloseHandle(handle) };
                return Err(format!("FlushFileBuffers({letter}:) failed: error {err}"));
            }
        }
        unsafe { CloseHandle(handle) };
        std::thread::sleep(std::time::Duration::from_millis(25));
    }

    Ok(())
}

pub fn set_process_priority(priority: Priority) {
    let (boost_disable, class, thread_prio) = match priority {
        Priority::Low => (1, IDLE_PRIORITY_CLASS, THREAD_PRIORITY_IDLE),
        Priority::Normal => (0, NORMAL_PRIORITY_CLASS, THREAD_PRIORITY_NORMAL),
        Priority::High => (0, HIGH_PRIORITY_CLASS, THREAD_PRIORITY_HIGHEST),
    };

    unsafe {
        let proc = GetCurrentProcess();
        SetProcessPriorityBoost(proc, boost_disable);
        SetPriorityClass(proc, class);

        let thread = GetCurrentThread();
        SetThreadPriority(thread, thread_prio);
    }
}

pub fn set_worker_thread_low_priority() {
    unsafe {
        let _ = THREAD_PRIORITY_BELOW_NORMAL;
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_IDLE);
    }
}

pub fn empty_self_working_set() {
    unsafe {
        EmptyWorkingSet(GetCurrentProcess());
    }
}

pub fn attach_parent_console() -> bool {
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) != 0 }
}

pub fn normalize_process_name(name: &str) -> String {
    let stripped: String = name.chars().filter(|c| !c.is_whitespace()).collect();
    let lower = stripped.to_ascii_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_string()
}

fn last_error() -> u32 {
    unsafe { GetLastError() }
}
