use crate::paths::Result;
use crate::users::sid_to_string;
use breakguard_core::SessionInfo;
use std::ffi::c_void;
use std::path::Path;
use windows::Win32::Foundation::{CloseHandle, HANDLE, STILL_ACTIVE};
use windows::Win32::Security::{
    DuplicateTokenEx, GetTokenInformation, SecurityIdentification, TOKEN_ALL_ACCESS, TOKEN_QUERY,
    TOKEN_USER, TokenPrimary, TokenUser,
};
use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SERVER_HANDLE, WTS_SESSION_INFO_1W, WTS_SESSIONSTATE_UNLOCK, WTSActive,
    WTSDisconnectSession, WTSEnumerateSessionsExW, WTSFreeMemoryExW, WTSINFOEXW,
    WTSQuerySessionInformationW, WTSQueryUserToken, WTSSessionInfoEx, WTSTypeSessionInfoLevel1,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, GetExitCodeProcess,
    PROCESS_INFORMATION, STARTUPINFOW, TerminateProcess,
};
use windows::core::{BOOL, HSTRING, PWSTR};

/// Handle to a spawned user-session child process (`overlay` or `tray`).
pub struct ChildProcessHandle {
    handle: HANDLE,
}

unsafe impl Send for ChildProcessHandle {}

impl ChildProcessHandle {
    pub fn is_running(&self) -> bool {
        let mut exit_code = 0u32;
        if unsafe { GetExitCodeProcess(self.handle, &mut exit_code) }.is_err() {
            return false;
        }
        exit_code == STILL_ACTIVE.0 as u32
    }

    pub fn terminate(&self) {
        unsafe {
            let _ = TerminateProcess(self.handle, 1);
        }
    }
}

impl Drop for ChildProcessHandle {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

/// Resolves the logged-on user SID for a WTS session ID.
pub fn query_session_sid(session_id: u32) -> Result<String> {
    let mut token = HANDLE::default();
    unsafe {
        WTSQueryUserToken(session_id, &mut token)?;
    }
    let res = (|| -> Result<String> {
        let mut needed = 0u32;
        unsafe {
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
        }
        let mut buf = vec![0u8; needed.max(1) as usize];
        unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                Some(buf.as_mut_ptr().cast::<c_void>()),
                needed,
                &mut needed,
            )?;
        }
        let token_user = unsafe { &*buf.as_ptr().cast::<TOKEN_USER>() };
        sid_to_string(token_user.User.Sid)
    })();
    unsafe {
        let _ = CloseHandle(token);
    }
    res
}

/// Checks whether a WTS session is currently unlocked using `WTSSessionInfoEx`.
pub fn is_session_unlocked(session_id: u32) -> bool {
    let mut info_ptr: PWSTR = PWSTR::null();
    let mut bytes_returned = 0u32;
    let ok = unsafe {
        WTSQuerySessionInformationW(
            Some(WTS_CURRENT_SERVER_HANDLE),
            session_id,
            WTSSessionInfoEx,
            &mut info_ptr,
            &mut bytes_returned,
        )
    }
    .is_ok();
    if !ok || info_ptr.is_null() {
        return false;
    }

    let unlocked = if (bytes_returned as usize) >= std::mem::size_of::<WTSINFOEXW>() {
        let info = unsafe { &*info_ptr.0.cast::<WTSINFOEXW>() };
        if info.Level == 1 {
            let flags = unsafe { info.Data.WTSInfoExLevel1.SessionFlags };
            // Windows 8/10/11: WTS_SESSIONSTATE_UNLOCK (1) means unlocked.
            flags == WTS_SESSIONSTATE_UNLOCK as i32
        } else {
            false
        }
    } else {
        false
    };

    unsafe {
        windows::Win32::System::RemoteDesktop::WTSFreeMemory(info_ptr.0.cast::<c_void>());
    }
    unlocked
}

/// Enumerates all active console/RDP user sessions along with their user SID and lock state.
pub fn enumerate_active_user_sessions() -> Vec<SessionInfo> {
    let mut level = 1u32;
    let mut session_ptr: *mut WTS_SESSION_INFO_1W = std::ptr::null_mut();
    let mut count = 0u32;

    if unsafe {
        WTSEnumerateSessionsExW(
            Some(WTS_CURRENT_SERVER_HANDLE),
            &mut level,
            0,
            &mut session_ptr,
            &mut count,
        )
    }
    .is_err()
        || session_ptr.is_null()
    {
        return Vec::new();
    }

    let mut sessions = Vec::new();
    let slice = unsafe { std::slice::from_raw_parts(session_ptr, count as usize) };
    for entry in slice {
        if entry.SessionId == 0 || entry.State != WTSActive {
            continue;
        }
        if let Ok(sid) = query_session_sid(entry.SessionId) {
            let unlocked = is_session_unlocked(entry.SessionId);
            sessions.push(SessionInfo {
                session_id: entry.SessionId,
                sid,
                unlocked,
            });
        }
    }

    unsafe {
        let _ = WTSFreeMemoryExW(
            WTSTypeSessionInfoLevel1,
            session_ptr.cast::<c_void>(),
            count,
        );
    }
    sessions
}

/// Disconnects (locks) the specified WTS session immediately.
pub fn lock_session(session_id: u32) -> Result<()> {
    unsafe {
        WTSDisconnectSession(Some(WTS_CURRENT_SERVER_HANDLE), session_id, false)?;
    }
    Ok(())
}

/// Quotes a Windows command-line argument if needed.
fn quote_win_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| c == ' ' || c == '\t' || c == '"') {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(backslashes));
                backslashes = 0;
                out.push(ch);
            }
        }
    }
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

/// Spawns `exe_path` with `args` inside the specified interactive user session (`winsta0\default`).
pub fn spawn_in_user_session(
    session_id: u32,
    exe_path: &Path,
    args: &[String],
) -> Result<ChildProcessHandle> {
    let mut user_token = HANDLE::default();
    unsafe {
        WTSQueryUserToken(session_id, &mut user_token)?;
    }

    let mut primary_token = HANDLE::default();
    let dup_res = unsafe {
        DuplicateTokenEx(
            user_token,
            TOKEN_ALL_ACCESS,
            None,
            SecurityIdentification,
            TokenPrimary,
            &mut primary_token,
        )
    };
    unsafe {
        let _ = CloseHandle(user_token);
    }
    dup_res?;

    let mut env_block: *mut c_void = std::ptr::null_mut();
    let env_ok = unsafe { CreateEnvironmentBlock(&mut env_block, Some(primary_token), false) };
    if env_ok.is_err() {
        env_block = std::ptr::null_mut();
    }

    let cmdline = std::iter::once(quote_win_arg(&exe_path.to_string_lossy()))
        .chain(args.iter().map(|a| quote_win_arg(a)))
        .collect::<Vec<_>>()
        .join(" ");
    let mut cmdline_wide: Vec<u16> = cmdline.encode_utf16().chain(std::iter::once(0)).collect();
    let desktop_h = HSTRING::from(r"winsta0\default");

    let mut si = STARTUPINFOW {
        cb: u32::try_from(std::mem::size_of::<STARTUPINFOW>()).unwrap_or(0),
        lpDesktop: PWSTR(desktop_h.as_ptr().cast_mut()),
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();
    let mut flags = CREATE_NO_WINDOW;
    if !env_block.is_null() {
        flags |= CREATE_UNICODE_ENVIRONMENT;
    }

    let spawn_res = unsafe {
        CreateProcessAsUserW(
            Some(primary_token),
            None,
            Some(PWSTR(cmdline_wide.as_mut_ptr())),
            None,
            None,
            false,
            flags,
            if env_block.is_null() {
                None
            } else {
                Some(env_block.cast_const())
            },
            None,
            &raw mut si,
            &mut pi,
        )
    };

    if !env_block.is_null() {
        unsafe {
            let _ = DestroyEnvironmentBlock(env_block);
        }
    }
    unsafe {
        let _ = CloseHandle(primary_token);
    }
    spawn_res?;

    if !pi.hThread.is_invalid() {
        unsafe {
            let _ = CloseHandle(pi.hThread);
        }
    }
    Ok(ChildProcessHandle {
        handle: pi.hProcess,
    })
}

/// Checks if `TOKEN_QUERY` is unused warning suppression.
#[allow(dead_code)]
fn _keep_token_query() {
    let _ = TOKEN_QUERY;
    let _ = BOOL::from(true);
}

#[cfg(test)]
mod tests {
    use super::quote_win_arg;

    #[test]
    fn quotes_windows_arguments_safely() {
        assert_eq!(quote_win_arg("overlay"), "overlay");
        assert_eq!(
            quote_win_arg(r"C:\Program Files\breakguard\breakguard.exe"),
            r#""C:\Program Files\breakguard\breakguard.exe""#
        );
        assert_eq!(quote_win_arg(r#"say "hi""#), r#""say \"hi\"""#);
    }
}
