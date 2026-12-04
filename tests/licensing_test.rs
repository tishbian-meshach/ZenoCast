//! End-to-end license tests: a real authority (issuer feature) and the customer-side client,
//! talking through the same Transport the app uses.

use std::sync::Arc;

use zeno_license::certificate::{features, Edition, LicenseKey, LicenseState, RestrictedReason};
use zeno_license::client::LocalAuthority;
use zeno_license::crypto::signing;
use zeno_license::{get_device_fingerprint, now_secs, LicenseClient, LicenseServer};

fn authority() -> Arc<LicenseServer> {
    Arc::new(LicenseServer::new(signing::generate_seed()))
}

fn client_for(server: &Arc<LicenseServer>, store: Option<std::path::PathBuf>) -> LicenseClient {
    LicenseClient::with_parts(
        Some(server.public_key()),
        Some(Arc::new(LocalAuthority(server.clone()))),
        store,
    )
}

fn studio_key(server: &LicenseServer, days: Option<u64>) -> String {
    server
        .issue_license("acme", Edition::Studio, 3, features::FEATURE_UNLIMITED, days.map(|d| d * 86400), now_secs())
        .to_key_string()
        .unwrap()
}

#[test]
fn key_roundtrips_through_grouped_base32() {
    let server = authority();
    let key = studio_key(&server, Some(30));
    assert!(key.contains('-'));
    let parsed = LicenseKey::from_key_string(&key).unwrap();
    assert!(parsed.verify(&server.public_key()));
}

#[test]
fn activation_gives_a_valid_device_bound_license() {
    let server = authority();
    let client = client_for(&server, None);
    let now = now_secs();
    assert!(matches!(
        client.get_state(now),
        LicenseState::Restricted { reason: RestrictedReason::NoActivation }
    ));
    client.activate(&studio_key(&server, Some(30)), now).unwrap();
    let state = client.get_state(now);
    assert!(state.is_output_allowed());
    assert_eq!(client.certificate().unwrap().device_fingerprint, get_device_fingerprint());
}

#[test]
fn forged_or_foreign_licenses_are_rejected() {
    let server = authority();
    let other = authority();
    let client = client_for(&server, None);
    // A key signed by another authority.
    assert!(client.activate(&studio_key(&other, None), now_secs()).is_err());

    // A genuine certificate with an edited payload (edition upgraded) fails the signature.
    let key = LicenseKey::from_key_string(&studio_key(&server, None)).unwrap();
    let mut cert = server.certify(&key.payload, &get_device_fingerprint(), now_secs());
    cert.edition = Edition::Team;
    let err = client
        .import_certificate(&serde_json::to_string(&cert).unwrap(), now_secs())
        .unwrap_err();
    assert_eq!(err, RestrictedReason::InvalidSignature.message());

    // Junk signature.
    cert.edition = Edition::Studio;
    cert.server_signature = [1; 64];
    assert!(client
        .import_certificate(&serde_json::to_string(&cert).unwrap(), now_secs())
        .is_err());

    // A certificate for another machine.
    let foreign = server.certify(&key.payload, &"ab".repeat(32), now_secs());
    let err = client
        .import_certificate(&serde_json::to_string(&foreign).unwrap(), now_secs())
        .unwrap_err();
    assert_eq!(err, RestrictedReason::DeviceMismatch.message());
}

#[test]
fn offline_activation_file_works_without_a_server() {
    let server = authority();
    let client = LicenseClient::with_parts(Some(server.public_key()), None, None);
    let key = LicenseKey::from_key_string(&studio_key(&server, Some(10))).unwrap();
    let cert = server.certify(&key.payload, &client.device_fingerprint(), now_secs());
    client
        .import_certificate(&serde_json::to_string(&cert).unwrap(), now_secs())
        .unwrap();
    assert!(client.get_state(now_secs()).is_output_allowed());
    // Without a server, online activation explains the alternative.
    assert!(client.activate(&studio_key(&server, None), now_secs()).is_err());
}

#[test]
fn expiry_grace_period_and_clock_rollback() {
    let server = authority();
    let client = client_for(&server, None);
    let now = now_secs();
    client.activate(&studio_key(&server, Some(30)), now).unwrap();

    // Offline for 5 days: grace period, output still allowed.
    let later = now + 5 * 86400;
    assert!(matches!(client.get_state(later), LicenseState::GracePeriod { .. }));
    // Offline for 20 days: restricted.
    assert!(!client.get_state(now + 20 * 86400).is_output_allowed());
    // Past expiry.
    assert!(matches!(
        client.get_state(now + 40 * 86400),
        LicenseState::Restricted { reason: RestrictedReason::Expired }
            | LicenseState::Restricted { reason: RestrictedReason::GracePeriodExpired }
    ));

    // Clock set back a week after the machine has seen "now".
    client.record_clock(now + 3600);
    assert!(matches!(
        client.get_state(now - 7 * 86400),
        LicenseState::Restricted { reason: RestrictedReason::ClockRollback }
    ));
}

#[test]
fn seats_deactivation_and_revocation() {
    let server = authority();
    let key = server
        .issue_license("acme", Edition::Solo, 1, features::FEATURE_1080P60, None, now_secs())
        .to_key_string()
        .unwrap();
    // Another machine already holds the single seat.
    server.activate(&key, &"cd".repeat(32), now_secs()).unwrap();
    let client = client_for(&server, None);
    assert!(client.activate(&key, now_secs()).unwrap_err().contains("seats"));

    // Free the other seat, then this machine can activate and deactivate.
    let id = LicenseKey::from_key_string(&key).unwrap().payload.license_id;
    server.deactivate(id, &"cd".repeat(32)).unwrap();
    client.activate(&key, now_secs()).unwrap();
    client.deactivate().unwrap();
    assert!(!client.get_state(now_secs()).is_output_allowed());

    // Revocation: the next heartbeat removes the activation.
    client.activate(&key, now_secs()).unwrap();
    server.revoke(id);
    assert!(client.heartbeat(now_secs()).is_err());
    assert!(client.certificate().is_none());
}

#[test]
fn activation_persists_privately_and_reloads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("license.json");
    let server = authority();
    client_for(&server, Some(path.clone()))
        .activate(&studio_key(&server, None), now_secs())
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "activation file must be owner-only");
    }
    let reloaded = client_for(&server, Some(path));
    assert!(reloaded.get_state(now_secs()).is_output_allowed());
}

#[test]
fn a_build_without_a_public_key_licenses_nothing() {
    let client = LicenseClient::with_parts(None, None, None);
    assert!(matches!(
        client.get_state(now_secs()),
        LicenseState::Restricted { reason: RestrictedReason::NotConfigured }
    ));
}
