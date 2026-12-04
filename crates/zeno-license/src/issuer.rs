//! Vendor-side license authority: issues keys and device certificates.
//!
//! Only compiled with the `issuer` feature (the `zenocast-license` tool, tests). It is an
//! in-memory reference of the server described in docs/LICENSE_API.md; a production
//! server keeps the same signing rules and stores its records in a database.

use parking_lot::RwLock;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use crate::certificate::{Edition, LicenseCertificate, LicenseKey, LicensePayload};
use crate::crypto::signing;

#[derive(Debug, Clone)]
struct Record {
    payload: LicensePayload,
    devices: HashSet<String>,
    revoked: bool,
}

/// License authority holding the private signing seed.
pub struct LicenseServer {
    seed: [u8; 32],
    records: RwLock<HashMap<Uuid, Record>>,
}

impl LicenseServer {
    /// Authority for a signing seed (keep the seed secret).
    pub fn new(seed: [u8; 32]) -> Self {
        Self {
            seed,
            records: RwLock::new(HashMap::new()),
        }
    }

    /// Public key to compile into the app (`ZENOCAST_LICENSE_PUBKEY`).
    pub fn public_key(&self) -> [u8; 32] {
        signing::public_key(&self.seed)
    }

    /// Issues a signed license key.
    pub fn issue_license(
        &self,
        customer_id: &str,
        edition: Edition,
        seat_count: u32,
        features: u64,
        duration_secs: Option<u64>,
        now_sec: u64,
    ) -> LicenseKey {
        let payload = LicensePayload {
            license_id: Uuid::new_v4(),
            customer_id: customer_id.to_string(),
            edition,
            seat_count,
            features,
            issued_at: now_sec,
            expires_at: duration_secs.map(|d| now_sec + d),
        };
        let bytes = serde_json::to_vec(&payload).unwrap_or_default();
        let signature = signing::sign(&self.seed, &bytes);
        self.records.write().insert(
            payload.license_id,
            Record {
                payload: payload.clone(),
                devices: HashSet::new(),
                revoked: false,
            },
        );
        LicenseKey { payload, signature }
    }

    /// Signs a certificate binding `payload` to `device_fingerprint` (also used for offline
    /// activation files).
    pub fn certify(
        &self,
        payload: &LicensePayload,
        device_fingerprint: &str,
        now_sec: u64,
    ) -> LicenseCertificate {
        let mut cert = LicenseCertificate {
            license_id: payload.license_id,
            customer_id: payload.customer_id.clone(),
            edition: payload.edition,
            features: payload.features,
            expires_at: payload.expires_at,
            device_fingerprint: device_fingerprint.to_string(),
            issued_at: now_sec,
            server_signature: [0; 64],
        };
        let bytes = cert.signed_bytes().unwrap_or_default();
        cert.server_signature = signing::sign(&self.seed, &bytes);
        cert
    }

    /// `POST /activate`.
    pub fn activate(
        &self,
        key_str: &str,
        device_fingerprint: &str,
        now_sec: u64,
    ) -> Result<LicenseCertificate, String> {
        let key = LicenseKey::from_key_string(key_str)?;
        if !key.verify(&self.public_key()) {
            return Err("The license key signature is invalid".into());
        }
        let mut records = self.records.write();
        let rec = records
            .get_mut(&key.payload.license_id)
            .ok_or("Unknown license")?;
        if rec.revoked {
            return Err("License revoked".into());
        }
        if rec.payload.expires_at.is_some_and(|e| now_sec > e) {
            return Err("License expired".into());
        }
        if !rec.devices.contains(device_fingerprint)
            && rec.devices.len() as u32 >= rec.payload.seat_count
        {
            return Err(format!(
                "All {} seats are in use. Deactivate another machine first.",
                rec.payload.seat_count
            ));
        }
        rec.devices.insert(device_fingerprint.to_string());
        let payload = rec.payload.clone();
        drop(records);
        Ok(self.certify(&payload, device_fingerprint, now_sec))
    }

    /// `POST /heartbeat`.
    pub fn heartbeat(
        &self,
        license_id: Uuid,
        device_fingerprint: &str,
        now_sec: u64,
    ) -> Result<LicenseCertificate, String> {
        let records = self.records.read();
        let rec = records.get(&license_id).ok_or("Unknown license")?;
        if rec.revoked {
            return Err("License revoked".into());
        }
        if !rec.devices.contains(device_fingerprint) {
            return Err("Device seat was revoked".into());
        }
        let payload = rec.payload.clone();
        drop(records);
        Ok(self.certify(&payload, device_fingerprint, now_sec))
    }

    /// `POST /deactivate`.
    pub fn deactivate(&self, license_id: Uuid, device_fingerprint: &str) -> Result<(), String> {
        let mut records = self.records.write();
        let rec = records.get_mut(&license_id).ok_or("Unknown license")?;
        if rec.devices.remove(device_fingerprint) {
            Ok(())
        } else {
            Err("Device was not registered under this license".into())
        }
    }

    /// `POST /revoke` (admin).
    pub fn revoke(&self, license_id: Uuid) {
        if let Some(rec) = self.records.write().get_mut(&license_id) {
            rec.revoked = true;
            rec.devices.clear();
        }
    }
}
