pub const APP_ID: &str = "C7F29A45-8B3E-4D2F-9A1C-5E7B2D4F8C6A";
pub const APP_NAME: &str = "WinMemoryCleaner";
pub const APP_TITLE: &str = "Windows Memory Cleaner";
pub const AUTO_OPTIMIZATION_LOW_MEMORY_COOLDOWN_MINS: u64 = 5;

pub const REG_SETTINGS_KEY: &str = r"SOFTWARE\WinMemoryCleaner";
pub const REG_EXCLUSION_KEY: &str = r"SOFTWARE\WinMemoryCleaner\ProcessExclusionList";

pub const REPO_URL: &str = "https://github.com/IgorMundstein/WinMemoryCleaner";

pub const SE_DEBUG_PRIVILEGE: &str = "SeDebugPrivilege";
pub const SE_INCREASE_QUOTA_PRIVILEGE: &str = "SeIncreaseQuotaPrivilege";
pub const SE_PROFILE_SINGLE_PROCESS_PRIVILEGE: &str = "SeProfileSingleProcessPrivilege";

pub const SYSTEM_FILE_CACHE_INFORMATION: i32 = 21;
pub const SYSTEM_MEMORY_LIST_INFORMATION: i32 = 80;
pub const SYSTEM_COMBINE_PHYSICAL_MEMORY_INFORMATION: i32 = 130;
pub const SYSTEM_REGISTRY_RECONCILIATION_INFORMATION: i32 = 155;

pub const MEMORY_EMPTY_WORKING_SETS: i32 = 2;
pub const MEMORY_FLUSH_MODIFIED_LIST: i32 = 3;
pub const MEMORY_PURGE_STANDBY_LIST: i32 = 4;
pub const MEMORY_PURGE_LOW_PRIORITY_STANDBY_LIST: i32 = 5;

pub const FSCTL_DISCARD_VOLUME_CACHE: u32 = 0x0009_0054;
pub const IOCTL_RESET_WRITE_ORDER: u32 = 0x0009_00F8;
