use crate::paths::Result;
use crate::users::detect_os_language;
use breakguard_core::{Language, Messages, ResolvedLanguage, format_local_hhmm};
use std::cell::RefCell;
use windows::Win32::Foundation::{
    COLORREF, ERROR_SUCCESS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap,
    CreateCompatibleDC, CreateFontW, CreatePen, CreateSolidBrush, DEFAULT_CHARSET, DT_CENTER,
    DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, DeleteDC, DeleteObject, DrawTextW, EndPaint,
    EnumDisplayMonitors, FillRect, GetMonitorInfoW, HDC, HFONT, HMONITOR, InvalidateRect,
    MONITORINFO, OUT_DEFAULT_PRECIS, PS_SOLID, PtInRect, RoundRect, SRCCOPY, SelectObject,
    SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_F4, VK_LWIN, VK_MENU, VK_RETURN, VK_RWIN, VK_SHIFT,
    VK_SPACE, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, CallNextHookEx, CreateWindowExW, DefWindowProcW,
    DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetMessageW, GetWindowLongPtrW, HHOOK,
    HWND_TOPMOST, IDC_ARROW, KBDLLHOOKSTRUCT, KillTimer, LLKHF_ALTDOWN, LoadCursorW,
    MONITORINFOF_PRIMARY, MSG, PostQuitMessage, RegisterClassW, SC_CLOSE, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SetCursor, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    SetWindowPos, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WM_CLOSE, WM_CREATE, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_PAINT, WM_SETTINGCHANGE, WM_SYSCOMMAND, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};
use windows::core::{BOOL, HSTRING, PCWSTR};

const TIMER_COUNTDOWN_ID: usize = 1;
const TIMER_TOPMOST_ID: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverlayTheme {
    Dark,
    Light,
}

impl OverlayTheme {
    fn from_apps_use_light_theme(reg_value: Option<u32>) -> Self {
        match reg_value {
            Some(1) => Self::Light,
            _ => Self::Dark,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OverlayPalette {
    bg: COLORREF,
    card: COLORREF,
    border: COLORREF,
    text: COLORREF,
    muted: COLORREF,
    accent: COLORREF,
    btn: COLORREF,
    btn_hover: COLORREF,
    btn_text: COLORREF,
}

impl OverlayPalette {
    fn for_theme(theme: OverlayTheme) -> Self {
        match theme {
            OverlayTheme::Dark => Self {
                bg: COLORREF(0x002A_170F),        // #0F172A
                card: COLORREF(0x003B_291E),      // #1E293B
                border: COLORREF(0x0055_4133),    // #334155
                text: COLORREF(0x00FC_FAF8),      // #F8FAFC
                muted: COLORREF(0x00E1_D5CB),     // #CBD5E1
                accent: COLORREF(0x00F6_823B),    // #3B82F6
                btn: COLORREF(0x00EB_6325),       // #2563EB
                btn_hover: COLORREF(0x00F6_823B), // #3B82F6
                btn_text: COLORREF(0x00FC_FAF8),  // #F8FAFC
            },
            OverlayTheme::Light => Self {
                bg: COLORREF(0x00F9_F5F1),        // #F1F5F9
                card: COLORREF(0x00FF_FFFF),      // #FFFFFF
                border: COLORREF(0x00E1_D5CB),    // #CBD5E1
                text: COLORREF(0x002A_170F),      // #0F172A
                muted: COLORREF(0x0069_5547),     // #475569
                accent: COLORREF(0x00EB_6325),    // #2563EB
                btn: COLORREF(0x00EB_6325),       // #2563EB
                btn_hover: COLORREF(0x00D8_4E1D), // #1D4ED8
                btn_text: COLORREF(0x00FF_FFFF),  // #FFFFFF
            },
        }
    }
}

fn detect_system_theme() -> OverlayTheme {
    let subkey = HSTRING::from(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let value_name = HSTRING::from("AppsUseLightTheme");
    let mut data: u32 = 0;
    let mut size = u32::try_from(std::mem::size_of::<u32>()).unwrap_or(4);
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &subkey,
            &value_name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut data).cast()),
            Some(&raw mut size),
        )
    };
    let val = if status == ERROR_SUCCESS {
        Some(data)
    } else {
        None
    };
    OverlayTheme::from_apps_use_light_theme(val)
}

#[derive(Clone, Copy)]
struct MonitorRect {
    rect: RECT,
    is_primary: bool,
}

struct OverlayState {
    until_hhmm: String,
    remaining_secs: u32,
    messages: Messages,
    palette: OverlayPalette,
    preview: bool,
    button_rect: RECT,
    button_hovered: bool,
    primary_hwnd: HWND,
    all_hwnds: Vec<HWND>,
    hook: Option<HHOOK>,
}

thread_local! {
    static OVERLAY_STATE: RefCell<Option<OverlayState>> = const { RefCell::new(None) };
}

fn trigger_lock_and_quit() {
    let (preview, hwnds, hook) = OVERLAY_STATE.with(|cell| {
        let mut borrow = cell.borrow_mut();
        if let Some(state) = borrow.as_mut() {
            let preview = state.preview;
            let hwnds = std::mem::take(&mut state.all_hwnds);
            let hook = state.hook.take();
            (preview, hwnds, hook)
        } else {
            (true, Vec::new(), None)
        }
    });

    if let Some(h) = hook {
        unsafe {
            let _ = UnhookWindowsHookEx(h);
        }
    }
    if !preview {
        unsafe {
            let _ = LockWorkStation();
        }
    }
    for hwnd in hwnds {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
    unsafe {
        PostQuitMessage(0);
    }
}

unsafe extern "system" fn enum_monitors_proc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _lprect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = unsafe { &mut *(lparam.0 as *mut Vec<MonitorRect>) };
    let mut info = MONITORINFO {
        cbSize: u32::try_from(std::mem::size_of::<MONITORINFO>()).unwrap_or(0),
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(hmonitor, &raw mut info) }.as_bool() {
        list.push(MonitorRect {
            rect: info.rcMonitor,
            is_primary: (info.dwFlags & MONITORINFOF_PRIMARY) != 0,
        });
    }
    BOOL::from(true)
}

fn is_key_down(vk: u16) -> bool {
    unsafe { (GetAsyncKeyState(i32::from(vk)) as u16 & 0x8000) != 0 }
}

unsafe extern "system" fn keyboard_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let vk = info.vkCode as u16;
        let alt_down = (info.flags.0 & LLKHF_ALTDOWN.0) != 0 || is_key_down(VK_MENU.0);
        let ctrl_down = is_key_down(VK_CONTROL.0);
        let shift_down = is_key_down(VK_SHIFT.0);
        let win_down = is_key_down(VK_LWIN.0) || is_key_down(VK_RWIN.0);

        let blocked = vk == VK_LWIN.0
            || vk == VK_RWIN.0
            || (vk == VK_TAB.0 && (alt_down || win_down || shift_down))
            || (vk == VK_ESCAPE.0 && (alt_down || ctrl_down))
            || (vk == VK_F4.0 && alt_down)
            || (win_down && vk != VK_RETURN.0);

        if blocked {
            return LRESULT(1);
        }
        let _ = wparam;
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn scaled_px(base: i32, dpi: u32) -> i32 {
    ((base as f32) * (dpi as f32 / 96.0)).round() as i32
}

fn create_ui_font(height: i32, bold: bool, ja: bool) -> HFONT {
    let face = if ja { "Yu Gothic UI" } else { "Segoe UI" };
    let face_h = HSTRING::from(face);
    let weight = if bold { 700 } else { 400 };
    unsafe {
        CreateFontW(
            -height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            &face_h,
        )
    }
}

fn draw_centered_text(hdc: HDC, rect: RECT, text: &str, font: HFONT, color: COLORREF, wrap: bool) {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let old_font = unsafe { SelectObject(hdc, font.into()) };
    unsafe {
        SetTextColor(hdc, color);
    }
    let mut r = rect;
    let mut flags = DT_CENTER;
    if wrap {
        flags |= DT_WORDBREAK;
    } else {
        flags |= DT_SINGLELINE | DT_VCENTER;
    }
    unsafe {
        DrawTextW(hdc, &mut wide, &mut r, flags);
        SelectObject(hdc, old_font);
    }
}

fn paint_overlay(hwnd: HWND, is_primary: bool) {
    let mut ps = Default::default();
    let hdc = unsafe { BeginPaint(hwnd, &raw mut ps) };
    let mut client = RECT::default();
    let _ =
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &raw mut client) };
    let width = (client.right - client.left).max(1);
    let height = (client.bottom - client.top).max(1);

    let mem_dc = unsafe { CreateCompatibleDC(Some(hdc)) };
    let mem_bmp = unsafe { CreateCompatibleBitmap(hdc, width, height) };
    let old_bmp = unsafe { SelectObject(mem_dc, mem_bmp.into()) };

    let palette = OVERLAY_STATE
        .with(|cell| cell.borrow().as_ref().map(|s| s.palette))
        .unwrap_or_else(|| OverlayPalette::for_theme(OverlayTheme::Dark));

    let bg_brush = unsafe { CreateSolidBrush(palette.bg) };
    unsafe {
        FillRect(mem_dc, &client, bg_brush);
        let _ = DeleteObject(bg_brush.into());
    }

    if is_primary {
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        let card_w = scaled_px(660, dpi).min(width - scaled_px(48, dpi));
        let card_h = scaled_px(360, dpi).min(height - scaled_px(48, dpi));
        let card_left = (width - card_w) / 2;
        let card_top = (height - card_h) / 2;
        let card_rect = RECT {
            left: card_left,
            top: card_top,
            right: card_left + card_w,
            bottom: card_top + card_h,
        };

        let card_brush = unsafe { CreateSolidBrush(palette.card) };
        let border_pen = unsafe { CreatePen(PS_SOLID, scaled_px(2, dpi).max(1), palette.border) };
        let old_brush = unsafe { SelectObject(mem_dc, card_brush.into()) };
        let old_pen = unsafe { SelectObject(mem_dc, border_pen.into()) };
        let radius = scaled_px(20, dpi);
        unsafe {
            let _ = RoundRect(
                mem_dc,
                card_rect.left,
                card_rect.top,
                card_rect.right,
                card_rect.bottom,
                radius,
                radius,
            );
            SelectObject(mem_dc, old_brush);
            SelectObject(mem_dc, old_pen);
            let _ = DeleteObject(card_brush.into());
            let _ = DeleteObject(border_pen.into());
            SetBkMode(mem_dc, TRANSPARENT);
        }

        let snapshot = OVERLAY_STATE.with(|cell| {
            cell.borrow().as_ref().map(|s| {
                (
                    s.messages.clone(),
                    s.until_hhmm.clone(),
                    s.remaining_secs,
                    s.preview,
                    s.button_hovered,
                )
            })
        });

        if let Some((messages, until_hhmm, remaining_secs, preview, hovered)) = snapshot {
            let is_ja = messages.lang == ResolvedLanguage::Ja;
            let pad = scaled_px(32, dpi);
            let heading_font = create_ui_font(scaled_px(30, dpi), true, is_ja);
            let body_font = create_ui_font(scaled_px(22, dpi), false, is_ja);
            let sub_font = create_ui_font(scaled_px(16, dpi), false, is_ja);
            let btn_font = create_ui_font(scaled_px(18, dpi), true, is_ja);

            let heading_rect = RECT {
                left: card_rect.left + pad,
                top: card_rect.top + scaled_px(36, dpi),
                right: card_rect.right - pad,
                bottom: card_rect.top + scaled_px(86, dpi),
            };
            draw_centered_text(
                mem_dc,
                heading_rect,
                messages.overlay_heading(),
                heading_font,
                palette.accent,
                false,
            );

            let body_rect = RECT {
                left: card_rect.left + pad,
                top: card_rect.top + scaled_px(100, dpi),
                right: card_rect.right - pad,
                bottom: card_rect.top + scaled_px(180, dpi),
            };
            draw_centered_text(
                mem_dc,
                body_rect,
                &messages.overlay_body(&until_hhmm),
                body_font,
                palette.text,
                true,
            );

            let countdown_rect = RECT {
                left: card_rect.left + pad,
                top: card_rect.top + scaled_px(188, dpi),
                right: card_rect.right - pad,
                bottom: card_rect.top + scaled_px(228, dpi),
            };
            draw_centered_text(
                mem_dc,
                countdown_rect,
                &messages.overlay_countdown(remaining_secs),
                sub_font,
                palette.muted,
                false,
            );

            let btn_w = scaled_px(220, dpi);
            let btn_h = scaled_px(48, dpi);
            let btn_left = card_rect.left + (card_w - btn_w) / 2;
            let btn_top = card_rect.top + scaled_px(250, dpi);
            let btn_rect = RECT {
                left: btn_left,
                top: btn_top,
                right: btn_left + btn_w,
                bottom: btn_top + btn_h,
            };

            OVERLAY_STATE.with(|cell| {
                if let Some(s) = cell.borrow_mut().as_mut() {
                    s.button_rect = btn_rect;
                }
            });

            let btn_color = if hovered {
                palette.btn_hover
            } else {
                palette.btn
            };
            let btn_brush = unsafe { CreateSolidBrush(btn_color) };
            let btn_pen = unsafe { CreatePen(PS_SOLID, 1, btn_color) };
            let old_b = unsafe { SelectObject(mem_dc, btn_brush.into()) };
            let old_p = unsafe { SelectObject(mem_dc, btn_pen.into()) };
            let btn_rad = scaled_px(12, dpi);
            unsafe {
                let _ = RoundRect(
                    mem_dc,
                    btn_rect.left,
                    btn_rect.top,
                    btn_rect.right,
                    btn_rect.bottom,
                    btn_rad,
                    btn_rad,
                );
                SelectObject(mem_dc, old_b);
                SelectObject(mem_dc, old_p);
                let _ = DeleteObject(btn_brush.into());
                let _ = DeleteObject(btn_pen.into());
            }
            draw_centered_text(
                mem_dc,
                btn_rect,
                messages.overlay_lock_now_button(),
                btn_font,
                palette.btn_text,
                false,
            );

            if preview {
                let hint_rect = RECT {
                    left: card_rect.left + pad,
                    top: card_rect.bottom - scaled_px(44, dpi),
                    right: card_rect.right - pad,
                    bottom: card_rect.bottom - scaled_px(14, dpi),
                };
                draw_centered_text(
                    mem_dc,
                    hint_rect,
                    messages.overlay_preview_hint(),
                    sub_font,
                    palette.muted,
                    false,
                );
            }

            unsafe {
                let _ = DeleteObject(heading_font.into());
                let _ = DeleteObject(body_font.into());
                let _ = DeleteObject(sub_font.into());
                let _ = DeleteObject(btn_font.into());
            }
        }
    }

    unsafe {
        let _ = BitBlt(hdc, 0, 0, width, height, Some(mem_dc), 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        let _ = DeleteObject(mem_bmp.into());
        let _ = DeleteDC(mem_dc);
        let _ = EndPaint(hwnd, &raw const ps);
    }
}

fn lparam_to_point(lparam: LPARAM) -> POINT {
    let raw = lparam.0 as u32;
    let x = (raw & 0xFFFF) as i16 as i32;
    let y = ((raw >> 16) & 0xFFFF) as i16 as i32;
    POINT { x, y }
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let is_primary = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } != 0;
            paint_overlay(hwnd, is_primary);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let is_primary = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } != 0;
            if is_primary {
                let pt = lparam_to_point(lparam);
                let changed = OVERLAY_STATE.with(|cell| {
                    if let Some(s) = cell.borrow_mut().as_mut() {
                        let inside = unsafe { PtInRect(&raw const s.button_rect, pt) }.as_bool();
                        if inside != s.button_hovered {
                            s.button_hovered = inside;
                            return true;
                        }
                    }
                    false
                });
                if changed {
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let is_primary = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } != 0;
            if is_primary {
                let pt = lparam_to_point(lparam);
                let clicked = OVERLAY_STATE.with(|cell| {
                    cell.borrow().as_ref().is_some_and(|s| {
                        unsafe { PtInRect(&raw const s.button_rect, pt) }.as_bool()
                    })
                });
                if clicked {
                    trigger_lock_and_quit();
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            let preview = OVERLAY_STATE.with(|c| c.borrow().as_ref().is_some_and(|s| s.preview));
            if preview && vk == VK_ESCAPE.0 {
                trigger_lock_and_quit();
                return LRESULT(0);
            }
            if vk == VK_RETURN.0 || vk == VK_SPACE.0 {
                trigger_lock_and_quit();
                return LRESULT(0);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            let timer_id = wparam.0;
            if timer_id == TIMER_COUNTDOWN_ID {
                let (done, primary_hwnd) = OVERLAY_STATE.with(|cell| {
                    let mut borrow = cell.borrow_mut();
                    if let Some(s) = borrow.as_mut() {
                        if s.remaining_secs <= 1 {
                            s.remaining_secs = 0;
                            (true, s.primary_hwnd)
                        } else {
                            s.remaining_secs -= 1;
                            (false, s.primary_hwnd)
                        }
                    } else {
                        (true, HWND::default())
                    }
                });
                if done {
                    trigger_lock_and_quit();
                } else {
                    unsafe {
                        let _ = InvalidateRect(Some(primary_hwnd), None, false);
                    }
                }
            } else if timer_id == TIMER_TOPMOST_ID {
                let (hwnds, primary) = OVERLAY_STATE.with(|cell| {
                    cell.borrow()
                        .as_ref()
                        .map(|s| (s.all_hwnds.clone(), s.primary_hwnd))
                        .unwrap_or_default()
                });
                for w in hwnds {
                    unsafe {
                        let _ = SetWindowPos(
                            w,
                            Some(HWND_TOPMOST),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                }
                if !primary.is_invalid() {
                    unsafe {
                        let _ = SetForegroundWindow(primary);
                    }
                }
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            let new_palette = OverlayPalette::for_theme(detect_system_theme());
            let hwnds = OVERLAY_STATE.with(|cell| {
                let mut borrow = cell.borrow_mut();
                if let Some(s) = borrow.as_mut() {
                    s.palette = new_palette;
                    s.all_hwnds.clone()
                } else {
                    Vec::new()
                }
            });
            for w in hwnds {
                unsafe {
                    let _ = InvalidateRect(Some(w), None, false);
                }
            }
            LRESULT(0)
        }
        WM_SYSCOMMAND => {
            let cmd = (wparam.0 as u32) & 0xFFF0;
            let preview = OVERLAY_STATE.with(|c| c.borrow().as_ref().is_some_and(|s| s.preview));
            if !preview && cmd == SC_CLOSE {
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CLOSE => {
            let preview = OVERLAY_STATE.with(|c| c.borrow().as_ref().is_some_and(|s| s.preview));
            if preview {
                trigger_lock_and_quit();
            }
            LRESULT(0)
        }
        WM_DESTROY => LRESULT(0),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Runs the DPI-aware, multi-monitor fullscreen break overlay UI.
pub fn run_overlay(until_epoch: i64, seconds: u32, lang: Language, preview: bool) -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let resolved = ResolvedLanguage::resolve(lang, detect_os_language());
    let messages = Messages::new(resolved);
    let until_hhmm = format_local_hhmm(until_epoch, true);

    let mut monitors: Vec<MonitorRect> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitors_proc),
            LPARAM((&raw mut monitors) as isize),
        );
    }
    if monitors.is_empty() {
        monitors.push(MonitorRect {
            rect: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            is_primary: true,
        });
    } else if !monitors.iter().any(|m| m.is_primary) {
        monitors[0].is_primary = true;
    }

    let hinstance = unsafe { GetModuleHandleW(None)? };
    let class_name = HSTRING::from("BreakGuardOverlayClass");
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW)? };
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(overlay_wnd_proc),
        hInstance: hinstance.into(),
        hCursor: cursor,
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&raw const wc);
    }

    let initial_palette = OverlayPalette::for_theme(detect_system_theme());
    OVERLAY_STATE.with(|cell| {
        *cell.borrow_mut() = Some(OverlayState {
            until_hhmm,
            remaining_secs: seconds.max(1),
            messages,
            palette: initial_palette,
            preview,
            button_rect: RECT::default(),
            button_hovered: false,
            primary_hwnd: HWND::default(),
            all_hwnds: Vec::new(),
            hook: None,
        });
    });

    let title = HSTRING::from("BreakGuard");
    let mut primary_hwnd = HWND::default();
    let mut created_hwnds = Vec::new();

    for m in &monitors {
        let w = (m.rect.right - m.rect.left).max(100);
        let h = (m.rect.bottom - m.rect.top).max(100);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                &class_name,
                &title,
                WS_POPUP | WS_VISIBLE,
                m.rect.left,
                m.rect.top,
                w,
                h,
                None,
                None,
                Some(hinstance.into()),
                Some((usize::from(m.is_primary)) as *const std::ffi::c_void),
            )?
        };
        if m.is_primary {
            primary_hwnd = hwnd;
        }
        created_hwnds.push(hwnd);
    }

    let hook = if !preview {
        unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), None, 0).ok() }
    } else {
        None
    };

    OVERLAY_STATE.with(|cell| {
        if let Some(s) = cell.borrow_mut().as_mut() {
            s.primary_hwnd = primary_hwnd;
            s.all_hwnds = created_hwnds;
            s.hook = hook;
        }
    });

    unsafe {
        let _ = SetCursor(Some(cursor));
        let _ = SetForegroundWindow(primary_hwnd);
        let _ = SetTimer(Some(primary_hwnd), TIMER_COUNTDOWN_ID, 1000, None);
        if !preview {
            let _ = SetTimer(Some(primary_hwnd), TIMER_TOPMOST_ID, 250, None);
        }
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }

    OVERLAY_STATE.with(|cell| {
        if let Some(mut s) = cell.borrow_mut().take() {
            if let Some(h) = s.hook.take() {
                unsafe {
                    let _ = UnhookWindowsHookEx(h);
                }
            }
            if !primary_hwnd.is_invalid() {
                unsafe {
                    let _ = KillTimer(Some(primary_hwnd), TIMER_COUNTDOWN_ID);
                    let _ = KillTimer(Some(primary_hwnd), TIMER_TOPMOST_ID);
                }
            }
        }
    });

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_windows_apps_use_light_theme_registry_values() {
        assert_eq!(
            OverlayTheme::from_apps_use_light_theme(Some(1)),
            OverlayTheme::Light
        );
        assert_eq!(
            OverlayTheme::from_apps_use_light_theme(Some(0)),
            OverlayTheme::Dark
        );
        assert_eq!(
            OverlayTheme::from_apps_use_light_theme(None),
            OverlayTheme::Dark
        );
    }

    #[test]
    fn palettes_differ_between_light_and_dark_themes() {
        let dark = OverlayPalette::for_theme(OverlayTheme::Dark);
        let light = OverlayPalette::for_theme(OverlayTheme::Light);

        assert_ne!(dark.bg, light.bg);
        assert_ne!(dark.card, light.card);
        assert_ne!(dark.text, light.text);
        assert_ne!(dark.bg, dark.text);
        assert_ne!(light.bg, light.text);
    }
}
