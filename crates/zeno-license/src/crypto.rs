//! Ed25519 (RFC 8032) through the audited `ed25519-dalek` crate.

use ed25519_dalek::{Signature, VerifyingKey};

/// Verifies `signature` over `message` with `public_key`, rejecting malleable signatures
/// and weak keys (`verify_strict`).
pub fn verify(public_key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    let Ok(key) = VerifyingKey::from_bytes(public_key) else {
        return false;
    };
    key.verify_strict(message, &Signature::from_bytes(signature))
        .is_ok()
}

/// Public key compiled into the app (`ZENOCAST_LICENSE_PUBKEY`, 64 hex characters, set when
/// building a release). `None` means this build cannot validate any license.
pub fn embedded_public_key() -> Option<[u8; 32]> {
    parse_hex_key(option_env!("ZENOCAST_LICENSE_PUBKEY")?)
}

/// Parses a 32-byte key written as 64 hex characters.
pub fn parse_hex_key(hex: &str) -> Option<[u8; 32]> {
    let hex = hex.trim();
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

/// Writes bytes as lowercase hex.
pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Signing, for the vendor-side license authority only.
#[cfg(feature = "issuer")]
pub mod signing {
    use ed25519_dalek::{Signer, SigningKey};

    /// A new random signing key (32-byte seed).
    pub fn generate_seed() -> [u8; 32] {
        SigningKey::generate(&mut rand_core::OsRng).to_bytes()
    }

    /// Public key for a seed.
    pub fn public_key(seed: &[u8; 32]) -> [u8; 32] {
        SigningKey::from_bytes(seed).verifying_key().to_bytes()
    }

    /// Signs `message`.
    pub fn sign(seed: &[u8; 32], message: &[u8]) -> [u8; 64] {
        SigningKey::from_bytes(seed).sign(message).to_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 8032 section 7.1, test 2.
    #[test]
    fn rfc8032_vector() {
        let pk = parse_hex_key("3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c")
            .unwrap();
        let sig_hex = "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da\
                       085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00";
        let mut sig = [0u8; 64];
        for (i, b) in sig.iter_mut().enumerate() {
            *b = u8::from_str_radix(&sig_hex[i * 2..i * 2 + 2], 16).unwrap();
        }
        assert!(verify(&pk, &[0x72], &sig));
        assert!(!verify(&pk, &[0x73], &sig), "tampered message must fail");
        let mut bad = sig;
        bad[10] ^= 1;
        assert!(!verify(&pk, &[0x72], &bad), "tampered signature must fail");
        assert!(!verify(&pk, &[0x72], &[1u8; 64]), "junk signature must fail");
    }

    #[cfg(feature = "issuer")]
    #[test]
    fn sign_and_verify_roundtrip() {
        let seed = signing::generate_seed();
        let pk = signing::public_key(&seed);
        let sig = signing::sign(&seed, b"payload");
        assert!(verify(&pk, b"payload", &sig));
        let other = signing::public_key(&signing::generate_seed());
        assert!(!verify(&other, b"payload", &sig), "wrong key must fail");
    }
}
