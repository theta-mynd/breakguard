use crate::paths::{Result, WinError};
use breakguard_core::{ManagedUser, ResolvedLanguage};
use std::ffi::c_void;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::NetworkManagement::NetManagement::{
    LG_INCLUDE_INDIRECT, LOCALGROUP_USERS_INFO_0, NERR_Success, NetApiBufferFree,
    NetUserGetLocalGroups,
};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{
    CreateWellKnownSid, GetTokenInformation, LookupAccountNameW, LookupAccountSidW, PSID,
    SID_NAME_USE, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation, WinBuiltinAdministratorsSid,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{HSTRING, PCWSTR, PWSTR};

/// Checks if the current process is running with elevated Administrator privileges.
pub fn is_process_elevated() -> Result<bool> {
    let mut token = HANDLE::default();
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
    }
    let res = (|| -> Result<bool> {
        let mut elevation = TOKEN_ELEVATION::default();
        let mut returned = 0u32;
        unsafe {
            GetTokenInformation(
                token,
                TokenElevation,
                Some((&raw mut elevation).cast::<c_void>()),
                u32::try_from(std::mem::size_of::<TOKEN_ELEVATION>()).unwrap_or(4),
                &mut returned,
            )?;
        }
        Ok(elevation.TokenIsElevated != 0)
    })();
    unsafe {
        let _ = CloseHandle(token);
    }
    res
}

/// Converts a raw Windows `PSID` into its `S-1-5-...` string form.
pub fn sid_to_string(psid: PSID) -> Result<String> {
    let mut wide_ptr = PWSTR::null();
    unsafe {
        ConvertSidToStringSidW(psid, &mut wide_ptr)?;
    }
    let text = unsafe { wide_ptr.to_string() }.unwrap_or_default();
    unsafe {
        let _ = LocalFree(Some(HLOCAL(wide_ptr.0.cast::<c_void>())));
    }
    Ok(text)
}

/// Resolves a local or domain Windows username to a canonical `ManagedUser { sid, username }`.
pub fn resolve_user_sid(username: &str) -> Result<ManagedUser> {
    let account_h = HSTRING::from(username);
    let mut sid_size = 0u32;
    let mut domain_size = 0u32;
    let mut sid_use = SID_NAME_USE::default();

    unsafe {
        let _ = LookupAccountNameW(
            None,
            &account_h,
            None,
            &mut sid_size,
            None,
            &mut domain_size,
            &mut sid_use,
        );
    }
    if sid_size == 0 {
        return Err(WinError::Message(format!(
            "Windows user account '{username}' was not found"
        )));
    }

    let mut sid_buf = vec![0u8; sid_size as usize];
    let mut domain_buf = vec![0u16; domain_size.max(1) as usize];
    let psid = PSID(sid_buf.as_mut_ptr().cast::<c_void>());
    unsafe {
        LookupAccountNameW(
            None,
            &account_h,
            Some(psid),
            &mut sid_size,
            Some(PWSTR(domain_buf.as_mut_ptr())),
            &mut domain_size,
            &mut sid_use,
        )?;
    }

    let sid = sid_to_string(psid)?;

    // Also look up the canonical account name from the SID.
    let mut name_len = 0u32;
    let mut dom_len = 0u32;
    unsafe {
        let _ = LookupAccountSidW(
            None,
            psid,
            None,
            &mut name_len,
            None,
            &mut dom_len,
            &mut sid_use,
        );
    }
    let canonical_name = if name_len > 0 {
        let mut name_buf = vec![0u16; name_len as usize];
        let mut dom2_buf = vec![0u16; dom_len.max(1) as usize];
        if unsafe {
            LookupAccountSidW(
                None,
                psid,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                Some(PWSTR(dom2_buf.as_mut_ptr())),
                &mut dom_len,
                &mut sid_use,
            )
        }
        .is_ok()
        {
            String::from_utf16_lossy(&name_buf[..name_len as usize])
        } else {
            username.to_string()
        }
    } else {
        username.to_string()
    };

    Ok(ManagedUser {
        sid,
        username: canonical_name,
    })
}

/// Returns the localized name of the built-in `Administrators` group (`S-1-5-32-544`).
fn builtin_administrators_group_name() -> Result<String> {
    let mut sid_buf = vec![0u8; 68];
    let mut sid_size = u32::try_from(sid_buf.len()).unwrap_or(68);
    let psid = PSID(sid_buf.as_mut_ptr().cast::<c_void>());
    unsafe {
        CreateWellKnownSid(WinBuiltinAdministratorsSid, None, Some(psid), &mut sid_size)?;
    }
    let mut name_len = 0u32;
    let mut dom_len = 0u32;
    let mut sid_use = SID_NAME_USE::default();
    unsafe {
        let _ = LookupAccountSidW(
            None,
            psid,
            None,
            &mut name_len,
            None,
            &mut dom_len,
            &mut sid_use,
        );
    }
    let mut name_buf = vec![0u16; name_len.max(1) as usize];
    let mut dom_buf = vec![0u16; dom_len.max(1) as usize];
    unsafe {
        LookupAccountSidW(
            None,
            psid,
            Some(PWSTR(name_buf.as_mut_ptr())),
            &mut name_len,
            Some(PWSTR(dom_buf.as_mut_ptr())),
            &mut dom_len,
            &mut sid_use,
        )?;
    }
    Ok(String::from_utf16_lossy(&name_buf[..name_len as usize]))
}

/// Returns `true` if `username` is a member (direct or indirect) of local `Administrators`.
pub fn is_user_in_administrators(username: &str) -> Result<bool> {
    let admin_group = builtin_administrators_group_name()?;
    let user_h = HSTRING::from(username);
    let mut buf_ptr: *mut u8 = std::ptr::null_mut();
    let mut entries_read = 0u32;
    let mut total_entries = 0u32;

    let status = unsafe {
        NetUserGetLocalGroups(
            PCWSTR::null(),
            &user_h,
            0,
            LG_INCLUDE_INDIRECT,
            &mut buf_ptr,
            u32::MAX,
            &mut entries_read,
            &mut total_entries,
        )
    };
    if status != NERR_Success {
        return Ok(false);
    }

    let is_admin = if buf_ptr.is_null() || entries_read == 0 {
        false
    } else {
        let items = unsafe {
            std::slice::from_raw_parts(
                buf_ptr.cast::<LOCALGROUP_USERS_INFO_0>(),
                entries_read as usize,
            )
        };
        items.iter().any(|entry| {
            let group_name = unsafe { entry.lgrui0_name.to_string() }.unwrap_or_default();
            group_name.eq_ignore_ascii_case(&admin_group)
        })
    };

    if !buf_ptr.is_null() {
        unsafe {
            let _ = NetApiBufferFree(Some(buf_ptr.cast::<c_void>()));
        }
    }
    Ok(is_admin)
}

/// Detects the current Windows UI language (`Ja` for Japanese, `En` otherwise).
pub fn detect_os_language() -> ResolvedLanguage {
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    let primary_lang = lang_id & 0x03FF;
    if primary_lang == 0x11 {
        ResolvedLanguage::Ja
    } else {
        ResolvedLanguage::En
    }
}
