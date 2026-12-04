//! Device fingerprint: a SHA-256 of the operating system's machine identifier.
//!
//! - Windows: `HKLM\SOFTWARE\Microsoft\Cryptography\MachineGuid` (set at install).
//! - Linux: `/etc/machine-id` (or the D-Bus copy).
//! - macOS: `IOPlatformUUID`.
//!
//! The identifier is salted and hashed so the raw ID never leaves the machine. When no
//! identifier can be read, the host name is used, which is weaker but stable.

use sha2::{Digest, Sha256};
use std::sync::OnceLock;

/// Stable fingerprint of this machine (64 hex characters).
pub fn get_device_fingerprint() -> String {
    static CACHE: OnceLock<String> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let id = machine_id().unwrap_or_else(fallback_id);
            let mut h = Sha256::new();
            h.update(b"zenocast-device-v2\0");
            h.update(std::env::consts::OS.as_bytes());
            h.update(b"\0");
            h.update(id.trim().to_ascii_lowercase().as_bytes());
            format!("{:x}", h.finalize())
        })
        .clone()
}

#[cfg(target_os = "linux")]
fn machine_id() -> Option<String> {
    ["/etc/machine-id", "/var/lib/dbus/machine-id"]
        .iter()
        .find_map(|p| std::fs::read_to_string(p).ok())
        .filter(|s| !s.trim().is_empty())
}

#[cfg(target_os = "windows")]
fn machine_id() -> Option<String> {
    let out = std::process::Command::new("reg")
        .args([
            "query",
            r"HKLM\SOFTWARE\Microsoft\Cryptography",
            "/v",
            "MachineGuid",
        ])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find(|l| l.contains("MachineGuid"))
        .and_then(|l| l.split_whitespace().last())
        .map(str::to_string)
}

#[cfg(target_os = "macos")]
fn machine_id() -> Option<String> {
    let out = std::process::Command::new("ioreg")
        .args(["-rd1", "-c", "IOPlatformExpertDevice"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find(|l| l.contains("IOPlatformUUID"))
        .and_then(|l| l.split('"').nth(3))
        .map(str::to_string)
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn machine_id() -> Option<String> {
    None
}

fn fallback_id() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .or_else(|_| std::fs::read_to_string("/etc/hostname"))
        .unwrap_or_else(|_| "unknown-host".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn fingerprint_is_stable_hex() {
        let a = super::get_device_fingerprint();
        assert_eq!(a.len(), 64);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(a, super::get_device_fingerprint());
    }
}
