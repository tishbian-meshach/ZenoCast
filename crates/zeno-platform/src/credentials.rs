//! Windows Credential Manager storage for secrets (stream keys, tokens).
//!
//! On other platforms there is no OS store here: `set_credential` returns an error and
//! callers keep the secret in their owner-only preferences file instead. Failures are
//! always reported, never papered over with an in-memory copy that is lost on exit.
#[cfg(windows)]
use windows::core::PCWSTR;
#[cfg(windows)]
use windows::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_FLAGS,
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
};

#[cfg(windows)]
/// Helper to convert a Rust string to a null-terminated UTF-16 wide string.
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Secure credential store backed by Windows Credential Manager.
pub struct PlatformCredentialManager;

impl PlatformCredentialManager {
    /// Stores a secret credential under a target key name.
    pub fn set_credential(target_name: &str, user_name: &str, secret: &str) -> Result<(), String> {
        #[cfg(windows)]
        {
            let target_wide = to_wide(target_name);
            let user_wide = to_wide(user_name);
            let secret_bytes = secret.as_bytes();

            let credential = CREDENTIALW {
                Flags: CRED_FLAGS(0),
                Type: CRED_TYPE_GENERIC,
                TargetName: windows::core::PWSTR(target_wide.as_ptr() as *mut u16),
                Comment: windows::core::PWSTR(std::ptr::null_mut()),
                LastWritten: windows::Win32::Foundation::FILETIME::default(),
                CredentialBlobSize: secret_bytes.len() as u32,
                CredentialBlob: secret_bytes.as_ptr() as *mut u8,
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                AttributeCount: 0,
                Attributes: std::ptr::null_mut(),
                TargetAlias: windows::core::PWSTR(std::ptr::null_mut()),
                UserName: windows::core::PWSTR(user_wide.as_ptr() as *mut u16),
            };

            // SAFETY: CredWriteW writes a valid pointer to CREDENTIALW initialized with valid wide strings
            // and byte buffers within the lifetime of this function call.
            let result = unsafe { CredWriteW(&credential, 0) };
            result.map_err(|e| format!("Windows Credential Manager refused the secret: {e}"))
        }

        #[cfg(not(windows))]
        {
            let _ = (target_name, user_name, secret);
            Err("No OS credential store on this platform".into())
        }
    }

    /// Retrieves a secret credential by target key name.
    pub fn get_credential(target_name: &str) -> Result<Option<String>, String> {
        #[cfg(windows)]
        {
            let target_wide = to_wide(target_name);
            let mut cred_ptr: *mut CREDENTIALW = std::ptr::null_mut();

            // SAFETY: CredReadW reads the target credentials into an allocated CREDENTIALW pointer
            // which is then freed via CredFree.
            let result = unsafe {
                CredReadW(
                    PCWSTR(target_wide.as_ptr()),
                    CRED_TYPE_GENERIC,
                    0,
                    &mut cred_ptr,
                )
            };

            if result.is_ok() && !cred_ptr.is_null() {
                // SAFETY: cred_ptr is a valid non-null pointer returned by successful CredReadW
                let cred = unsafe { &*cred_ptr };
                let secret_slice = if cred.CredentialBlobSize > 0 && !cred.CredentialBlob.is_null()
                {
                    // SAFETY: CredentialBlob points to CredentialBlobSize valid bytes
                    unsafe {
                        std::slice::from_raw_parts(
                            cred.CredentialBlob,
                            cred.CredentialBlobSize as usize,
                        )
                    }
                } else {
                    &[]
                };

                let secret = String::from_utf8_lossy(secret_slice).to_string();

                // SAFETY: CredFree releases the buffer allocated by CredReadW
                unsafe { CredFree(cred_ptr as *const std::ffi::c_void) };
                return Ok(Some(secret));
            }
        }

        #[cfg(not(windows))]
        let _ = target_name;
        Ok(None)
    }

    /// Deletes a stored credential by target key name.
    pub fn delete_credential(target_name: &str) -> Result<bool, String> {
        #[allow(unused_mut)]
        let mut found = false;

        #[cfg(windows)]
        {
            let target_wide = to_wide(target_name);
            // SAFETY: CredDeleteW takes a null-terminated PCWSTR and generic credential type.
            let result = unsafe { CredDeleteW(PCWSTR(target_wide.as_ptr()), CRED_TYPE_GENERIC, 0) };
            if result.is_ok() {
                found = true;
            }
        }

        #[cfg(not(windows))]
        let _ = target_name;
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn non_windows_reports_no_store_instead_of_pretending() {
        assert!(PlatformCredentialManager::set_credential("zc_test", "u", "s").is_err());
        assert_eq!(PlatformCredentialManager::get_credential("zc_test").unwrap(), None);
    }
}
