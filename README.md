# winmem-rust

A pure Rust rewrite of Windows Memory Cleaner (`WinMemoryCleaner`), using direct Win32 and NT system calls for memory trimming, system tray integration, global hotkeys, Windows Service execution, and an immediate-mode GUI.

## Features

- Memory area optimization:
  - Working Set (`NtSetSystemInformation` or per-process `EmptyWorkingSet` when exclusions are configured)
  - System File Cache (`NtSetSystemInformation` + `SetSystemFileCacheSize`)
  - Modified Page List (`MemoryFlushModifiedList`)
  - Standby List and Standby List (Low Priority) (`MemoryPurgeStandbyList` / `MemoryPurgeLowPriorityStandbyList`)
  - Combined Page List (`SystemCombinePhysicalMemoryInformation`)
  - Registry Cache (`SystemRegistryReconciliationInformation`)
  - Modified File Cache (`IOCTL_RESET_WRITE_ORDER`, `FSCTL_DISCARD_VOLUME_CACHE`, `FlushFileBuffers` on fixed volumes)
- Process exclusion list persisted in the Windows Registry (`HKLM\SOFTWARE\WinMemoryCleaner\ProcessExclusionList`)
- Settings persistence under `HKLM\SOFTWARE\WinMemoryCleaner`
- Scheduled (10 seconds to 10 minutes) and low-memory threshold auto-optimization
- System tray icon with live memory usage rendering, middle-click optimization, and context menu
- Global hotkey registration (`RegisterHotKey`)
- Native Windows Service mode (`/Install`, `/Uninstall`, `/Service`)
- Silent CLI mode for scripted optimization

## Command-Line Usage

```text
winmem-rust.exe                         Launch GUI and tray icon
winmem-rust.exe /WorkingSet /StandbyList Run silent optimization for selected areas
winmem-rust.exe /Install                Install and start the Windows service
winmem-rust.exe /Uninstall              Stop and remove the Windows service
winmem-rust.exe /Service                Run as Windows service (used by SCM)
winmem-rust.exe /Reset                  Reset settings to defaults
```

Both `/` and `-` argument prefixes are accepted.

Supported memory area flags:
- `CombinedPageList`
- `ModifiedFileCache`
- `ModifiedPageList`
- `RegistryCache`
- `StandbyList`
- `StandbyListLowPriority`
- `SystemFileCache`
- `WorkingSet`

## Building

Requires Rust (`x86_64-pc-windows-msvc`) on Windows:

```powershell
cargo build --release --target x86_64-pc-windows-msvc
```

The compiled executable is output to `target/x86_64-pc-windows-msvc/release/winmem-rust.exe`.

## Requirements

- Windows XP / Vista / 7 / 8 / 8.1 / 10 / 11 (individual memory areas depend on OS support)
- Administrator privileges (embedded in `app.manifest` via `requireAdministrator`)

## License

GPL-3.0
