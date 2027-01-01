use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryAreas(pub u32);

impl MemoryAreas {
    pub const NONE: Self = Self(0);
    pub const COMBINED_PAGE_LIST: Self = Self(1);
    pub const MODIFIED_FILE_CACHE: Self = Self(2);
    pub const MODIFIED_PAGE_LIST: Self = Self(4);
    pub const REGISTRY_CACHE: Self = Self(8);
    pub const STANDBY_LIST: Self = Self(16);
    pub const STANDBY_LIST_LOW_PRIORITY: Self = Self(32);
    pub const SYSTEM_FILE_CACHE: Self = Self(64);
    pub const WORKING_SET: Self = Self(128);

    pub const DEFAULT: Self = Self(
        Self::COMBINED_PAGE_LIST.0
            | Self::MODIFIED_FILE_CACHE.0
            | Self::MODIFIED_PAGE_LIST.0
            | Self::REGISTRY_CACHE.0
            | Self::STANDBY_LIST.0
            | Self::SYSTEM_FILE_CACHE.0
            | Self::WORKING_SET.0,
    );

    pub fn contains(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    pub fn set(&mut self, other: Self, enabled: bool) {
        if enabled {
            self.0 |= other.0;
        } else {
            self.0 &= !other.0;
        }
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "combinedpagelist" => Some(Self::COMBINED_PAGE_LIST),
            "modifiedfilecache" => Some(Self::MODIFIED_FILE_CACHE),
            "modifiedpagelist" => Some(Self::MODIFIED_PAGE_LIST),
            "registrycache" => Some(Self::REGISTRY_CACHE),
            "standbylist" => Some(Self::STANDBY_LIST),
            "standbylistlowpriority" => Some(Self::STANDBY_LIST_LOW_PRIORITY),
            "systemfilecache" => Some(Self::SYSTEM_FILE_CACHE),
            "workingset" => Some(Self::WORKING_SET),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptimizationReason {
    LowMemory,
    Manual,
    Schedule,
}

impl fmt::Display for OptimizationReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LowMemory => f.write_str("Low Memory"),
            Self::Manual => f.write_str("Manual"),
            Self::Schedule => f.write_str("Schedule"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Priority {
    Low = 0,
    Normal = 1,
    High = 2,
}

impl Priority {
    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Normal,
            2 => Self::High,
            _ => Self::Low,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeKind {
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupMode {
    App,
    Install,
    Uninstall,
    Reset,
    Service,
    Silent(MemoryAreas),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryUnit {
    B,
    KB,
    MB,
    GB,
    TB,
    PB,
    EB,
}

impl fmt::Display for MemoryUnit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::B => "B",
            Self::KB => "KB",
            Self::MB => "MB",
            Self::GB => "GB",
            Self::TB => "TB",
            Self::PB => "PB",
            Self::EB => "EB",
        };
        f.write_str(s)
    }
}
