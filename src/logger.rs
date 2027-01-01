use crate::constants;
use crate::win32;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::EventLog::{
    DeregisterEventSource, RegisterEventSourceW, ReportEventW, EVENTLOG_ERROR_TYPE,
    EVENTLOG_INFORMATION_TYPE, EVENTLOG_WARNING_TYPE,
};

static CONSOLE_ATTACHED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

#[derive(Serialize)]
pub struct OptimizationAreaLog {
    pub name: String,
    pub duration: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Serialize)]
pub struct OptimizationLog {
    pub reason: String,
    pub duration: String,
    pub memory_areas: Vec<OptimizationAreaLog>,
}

pub fn enable_console() {
    if !CONSOLE_ATTACHED.swap(true, Ordering::SeqCst) {
        let _ = win32::attach_parent_console();
    }
}

pub fn info(msg: &str) {
    log(LogLevel::Info, msg, None::<&OptimizationLog>);
}

pub fn warn(msg: &str) {
    log(LogLevel::Warn, msg, None::<&OptimizationLog>);
}

pub fn error(msg: &str) {
    log(LogLevel::Error, msg, None::<&OptimizationLog>);
}

pub fn log<T: Serialize>(level: LogLevel, message: &str, data: Option<&T>) {
    if CONSOLE_ATTACHED.load(Ordering::Relaxed) && !message.is_empty() {
        println!("{message}");
    }

    let payload = match data {
        Some(d) => match serde_json::to_string(d) {
            Ok(json) => format!("{message} | {json}"),
            Err(_) => message.to_string(),
        },
        None => message.to_string(),
    };

    write_event_log(level, &payload);
}

fn write_event_log(level: LogLevel, message: &str) {
    let source = win32::to_wide(constants::APP_TITLE);
    let handle: HANDLE = unsafe { RegisterEventSourceW(std::ptr::null(), source.as_ptr()) };
    if handle.is_null() {
        return;
    }

    let event_type = match level {
        LogLevel::Info => EVENTLOG_INFORMATION_TYPE,
        LogLevel::Warn => EVENTLOG_WARNING_TYPE,
        LogLevel::Error => EVENTLOG_ERROR_TYPE,
    };

    let wide_msg = win32::to_wide(message);
    let ptrs = [wide_msg.as_ptr()];
    unsafe {
        ReportEventW(
            handle,
            event_type,
            0,
            0,
            std::ptr::null_mut(),
            1,
            0,
            ptrs.as_ptr(),
            std::ptr::null(),
        );
        DeregisterEventSource(handle);
    }
}
