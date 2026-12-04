//! # zeno-license
//!
//! License verification for Zenocast: Ed25519-signed keys and device certificates checked
//! against a public key compiled into the app, online activation / heartbeat /
//! deactivation (docs/LICENSE_API.md), offline activation files, and a machine fingerprint.
//!
//! Signing lives behind the `issuer` feature and is never part of customer builds.

pub mod base32;
pub mod certificate;
pub mod client;
pub mod crypto;
pub mod fingerprint;
#[cfg(feature = "issuer")]
pub mod issuer;

pub use base32::{decode_grouped, encode_grouped};
pub use certificate::{
    features, Edition, LicenseCertificate, LicenseKey, LicensePayload, LicenseState,
    RestrictedReason,
};
pub use client::{now_secs, write_private, HttpTransport, LicenseClient, Transport, TransportError};
pub use crypto::verify;
pub use fingerprint::get_device_fingerprint;
#[cfg(feature = "issuer")]
pub use issuer::LicenseServer;
