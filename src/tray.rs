use crate::constants;
use crate::icon;
use crate::memory::MemorySnapshot;
use crate::settings::{self, Settings};
use crate::win32;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{self, Receiver, Sender};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush, DeleteDC, DeleteObject,
    DrawTextW, FillRect, SelectObject, SetBkMode, SetTextColor, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER, HBITMAP, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_NONE, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    LoadIconW, PostMessageW, RegisterClassW, SetForegroundWindow, TrackPopupMenu,
    TranslateMessage, HICON, ICONINFO, IDI_APPLICATION, MF_SEPARATOR, MF_STRING, MSG,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, WM_DESTROY, WM_LBUTTONUP, WM_MBUTTONUP,
    WM_RBUTTONUP, WM_USER, WNDCLASSW,
};

const WM_TRAY_CALLBACK: u32 = WM_USER + 1;
const WM_TRAY_UPDATE: u32 = WM_USER + 2;
const WM_TRAY_NOTIFY: u32 = WM_USER + 3;
const WM_TRAY_EXIT: u32 = WM_USER + 4;

const CMD_OPTIMIZE: usize = 1001;
const CMD_EXIT: usize = 1002;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    ToggleWindow,
    Optimize,
    Exit,
}

struct TrayState {
    tx: Sender<TrayEvent>,
    current_icon: HICON,
    default_icon: HICON,
}

enum TrayCommand {
    Update(MemorySnapshot, Settings, bool),
    Notify(String, String),
    Shutdown,
}

pub struct TrayController {
    cmd_tx: Sender<TrayCommand>,
    hwnd: HWND,
    pub events: Receiver<TrayEvent>,
}

impl TrayController {
    pub fn spawn(initial_settings: Settings) -> Option<Self> {
        let (ev_tx, ev_rx) = mpsc::channel();
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (hwnd_tx, hwnd_rx) = mpsc::channel();

        std::thread::spawn(move || {
            run_tray_loop(ev_tx, cmd_rx, hwnd_tx, initial_settings);
        });

        match hwnd_rx.recv() {
            Ok(Some(hwnd_raw)) => Some(Self {
                cmd_tx,
                hwnd: hwnd_raw as HWND,
                events: ev_rx,
            }),
            _ => None,
        }
    }

    pub fn update(&self, snapshot: MemorySnapshot, settings: Settings, is_optimizing: bool) {
        let _ = self
            .cmd_tx
            .send(TrayCommand::Update(snapshot, settings, is_optimizing));
        unsafe {
            PostMessageW(self.hwnd, WM_TRAY_UPDATE, 0, 0);
        }
    }

    pub fn notify(&self, title: &str, message: &str) {
        let _ = self
            .cmd_tx
            .send(TrayCommand::Notify(title.to_string(), message.to_string()));
        unsafe {
            PostMessageW(self.hwnd, WM_TRAY_NOTIFY, 0, 0);
        }
    }
}

impl Drop for TrayController {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(TrayCommand::Shutdown);
        unsafe {
            PostMessageW(self.hwnd, WM_TRAY_EXIT, 0, 0);
        }
    }
}

fn run_tray_loop(
    ev_tx: Sender<TrayEvent>,
    cmd_rx: Receiver<TrayCommand>,
    hwnd_tx: Sender<Option<isize>>,
    initial_settings: Settings,
) {
    let hinstance = unsafe { GetModuleHandleW(null()) };
    let class_name = win32::to_wide("WinMemRustTrayClass");

    let wc = WNDCLASSW {
        lpfnWndProc: Some(tray_wnd_proc),
        hInstance: hinstance,
        lpszClassName: class_name.as_ptr(),
        ..unsafe { zeroed() }
    };
    unsafe { RegisterClassW(&wc) };

    let default_icon = create_logo_hicon();
    let default_icon = if default_icon.is_null() {
        unsafe { LoadIconW(null_mut(), IDI_APPLICATION) }
    } else {
        default_icon
    };
    let state = Box::new(TrayState {
        tx: ev_tx,
        current_icon: null_mut(),
        default_icon,
    });
    let state_ptr = Box::into_raw(state);

    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            class_name.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinstance,
            state_ptr as *const c_void,
        )
    };

    if hwnd.is_null() {
        unsafe {
            drop(Box::from_raw(state_ptr));
        }
        let _ = hwnd_tx.send(None);
        return;
    }

    let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY_CALLBACK;
    nid.hIcon = default_icon;
    write_tip(&mut nid.szTip, constants::APP_TITLE);

    unsafe {
        Shell_NotifyIconW(NIM_ADD, &nid);
    }

    let _ = hwnd_tx.send(Some(hwnd as isize));

    let init_snap = MemorySnapshot::capture();
    apply_update(hwnd, state_ptr, &mut nid, &init_snap, &initial_settings, false);

    let mut msg: MSG = unsafe { zeroed() };
    while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
        if msg.message == WM_TRAY_EXIT {
            break;
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                TrayCommand::Update(snap, set, opt) => {
                    apply_update(hwnd, state_ptr, &mut nid, &snap, &set, opt);
                }
                TrayCommand::Notify(title, body) => {
                    let mut info_nid: NOTIFYICONDATAW = unsafe { zeroed() };
                    info_nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
                    info_nid.hWnd = hwnd;
                    info_nid.uID = 1;
                    info_nid.uFlags = NIF_INFO;
                    info_nid.dwInfoFlags = NIIF_NONE;
                    write_tip_slice(&mut info_nid.szInfoTitle, &title);
                    write_tip_slice(&mut info_nid.szInfo, &body);
                    unsafe {
                        Shell_NotifyIconW(NIM_MODIFY, &info_nid);
                    }
                }
                TrayCommand::Shutdown => {
                    unsafe { PostMessageW(hwnd, WM_TRAY_EXIT, 0, 0) };
                }
            }
        }
    }

    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &nid);
        DestroyWindow(hwnd);
        let st = Box::from_raw(state_ptr);
        if !st.current_icon.is_null() && st.current_icon != st.default_icon {
            DestroyIcon(st.current_icon);
        }
    }
}

fn apply_update(
    _hwnd: HWND,
    state_ptr: *mut TrayState,
    nid: &mut NOTIFYICONDATAW,
    snap: &MemorySnapshot,
    set: &Settings,
    is_optimizing: bool,
) {
    let tip = if is_optimizing {
        "OPTIMIZING".to_string()
    } else if set.show_virtual_memory {
        format!(
            "Physical Memory: {}%\nVirtual Memory: {}%",
            snap.physical.used.percentage, snap.virtual_mem.used.percentage
        )
    } else {
        format!("Physical Memory: {}%", snap.physical.used.percentage)
    };
    write_tip(&mut nid.szTip, &tip);

    let new_icon = if set.tray_icon_show_memory_usage {
        create_usage_icon(snap.physical.used.percentage, set, is_optimizing)
    } else {
        null_mut()
    };

    unsafe {
        let st = &mut *state_ptr;
        let old_icon = st.current_icon;
        if !new_icon.is_null() {
            nid.hIcon = new_icon;
            st.current_icon = new_icon;
        } else {
            nid.hIcon = st.default_icon;
            st.current_icon = null_mut();
        }
        Shell_NotifyIconW(NIM_MODIFY, nid);
        if !old_icon.is_null() && old_icon != st.default_icon && old_icon != st.current_icon {
            DestroyIcon(old_icon);
        }
    }
}

fn create_usage_icon(pct: u8, set: &Settings, is_optimizing: bool) -> HICON {
    let display_pct = if pct >= 100 { 99 } else { pct };
    let text = format!("{display_pct:02}");

    let bg_rgb = if is_optimizing {
        settings::parse_hex_color(&set.tray_icon_optimizing_color, [0x69, 0x69, 0x69])
    } else if pct >= set.tray_icon_danger_level {
        settings::parse_hex_color(&set.tray_icon_danger_color, [0x8B, 0x00, 0x00])
    } else if pct >= set.tray_icon_warning_level {
        settings::parse_hex_color(&set.tray_icon_warning_color, [0xB8, 0x86, 0x0B])
    } else {
        settings::parse_hex_color(&set.tray_icon_background_color, [0x00, 0x64, 0x00])
    };

    let fg_rgb = if !set.tray_icon_use_transparent_background {
        settings::parse_hex_color(&set.tray_icon_text_color, [0xFF, 0xFF, 0xFF])
    } else {
        bg_rgb
    };

    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return null_mut();
        }

        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = 16;
        bmi.bmiHeader.biHeight = -16;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut c_void = null_mut();
        let color_bmp: HBITMAP =
            CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if color_bmp.is_null() {
            DeleteDC(dc);
            return null_mut();
        }

        let old_bmp = SelectObject(dc, color_bmp);
        let rect = RECT {
            left: 0,
            top: 0,
            right: 16,
            bottom: 16,
        };

        if set.tray_icon_use_transparent_background {
            let black = CreateSolidBrush(0x0000_0000);
            FillRect(dc, &rect, black);
            DeleteObject(black);
        } else {
            let bg_colorref =
                (bg_rgb[0] as u32) | ((bg_rgb[1] as u32) << 8) | ((bg_rgb[2] as u32) << 16);
            let brush = CreateSolidBrush(bg_colorref);
            FillRect(dc, &rect, brush);
            DeleteObject(brush);
        }

        let font_name = win32::to_wide("Consolas");
        let font = CreateFontW(
            13,
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            font_name.as_ptr(),
        );
        let old_font = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        let fg_colorref =
            (fg_rgb[0] as u32) | ((fg_rgb[1] as u32) << 8) | ((fg_rgb[2] as u32) << 16);
        SetTextColor(dc, fg_colorref);

        let mut wide_text = win32::to_wide(&text);
        let mut draw_rect = rect;
        DrawTextW(
            dc,
            wide_text.as_mut_ptr(),
            -1,
            &mut draw_rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        SelectObject(dc, old_font);
        DeleteObject(font);
        SelectObject(dc, old_bmp);

        let mask_bmp: HBITMAP =
            CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);

        let icon_info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let hicon = CreateIconIndirect(&icon_info);

        DeleteObject(color_bmp);
        if !mask_bmp.is_null() {
            DeleteObject(mask_bmp);
        }
        DeleteDC(dc);
        hicon
    }
}

fn create_logo_hicon() -> HICON {
    let size = 32i32;
    let rgba = icon::render_logo_rgba(size as u32);
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return null_mut();
        }

        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = size;
        bmi.bmiHeader.biHeight = -size;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut c_void = null_mut();
        let color_bmp: HBITMAP =
            CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if color_bmp.is_null() || bits.is_null() {
            DeleteDC(dc);
            return null_mut();
        }

        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
        for i in 0..(size * size) as usize {
            let p = i * 4;
            dst[p] = rgba[p + 2];
            dst[p + 1] = rgba[p + 1];
            dst[p + 2] = rgba[p];
            dst[p + 3] = rgba[p + 3];
        }

        let mask_bmp: HBITMAP =
            CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let icon_info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let hicon = CreateIconIndirect(&icon_info);

        DeleteObject(color_bmp);
        if !mask_bmp.is_null() {
            DeleteObject(mask_bmp);
        }
        DeleteDC(dc);
        hicon
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, CREATESTRUCTW, GWLP_USERDATA, WM_CREATE,
    };

    if msg == WM_CREATE {
        let cs = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return 0;
    }

    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TrayState;
    if msg == WM_TRAY_CALLBACK && !state_ptr.is_null() {
        let st = &*state_ptr;
        match lparam as u32 {
            WM_LBUTTONUP => {
                let _ = st.tx.send(TrayEvent::ToggleWindow);
            }
            WM_MBUTTONUP => {
                let _ = st.tx.send(TrayEvent::Optimize);
            }
            WM_RBUTTONUP => {
                let menu = CreatePopupMenu();
                if !menu.is_null() {
                    let opt_lbl = win32::to_wide("Optimize");
                    let exit_lbl = win32::to_wide("Exit");
                    AppendMenuW(menu, MF_STRING, CMD_OPTIMIZE, opt_lbl.as_ptr());
                    AppendMenuW(menu, MF_SEPARATOR, 0, null());
                    AppendMenuW(menu, MF_STRING, CMD_EXIT, exit_lbl.as_ptr());

                    let mut pt: POINT = zeroed();
                    GetCursorPos(&mut pt);
                    SetForegroundWindow(hwnd);
                    let cmd = TrackPopupMenu(
                        menu,
                        TPM_RETURNCMD | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                        pt.x,
                        pt.y,
                        0,
                        hwnd,
                        null(),
                    );
                    DestroyMenu(menu);
                    if cmd as usize == CMD_OPTIMIZE {
                        let _ = st.tx.send(TrayEvent::Optimize);
                    } else if cmd as usize == CMD_EXIT {
                        let _ = st.tx.send(TrayEvent::Exit);
                    }
                }
            }
            _ => {}
        }
        return 0;
    }

    if msg == WM_DESTROY {
        return 0;
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn write_tip(dst: &mut [u16; 128], text: &str) {
    let truncated: String = text.chars().take(63).collect();
    write_tip_slice(dst, &truncated);
}

fn write_tip_slice(dst: &mut [u16], text: &str) {
    dst.fill(0);
    for (i, unit) in text.encode_utf16().take(dst.len().saturating_sub(1)).enumerate() {
        dst[i] = unit;
    }
}
