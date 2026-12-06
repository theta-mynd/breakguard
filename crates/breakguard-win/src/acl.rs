use crate::paths::{Result, WinError};
use std::path::Path;
use windows::Win32::Foundation::{ERROR_SUCCESS, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT,
    SetNamedSecurityInfoW,
};
use windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, PROTECTED_DACL_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR,
};
use windows::core::{BOOL, HSTRING, PWSTR};

/// Applies a protected SDDL DACL string to a directory or file.
fn apply_sddl(path: &Path, sddl: &str) -> Result<()> {
    let sddl_h = HSTRING::from(sddl);
    let mut sd = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &sddl_h,
            SDDL_REVISION_1,
            &mut sd,
            None,
        )?;
    }

    let result = (|| -> Result<()> {
        let mut dacl_present = BOOL::from(false);
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut dacl_defaulted = BOOL::from(false);
        unsafe {
            GetSecurityDescriptorDacl(sd, &mut dacl_present, &mut dacl, &mut dacl_defaulted)?;
        }
        if !dacl_present.as_bool() || dacl.is_null() {
            return Err(WinError::Message(format!(
                "missing DACL in security descriptor for {}",
                path.display()
            )));
        }

        let path_wide: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut path_mut = path_wide;
        let status = unsafe {
            SetNamedSecurityInfoW(
                PWSTR(path_mut.as_mut_ptr()),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(dacl),
                None,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(WinError::Win32(windows::core::Error::from(status)));
        }
        Ok(())
    })();

    unsafe {
        let _ = LocalFree(Some(HLOCAL(sd.0)));
    }
    result
}

/// Hardens `C:\Program Files\breakguard`: SYSTEM/Admins Full Control; Users Read & Execute only.
pub fn harden_install_dir(path: &Path) -> Result<()> {
    apply_sddl(
        path,
        "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)",
    )
}

/// Hardens `C:\ProgramData\breakguard`: SYSTEM/Admins Full Control; Users Read-only (no write/delete).
pub fn harden_data_dir(path: &Path) -> Result<()> {
    apply_sddl(
        path,
        "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;FRFX;;;BU)(A;OICIIO;FR;;;BU)",
    )
}

/// Hardens `C:\ProgramData\breakguard\logs`: SYSTEM and Admins only.
pub fn harden_logs_dir(path: &Path) -> Result<()> {
    apply_sddl(path, "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)")
}
