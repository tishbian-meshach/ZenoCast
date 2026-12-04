//! License client on the customer's machine: activation, heartbeat, deactivation and the
//! locally stored activation.
//!
//! The activation lives in `license.json` in the app's config directory (owner-only
//! permissions on Unix). Everything in it is verified against the compiled-in public key
//! on every check, so editing the file cannot grant a license.

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::certificate::{LicenseCertificate, LicenseKey, LicenseState, RestrictedReason};
use crate::fingerprint::get_device_fingerprint;

/// Tolerance before a clock that moved backwards counts as rollback (DST, NTP corrections).
const CLOCK_SLACK_SECS: u64 = 48 * 3600;
/// How often to re-contact the license server.
pub const HEARTBEAT_INTERVAL_SECS: u64 = 24 * 3600;

/// Network failure classes, so callers can tell "offline" from "refused".
#[derive(Debug, Clone, PartialEq)]
pub enum TransportError {
    /// The server answered with an error status and message.
    Refused(u16, String),
    /// The server could not be reached.
    Unreachable(String),
}

/// How the client talks to the license server (`POST` JSON, JSON response).
pub trait Transport: Send + Sync {
    fn post(&self, path: &str, body: serde_json::Value)
        -> Result<serde_json::Value, TransportError>;
}

/// HTTPS transport to the license server.
pub struct HttpTransport {
    base_url: String,
    agent: ureq::Agent,
}

impl HttpTransport {
    /// Server at `base_url`. Only `https://` is accepted (plain `http://` to localhost is
    /// allowed in debug builds for development).
    pub fn new(base_url: &str) -> Result<Self, String> {
        let url = base_url.trim_end_matches('/');
        let local_dev = cfg!(debug_assertions)
            && (url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost"));
        if !url.starts_with("https://") && !local_dev {
            return Err("The license server must use https://".into());
        }
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .into();
        Ok(Self {
            base_url: url.to_string(),
            agent,
        })
    }
}

impl Transport for HttpTransport {
    fn post(
        &self,
        path: &str,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, TransportError> {
        let url = format!("{}{}", self.base_url, path);
        let mut resp = self
            .agent
            .post(&url)
            .config()
            .http_status_as_error(false)
            .build()
            .send_json(&body)
            .map_err(|e| TransportError::Unreachable(e.to_string()))?;
        let status = resp.status().as_u16();
        let json: serde_json::Value = resp
            .body_mut()
            .with_config()
            .limit(256 * 1024)
            .read_json()
            .unwrap_or(serde_json::Value::Null);
        if (200..300).contains(&status) {
            Ok(json)
        } else {
            let msg = json
                .get("error")
                .and_then(|e| e.as_str())
                .unwrap_or("The license server refused the request")
                .to_string();
            Err(TransportError::Refused(status, msg))
        }
    }
}

/// What is stored on disk.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Stored {
    /// The license key the customer entered (needed to re-activate).
    key: Option<String>,
    certificate: Option<LicenseCertificate>,
    /// Last successful contact with the server; `None` for offline activations.
    last_heartbeat: Option<u64>,
    /// Latest time this machine has seen (clock-rollback detection).
    last_seen: u64,
}

/// Client-side license manager.
pub struct LicenseClient {
    public_key: Option<[u8; 32]>,
    transport: Option<Arc<dyn Transport>>,
    store_path: Option<PathBuf>,
    stored: RwLock<Stored>,
}

impl LicenseClient {
    /// Client for this build: public key and server URL compiled in
    /// (`ZENOCAST_LICENSE_PUBKEY`, `ZENOCAST_LICENSE_SERVER`), activation stored in
    /// `config_dir/license.json`.
    pub fn load(config_dir: PathBuf) -> Self {
        let transport = option_env!("ZENOCAST_LICENSE_SERVER")
            .and_then(|url| HttpTransport::new(url).ok())
            .map(|t| Arc::new(t) as Arc<dyn Transport>);
        Self::with_parts(
            crate::crypto::embedded_public_key(),
            transport,
            Some(config_dir.join("license.json")),
        )
    }

    /// Client with explicit parts (tests, tools).
    pub fn with_parts(
        public_key: Option<[u8; 32]>,
        transport: Option<Arc<dyn Transport>>,
        store_path: Option<PathBuf>,
    ) -> Self {
        let stored = store_path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            public_key,
            transport,
            store_path,
            stored: RwLock::new(stored),
        }
    }

    /// A valid Studio activation from a throwaway authority (tests only).
    #[cfg(feature = "issuer")]
    pub fn new_mock_valid() -> Self {
        let server = crate::issuer::LicenseServer::new(crate::crypto::signing::generate_seed());
        let now = now_secs();
        let key = server.issue_license(
            "test",
            crate::certificate::Edition::Studio,
            3,
            crate::certificate::features::FEATURE_UNLIMITED,
            Some(365 * 86400),
            now,
        );
        let cert = server.certify(&key.payload, &get_device_fingerprint(), now);
        let client = Self::with_parts(Some(server.public_key()), None, None);
        client.stored.write().certificate = Some(cert);
        client
    }

    /// Whether this build can contact a license server.
    pub fn online_activation_available(&self) -> bool {
        self.transport.is_some()
    }

    /// Fingerprint to send to the vendor for an offline activation file.
    pub fn device_fingerprint(&self) -> String {
        get_device_fingerprint()
    }

    /// The installed certificate, if any (shown in Settings; not proof of validity).
    pub fn certificate(&self) -> Option<LicenseCertificate> {
        self.stored.read().certificate.clone()
    }

    /// Current license state.
    pub fn get_state(&self, now_sec: u64) -> LicenseState {
        let Some(pk) = self.public_key else {
            return LicenseState::Restricted {
                reason: RestrictedReason::NotConfigured,
            };
        };
        let stored = self.stored.read();
        if now_sec + CLOCK_SLACK_SECS < stored.last_seen {
            return LicenseState::Restricted {
                reason: RestrictedReason::ClockRollback,
            };
        }
        let Some(cert) = stored.certificate.as_ref() else {
            return LicenseState::Restricted {
                reason: RestrictedReason::NoActivation,
            };
        };
        LicenseState::evaluate(
            cert,
            &pk,
            now_sec,
            &get_device_fingerprint(),
            stored.last_heartbeat,
        )
    }

    /// Records the current time (call periodically) so a clock set backwards is detected.
    pub fn record_clock(&self, now_sec: u64) {
        let changed = {
            let mut s = self.stored.write();
            if now_sec > s.last_seen + 600 {
                s.last_seen = now_sec;
                true
            } else {
                false
            }
        };
        if changed {
            let _ = self.persist();
        }
    }

    /// Activates `key` online for this machine.
    pub fn activate(&self, key: &str, now_sec: u64) -> Result<(), String> {
        let pk = self
            .public_key
            .ok_or_else(|| RestrictedReason::NotConfigured.message().to_string())?;
        let parsed = LicenseKey::from_key_string(key)
            .map_err(|_| "That does not look like a Zenocast license key.".to_string())?;
        if !parsed.verify(&pk) {
            return Err("That license key is not valid.".into());
        }
        if parsed.payload.expires_at.is_some_and(|e| now_sec > e) {
            return Err("That license has expired.".into());
        }
        let transport = self.transport.as_ref().ok_or(
            "Online activation is not available in this build. Use an offline activation file.",
        )?;
        let body = serde_json::json!({
            "key": key.trim(),
            "device_fingerprint": get_device_fingerprint(),
            "client_version": env!("CARGO_PKG_VERSION"),
        });
        let cert = transport
            .post("/activate", body)
            .map_err(describe)
            .and_then(|v| self.accept_certificate(v, &pk, now_sec, true))?;
        {
            let mut s = self.stored.write();
            s.key = Some(key.trim().to_string());
            s.certificate = Some(cert);
            s.last_heartbeat = Some(now_sec);
            s.last_seen = s.last_seen.max(now_sec);
        }
        self.persist()
    }

    /// Installs an offline activation file (a certificate issued for this machine).
    pub fn import_certificate(&self, json: &str, now_sec: u64) -> Result<(), String> {
        let pk = self
            .public_key
            .ok_or_else(|| RestrictedReason::NotConfigured.message().to_string())?;
        let value: serde_json::Value = serde_json::from_str(json)
            .map_err(|_| "That file is not a Zenocast activation file.".to_string())?;
        let cert = self.accept_certificate(value, &pk, now_sec, false)?;
        {
            let mut s = self.stored.write();
            s.certificate = Some(cert);
            s.last_heartbeat = None; // offline: valid until it expires
            s.last_seen = s.last_seen.max(now_sec);
        }
        self.persist()
    }

    /// Refreshes the certificate. A refusal (revoked seat) removes the activation; being
    /// offline keeps it and the grace period applies.
    pub fn heartbeat(&self, now_sec: u64) -> Result<(), String> {
        let (Some(pk), Some(transport)) = (self.public_key, self.transport.as_ref()) else {
            return Ok(());
        };
        let Some(cert) = self.certificate() else {
            return Ok(());
        };
        if self.stored.read().last_heartbeat.is_none() {
            return Ok(()); // offline activation
        }
        let body = serde_json::json!({
            "license_id": cert.license_id,
            "device_fingerprint": get_device_fingerprint(),
            "client_time": now_sec,
        });
        match transport.post("/heartbeat", body) {
            Ok(v) => {
                let fresh = self.accept_certificate(v, &pk, now_sec, true)?;
                let mut s = self.stored.write();
                s.certificate = Some(fresh);
                s.last_heartbeat = Some(now_sec);
                s.last_seen = s.last_seen.max(now_sec);
            }
            Err(TransportError::Refused(code, msg)) if code == 403 || code == 404 => {
                let mut s = self.stored.write();
                s.certificate = None;
                s.last_heartbeat = None;
                drop(s);
                let _ = self.persist();
                return Err(msg);
            }
            Err(e) => return Err(describe(e)),
        }
        self.persist()
    }

    /// Releases this machine's seat and removes the local activation.
    pub fn deactivate(&self) -> Result<(), String> {
        let cert = self.certificate();
        let mut result = Ok(());
        if let (Some(cert), Some(transport)) = (cert, self.transport.as_ref()) {
            let body = serde_json::json!({
                "license_id": cert.license_id,
                "device_fingerprint": get_device_fingerprint(),
            });
            if let Err(e) = transport.post("/deactivate", body) {
                result = Err(describe(e));
            }
        }
        {
            let mut s = self.stored.write();
            s.certificate = None;
            s.last_heartbeat = None;
        }
        self.persist()?;
        result
    }

    /// Checks a certificate from the server or a file before it is stored.
    fn accept_certificate(
        &self,
        value: serde_json::Value,
        pk: &[u8; 32],
        now_sec: u64,
        online: bool,
    ) -> Result<LicenseCertificate, String> {
        let cert: LicenseCertificate = serde_json::from_value(value)
            .map_err(|_| "The license server sent an unreadable certificate.".to_string())?;
        let last = online.then_some(now_sec);
        match LicenseState::evaluate(&cert, pk, now_sec, &get_device_fingerprint(), last) {
            LicenseState::Restricted { reason } => Err(reason.message().to_string()),
            _ => Ok(cert),
        }
    }

    fn persist(&self) -> Result<(), String> {
        let Some(path) = &self.store_path else {
            return Ok(());
        };
        let json = serde_json::to_vec_pretty(&*self.stored.read()).map_err(|e| e.to_string())?;
        write_private(path, &json).map_err(|e| format!("Could not save the activation: {e}"))
    }
}

fn describe(e: TransportError) -> String {
    match e {
        TransportError::Refused(_, msg) => msg,
        TransportError::Unreachable(_) => {
            "Could not reach the license server. Check your internet connection.".into()
        }
    }
}

/// Writes a file readable only by the current user (Unix); atomic replace.
pub fn write_private(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        std::io::Write::write_all(&mut f, data)?;
        f.sync_all()?;
    }
    std::fs::rename(tmp, path)
}

/// Seconds since the Unix epoch.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Transport backed by an in-process authority (tests and the vendor tool).
#[cfg(feature = "issuer")]
pub struct LocalAuthority(pub Arc<crate::issuer::LicenseServer>);

#[cfg(feature = "issuer")]
impl Transport for LocalAuthority {
    fn post(
        &self,
        path: &str,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, TransportError> {
        let s = |k: &str| body.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let id = || uuid::Uuid::parse_str(&s("license_id")).unwrap_or_default();
        let now = now_secs();
        let refused = |m: String| TransportError::Refused(403, m);
        match path {
            "/activate" => self
                .0
                .activate(&s("key"), &s("device_fingerprint"), now)
                .map(|c| serde_json::to_value(c).unwrap_or_default())
                .map_err(refused),
            "/heartbeat" => self
                .0
                .heartbeat(id(), &s("device_fingerprint"), now)
                .map(|c| serde_json::to_value(c).unwrap_or_default())
                .map_err(refused),
            "/deactivate" => self
                .0
                .deactivate(id(), &s("device_fingerprint"))
                .map(|_| serde_json::json!({"status": "deactivated"}))
                .map_err(|m| TransportError::Refused(404, m)),
            _ => Err(TransportError::Refused(404, "Not found".into())),
        }
    }
}
