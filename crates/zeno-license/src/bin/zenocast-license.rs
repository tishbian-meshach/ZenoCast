//! Vendor tool for the license authority. Build with `--features issuer`; never ship it.
//!
//! ```text
//! zenocast-license keygen <seed-file>
//!     Creates a new signing seed (keep it secret) and prints the public key to build the
//!     app with: ZENOCAST_LICENSE_PUBKEY=<hex> cargo build -p zeno-app --release
//! zenocast-license issue <seed-file> <customer> <solo|studio|team|trial> [days]
//!     Prints a license key for a customer (no `days` = no expiry).
//! zenocast-license certify <seed-file> <license-key> <device-fingerprint>
//!     Prints an offline activation file (JSON) for one machine; the customer imports it in
//!     Settings > License.
//! ```

use std::process::ExitCode;

use zeno_license::certificate::{features, Edition, LicenseKey};
use zeno_license::crypto::{signing, to_hex};
use zeno_license::{now_secs, write_private, LicenseServer};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(out) => {
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn read_seed(path: &str) -> Result<[u8; 32], String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    zeno_license::crypto::parse_hex_key(&text).ok_or("the seed file is not 64 hex characters".into())
}

fn run(args: &[String]) -> Result<String, String> {
    let arg = |i: usize| args.get(i).map(String::as_str).ok_or("missing argument (see --help)");
    match args.first().map(String::as_str) {
        Some("keygen") => {
            let path = arg(1)?;
            if std::path::Path::new(path).exists() {
                return Err(format!("{path} already exists; refusing to overwrite a key"));
            }
            let seed = signing::generate_seed();
            write_private(std::path::Path::new(path), to_hex(&seed).as_bytes())
                .map_err(|e| e.to_string())?;
            Ok(format!(
                "Seed written to {path} (keep it secret).\nZENOCAST_LICENSE_PUBKEY={}",
                to_hex(&signing::public_key(&seed))
            ))
        }
        Some("issue") => {
            let server = LicenseServer::new(read_seed(arg(1)?)?);
            let customer = arg(2)?;
            let (edition, seats, feats) = match arg(3)? {
                "solo" => (Edition::Solo, 1, features::FEATURE_1080P60 | features::FEATURE_ESPORTS | features::FEATURE_CONTROL_API | features::FEATURE_SRT),
                "studio" => (Edition::Studio, 3, features::FEATURE_UNLIMITED),
                "team" => (Edition::Team, 10, features::FEATURE_UNLIMITED),
                "trial" => (Edition::Trial, 1, features::FEATURE_1080P60 | features::FEATURE_ESPORTS | features::FEATURE_CONTROL_API),
                other => return Err(format!("unknown edition '{other}'")),
            };
            let days = args.get(4).map(|d| d.parse::<u64>()).transpose().map_err(|e| e.to_string())?;
            let key = server.issue_license(customer, edition, seats, feats, days.map(|d| d * 86400), now_secs());
            key.to_key_string()
        }
        Some("certify") => {
            let server = LicenseServer::new(read_seed(arg(1)?)?);
            let key = LicenseKey::from_key_string(arg(2)?)?;
            if !key.verify(&server.public_key()) {
                return Err("that key was not issued with this seed".into());
            }
            let cert = server.certify(&key.payload, arg(3)?.trim(), now_secs());
            serde_json::to_string_pretty(&cert).map_err(|e| e.to_string())
        }
        _ => Ok("usage: zenocast-license keygen <seed> | issue <seed> <customer> <edition> [days] | certify <seed> <key> <fingerprint>".into()),
    }
}
