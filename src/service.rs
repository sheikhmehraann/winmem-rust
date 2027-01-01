use crate::constants;
use crate::logger;
use crate::memory::{self, MemorySnapshot};
use crate::settings::Settings;
use crate::startup;
use crate::types::{MemoryAreas, OptimizationReason, Priority};
use crate::win32;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ControlService, CreateServiceW, DeleteService, OpenSCManagerW,
    OpenServiceW, RegisterServiceCtrlHandlerW, SetServiceStatus, StartServiceCtrlDispatcherW,
    StartServiceW, SC_HANDLE, SC_MANAGER_ALL_ACCESS, SERVICE_ALL_ACCESS, SERVICE_AUTO_START,
    SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_STOP, SERVICE_ERROR_NORMAL, SERVICE_RUNNING,
    SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STATUS_HANDLE, SERVICE_STOPPED,
    SERVICE_STOP_PENDING, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
};

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
static mut STATUS_HANDLE: SERVICE_STATUS_HANDLE = null_mut();

pub fn install() -> Result<(), String> {
    let _ = uninstall();

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bin_path = format!("\"{}\" /Service", exe.display());

    let scm = open_scm()?;
    let service_name = win32::to_wide(constants::APP_NAME);
    let display_name = win32::to_wide(constants::APP_TITLE);
    let binary_path = win32::to_wide(&bin_path);

    let svc = unsafe {
        CreateServiceW(
            scm,
            service_name.as_ptr(),
            display_name.as_ptr(),
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            binary_path.as_ptr(),
            null(),
            null_mut(),
            null(),
            null(),
            null(),
        )
    };

    if svc.is_null() {
        unsafe { CloseServiceHandle(scm) };
        return Err("CreateServiceW failed".to_string());
    }

    let mut settings = Settings::load();
    if settings.auto_optimization_interval == 0 {
        settings.auto_optimization_interval = 24;
    }
    if settings.auto_optimization_memory_usage == 0 {
        settings.auto_optimization_memory_usage = 10;
    }
    settings.memory_areas = MemoryAreas::DEFAULT;
    settings.run_on_priority = Priority::Low;
    settings.run_on_startup = false;
    settings.show_optimization_notifications = false;
    settings.save();

    startup::set_run_on_startup(false);

    let started = unsafe { StartServiceW(svc, 0, null()) };
    unsafe {
        CloseServiceHandle(svc);
        CloseServiceHandle(scm);
    }

    if started == 0 {
        logger::warn("Service installed, but StartServiceW did not start it immediately");
    } else {
        logger::info("Service installed and started.");
    }

    Ok(())
}

pub fn uninstall() -> Result<(), String> {
    let scm = open_scm()?;
    let service_name = win32::to_wide(constants::APP_NAME);
    let svc = unsafe { OpenServiceW(scm, service_name.as_ptr(), SERVICE_ALL_ACCESS) };
    if svc.is_null() {
        unsafe { CloseServiceHandle(scm) };
        return Ok(());
    }

    let mut status: SERVICE_STATUS = unsafe { zeroed() };
    unsafe {
        ControlService(svc, SERVICE_CONTROL_STOP, &mut status);
    }
    std::thread::sleep(Duration::from_millis(500));

    let deleted = unsafe { DeleteService(svc) };
    unsafe {
        CloseServiceHandle(svc);
        CloseServiceHandle(scm);
    }

    if deleted == 0 {
        return Err("DeleteService failed".to_string());
    }
    logger::info("Service uninstalled.");
    Ok(())
}

pub fn run() {
    let mut name = win32::to_wide(constants::APP_NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: name.as_mut_ptr(),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW {
            lpServiceName: null_mut(),
            lpServiceProc: None,
        },
    ];

    unsafe {
        StartServiceCtrlDispatcherW(table.as_ptr());
    }
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
    let name = win32::to_wide(constants::APP_NAME);
    let handle = RegisterServiceCtrlHandlerW(name.as_ptr(), Some(service_handler));
    if handle.is_null() {
        return;
    }
    STATUS_HANDLE = handle;

    set_status(SERVICE_START_PENDING, 0);
    STOP_REQUESTED.store(false, Ordering::SeqCst);
    set_status(SERVICE_RUNNING, 0);

    let mut last_interval = Instant::now();
    let mut last_low_mem = Instant::now();

    while !STOP_REQUESTED.load(Ordering::Relaxed) {
        let settings = Settings::load();
        win32::set_process_priority(settings.run_on_priority);

        let snapshot = MemorySnapshot::capture();

        if settings.auto_optimization_interval >= 10
            && last_interval.elapsed()
                >= Duration::from_secs(settings.auto_optimization_interval.clamp(10, 600) as u64)
        {
            memory::optimize(
                OptimizationReason::Schedule,
                settings.memory_areas,
                &settings.process_exclusion_list,
                |_, _| {},
            );
            last_interval = Instant::now();
        } else if settings.auto_optimization_memory_usage > 0
            && (snapshot.physical.free.percentage as u32) < settings.auto_optimization_memory_usage
            && last_low_mem.elapsed()
                >= Duration::from_secs(constants::AUTO_OPTIMIZATION_LOW_MEMORY_COOLDOWN_MINS * 60)
        {
            memory::optimize(
                OptimizationReason::LowMemory,
                settings.memory_areas,
                &settings.process_exclusion_list,
                |_, _| {},
            );
            last_low_mem = Instant::now();
        }

        for _ in 0..60 {
            if STOP_REQUESTED.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    set_status(SERVICE_STOPPED, ERROR_SUCCESS);
}

unsafe extern "system" fn service_handler(control: u32) {
    match control {
        SERVICE_CONTROL_STOP => {
            set_status(SERVICE_STOP_PENDING, 0);
            STOP_REQUESTED.store(true, Ordering::SeqCst);
        }
        SERVICE_CONTROL_INTERROGATE => {
            set_status(SERVICE_RUNNING, 0);
        }
        _ => {}
    }
}

unsafe fn set_status(state: u32, exit_code: u32) {
    if STATUS_HANDLE.is_null() {
        return;
    }
    let mut status: SERVICE_STATUS = zeroed();
    status.dwServiceType = SERVICE_WIN32_OWN_PROCESS;
    status.dwCurrentState = state;
    status.dwControlsAccepted = if state == SERVICE_RUNNING { 1 } else { 0 };
    status.dwWin32ExitCode = exit_code;
    SetServiceStatus(STATUS_HANDLE, &mut status);
}

fn open_scm() -> Result<SC_HANDLE, String> {
    let scm = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_ALL_ACCESS) };
    if scm.is_null() {
        Err("OpenSCManagerW failed (administrator privileges required)".to_string())
    } else {
        Ok(scm)
    }
}
