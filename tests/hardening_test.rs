//! Production hardening: secrets go to the OS credential store, and platforms without one
//! say so instead of silently keeping the secret in memory.

use zeno_platform::PlatformCredentialManager;

/// Real Windows Credential Manager roundtrip (other platforms have no OS store and report it).
#[cfg(windows)]
#[test]
fn test_m18_credential_manager_secure_roundtrip() {
    let target_key = "zenocast_test_roundtrip";
    let secret = "test-secret-value";
    let _ = PlatformCredentialManager::delete_credential(target_key);
    PlatformCredentialManager::set_credential(target_key, "zenocast", secret).unwrap();
    assert_eq!(
        PlatformCredentialManager::get_credential(target_key).unwrap(),
        Some(secret.to_string())
    );
    assert!(PlatformCredentialManager::delete_credential(target_key).unwrap());
    assert_eq!(PlatformCredentialManager::get_credential(target_key).unwrap(), None);
}

#[cfg(not(windows))]
#[test]
fn test_m18_credential_manager_reports_missing_store() {
    assert!(PlatformCredentialManager::set_credential("zc", "u", "s").is_err());
}
