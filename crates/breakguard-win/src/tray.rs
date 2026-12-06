use crate::paths::{CONFIG_PATH, Result, STATE_PATH, load_config, load_state};
use crate::users::detect_os_language;
use breakguard_core::{
    Messages, NotificationKind, Phase, ResolvedLanguage, StateStore, format_local_hhmm,
};
use std::cell::RefCell;
use std::path::Path;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, IDI_SHIELD,
    KillTimer, LoadIconW, MSG, PostQuitMessage, RegisterClassW, SetTimer, TranslateMessage,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_DESTROY, WM_ENDSESSION, WM_LBUTTONUP,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
};
use windows::core::{HSTRING, PCWSTR};

const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
const TIMER_POLL_ID: usize = 1;
const TRAY_ICON_ID: u32 = 1;
const NOTIFICATION_FRESHNESS_SECS: i64 = 120;

struct TrayState {
    sid: String,
    hwnd: HWND,
    last_shown_seq: u64,
    last_tooltip: String,
}

thread_local! {
    static TRAY_STATE: RefCell<Option<TrayState>> = const { RefCell::new(None) };
}

fn copy_utf16_truncated(dst: &mut [u16], text: &str) {
    dst.fill(0);
    if dst.is_empty() {
        return;
    }
    let max_units = dst.len() - 1;
    let mut written = 0usize;
    for ch in text.chars() {
        let len16 = ch.len_utf16();
        if written + len16 > max_units {
            break;
        }
        let mut buf = [0u16; 2];
        let encoded = ch.encode_utf16(&mut buf);
        dst[written..written + encoded.len()].copy_from_slice(encoded);
        written += encoded.len();
    }
    dst[written] = 0;
}

fn base_nid(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: u32::try_from(std::mem::size_of::<NOTIFYICONDATAW>()).unwrap_or(0),
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        ..Default::default()
    }
}

fn send_balloon(hwnd: HWND, title: &str, body: &str, tip: &str) {
    let mut nid = base_nid(hwnd);
    nid.uFlags = NIF_INFO | NIF_TIP;
    nid.dwInfoFlags = NIIF_INFO;
    copy_utf16_truncated(&mut nid.szInfoTitle, title);
    copy_utf16_truncated(&mut nid.szInfo, body);
    copy_utf16_truncated(&mut nid.szTip, tip);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &raw const nid);
    }
}

fn update_tooltip(hwnd: HWND, tip: &str) {
    let mut nid = base_nid(hwnd);
    nid.uFlags = NIF_TIP;
    copy_utf16_truncated(&mut nid.szTip, tip);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &raw const nid);
    }
}

fn compute_status_text(
    messages: &Messages,
    store: &StateStore,
    sid: &str,
    now: i64,
) -> (String, String, String) {
    let Some(user) = store.users.get(sid) else {
        let idle = messages.tray_tooltip_idle().to_string();
        return (idle.clone(), idle.clone(), idle);
    };
    match &user.phase {
        Phase::Active { lock_at_epoch, .. } => {
            let hhmm = format_local_hhmm(*lock_at_epoch, false);
            let rem_mins = (((*lock_at_epoch - now).max(0) + 59) / 60) as u32;
            let tip = messages.tray_tooltip_active(&hhmm, rem_mins);
            let title = messages.session_start_title().to_string();
            let body = messages.session_start_body(&hhmm, rem_mins);
            (tip, title, body)
        }
        Phase::Paused { remaining_secs, .. } => {
            let approx_until = now + *remaining_secs;
            let hhmm = format_local_hhmm(approx_until, false);
            let rem_mins = (((*remaining_secs).max(0) + 59) / 60) as u32;
            let tip = messages.tray_tooltip_active(&hhmm, rem_mins);
            (
                tip,
                messages.session_start_title().to_string(),
                messages.session_start_body(&hhmm, rem_mins),
            )
        }
        Phase::Break { break_until_epoch } => {
            let hhmm = format_local_hhmm(*break_until_epoch, true);
            let tip = messages.tray_tooltip_break(&hhmm);
            (
                tip,
                messages.overlay_heading().to_string(),
                messages.overlay_body(&hhmm),
            )
        }
        Phase::Idle => {
            let idle = messages.tray_tooltip_idle().to_string();
            (idle.clone(), idle.clone(), idle)
        }
    }
}

fn poll_tray_state(force_balloon: bool) {
    let sid = TRAY_STATE.with(|c| c.borrow().as_ref().map(|s| s.sid.clone()));
    let Some(sid) = sid else {
        return;
    };
    let hwnd = TRAY_STATE.with(|c| c.borrow().as_ref().map(|s| s.hwnd).unwrap_or_default());

    let cfg = load_config(Path::new(CONFIG_PATH)).unwrap_or_default();
    if !cfg.is_managed_sid(&sid) {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return;
    }
    let store = load_state(Path::new(STATE_PATH)).unwrap_or_default();
    let now = chrono::Utc::now().timestamp();
    let resolved = ResolvedLanguage::resolve(cfg.language, detect_os_language());
    let messages = Messages::new(resolved);

    let (tip, status_title, status_body) = compute_status_text(&messages, &store, &sid, now);

    let mut balloon_to_show: Option<(String, String, Option<u64>)> = None;
    if force_balloon {
        balloon_to_show = Some((status_title, status_body, None));
    } else if let Some(user) = store.users.get(&sid)
        && let Some(notif) = &user.last_notification
    {
        let last_seq = TRAY_STATE.with(|c| {
            c.borrow()
                .as_ref()
                .map(|s| s.last_shown_seq)
                .unwrap_or(u64::MAX)
        });
        if notif.seq > last_seq
            && (now - notif.created_at_epoch).abs() <= NOTIFICATION_FRESHNESS_SECS
        {
            let hhmm = format_local_hhmm(notif.lock_at_epoch, false);
            let (title, body) = match notif.kind {
                NotificationKind::SessionStart => (
                    messages.session_start_title().to_string(),
                    messages.session_start_body(&hhmm, notif.remaining_minutes),
                ),
                NotificationKind::PreLockWarning => (
                    messages.pre_lock_warning_title().to_string(),
                    messages.pre_lock_warning_body(&hhmm, notif.remaining_minutes),
                ),
            };
            balloon_to_show = Some((title, body, Some(notif.seq)));
        }
    }

    if let Some((title, body, new_seq)) = balloon_to_show {
        send_balloon(hwnd, &title, &body, &tip);
        TRAY_STATE.with(|c| {
            if let Some(s) = c.borrow_mut().as_mut() {
                if let Some(seq) = new_seq {
                    s.last_shown_seq = seq;
                }
                s.last_tooltip = tip;
            }
        });
    } else {
        let should_update_tip =
            TRAY_STATE.with(|c| c.borrow().as_ref().is_some_and(|s| s.last_tooltip != tip));
        if should_update_tip {
            update_tooltip(hwnd, &tip);
            TRAY_STATE.with(|c| {
                if let Some(s) = c.borrow_mut().as_mut() {
                    s.last_tooltip = tip;
                }
            });
        }
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TIMER if wparam.0 == TIMER_POLL_ID => {
            poll_tray_state(false);
            LRESULT(0)
        }
        WM_TRAY_CALLBACK => {
            let event = (lparam.0 as u32) & 0xFFFF;
            if event == WM_LBUTTONUP || event == WM_RBUTTONUP {
                poll_tray_state(true);
            }
            LRESULT(0)
        }
        WM_CLOSE | WM_ENDSESSION => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let nid = base_nid(hwnd);
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_POLL_ID);
                let _ = Shell_NotifyIconW(NIM_DELETE, &raw const nid);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Runs the user-session system tray status and notification helper.
pub fn run_tray(sid: String) -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let hinstance = unsafe { GetModuleHandleW(None)? };
    let class_name = HSTRING::from("BreakGuardTrayClass");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(tray_wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&raw const wc);
    }

    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            &class_name,
            &HSTRING::from("BreakGuardTray"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance.into()),
            None,
        )?
    };

    let icon = unsafe { LoadIconW(None, IDI_SHIELD)? };
    let mut nid = base_nid(hwnd);
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY_CALLBACK;
    nid.hIcon = icon;
    copy_utf16_truncated(&mut nid.szTip, "BreakGuard");
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &raw const nid);
    }

    TRAY_STATE.with(|c| {
        *c.borrow_mut() = Some(TrayState {
            sid,
            hwnd,
            last_shown_seq: 0,
            last_tooltip: String::new(),
        });
    });

    poll_tray_state(false);
    unsafe {
        let _ = SetTimer(Some(hwnd), TIMER_POLL_ID, 2000, None);
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }

    TRAY_STATE.with(|c| {
        *c.borrow_mut() = None;
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::copy_utf16_truncated;

    #[test]
    fn truncates_utf16_safely_including_japanese_and_surrogate_pairs() {
        let mut buf = [0u16; 6];
        copy_utf16_truncated(&mut buf, "14:30 まで使えます");
        assert_eq!(buf[5], 0);
        let decoded = String::from_utf16(&buf[..5]).unwrap();
        assert_eq!(decoded, "14:30");

        // Surrogate pair (2 UTF-16 code units) must not be split when only 1 slot remains
        let mut buf2 = [0u16; 4]; // max 3 UTF-16 code units + NUL
        copy_utf16_truncated(&mut buf2, "ab\u{1F6E1}cd");
        assert_eq!(buf2[2], 0);
        assert_eq!(buf2[3], 0);
        let decoded2 = String::from_utf16(&buf2[..2]).unwrap();
        assert_eq!(decoded2, "ab");
    }
}
