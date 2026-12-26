use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::Path;

include!(concat!(env!("OUT_DIR"), "/payload_generated.rs"));

/// Full `MIT + NO CLAUDE License (MITNC-1.0)` embedded directly from the repository root `LICENSE`.
pub const LICENSE_TEXT: &str = include_str!("../../LICENSE");

/// Embedded Vista+ multi-size Vice-Noir `"VI"` icon from `../assets/icon.ico`.
pub const ICON_ICO_BYTES: &[u8] = include_bytes!("../../assets/icon.ico");

pub const APP_DISPLAY_NAME: &str = "GTA6HUST Launcher";
pub const APP_PUBLISHER: &str = "Jhill1203";
pub const APP_EXE_NAME: &str = "GTA6HUST-Launcher.exe";
pub const UNINSTALLER_EXE_NAME: &str = "uninstall.exe";
pub const LICENSE_FILE_NAME: &str = "LICENSE.txt";
pub const APP_HOMEPAGE_URL: &str = "https://github.com/Jhill1203/GTA6HUST-Launcher";

#[derive(Debug, Clone)]
pub struct ResolvedPayload {
    pub bytes: Vec<u8>,
    pub sha256: String,
    pub is_dev_stub: bool,
    pub description: String,
}

pub fn describe_available_payload(override_path: Option<&Path>) -> (String, u64) {
    if let Some(path) = override_path {
        let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        return (format!("External payload: {}", path.display()), size);
    }
    if PAYLOAD_EMBEDDED {
        return (
            format!(
                "Bundled GTA6HUST-Launcher.exe v{} ({:.2} MB, SHA-256 verified)",
                APP_VERSION,
                PAYLOAD_RAW_SIZE as f64 / (1024.0 * 1024.0)
            ),
            PAYLOAD_RAW_SIZE,
        );
    }
    let stub = dev_stub_bytes();
    (
        "Development fallback stub (set GTA6HUST_PAYLOAD_EXE or pass --payload for release build)"
            .to_owned(),
        stub.len() as u64,
    )
}

pub fn load_payload(override_path: Option<&Path>) -> Result<ResolvedPayload, String> {
    if let Some(path) = override_path {
        let bytes = fs::read(path)
            .map_err(|e| format!("Failed to read --payload file '{}': {e}", path.display()))?;
        if bytes.is_empty() {
            return Err(format!("--payload file '{}' is empty", path.display()));
        }
        let sha256 = sha256_hex(&bytes);
        return Ok(ResolvedPayload {
            bytes,
            sha256,
            is_dev_stub: false,
            description: format!("External file ({})", path.display()),
        });
    }

    if PAYLOAD_EMBEDDED {
        let mut decoder = GzDecoder::new(PAYLOAD_GZIP_BYTES);
        let mut raw = Vec::with_capacity(PAYLOAD_RAW_SIZE as usize);
        decoder
            .read_to_end(&mut raw)
            .map_err(|e| format!("Failed to decompress bundled launcher payload: {e}"))?;
        if raw.len() as u64 != PAYLOAD_RAW_SIZE {
            return Err(format!(
                "Embedded payload size mismatch: expected {} bytes, got {} bytes",
                PAYLOAD_RAW_SIZE,
                raw.len()
            ));
        }
        let actual_sha = sha256_hex(&raw);
        if actual_sha != PAYLOAD_SHA256 {
            return Err(format!(
                "Embedded payload SHA-256 verification failed: expected {PAYLOAD_SHA256}, got {actual_sha}"
            ));
        }
        return Ok(ResolvedPayload {
            bytes: raw,
            sha256: actual_sha,
            is_dev_stub: false,
            description: format!("Bundled GTA6HUST-Launcher.exe v{APP_VERSION}"),
        });
    }

    let bytes = dev_stub_bytes();
    let sha256 = sha256_hex(&bytes);
    Ok(ResolvedPayload {
        bytes,
        sha256,
        is_dev_stub: true,
        description: "Development stub payload (no release binary bundled)".to_owned(),
    })
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn dev_stub_bytes() -> Vec<u8> {
    format!(
        "GTA6HUST-LAUNCHER-DEV-STUB\nVersion={APP_VERSION}\nLicense=LicenseRef-MITNC-1.0\n\
         Rebuild with GTA6HUST_PAYLOAD_EXE set to target\\release\\GTA6HUST-Launcher.exe for production Setup.\n"
    )
    .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_license_is_mitnc_1_0() {
        assert!(LICENSE_TEXT.contains("MIT + NO CLAUDE License (MITNC-1.0)"));
        assert!(LICENSE_TEXT.contains("LicenseRef-MITNC-1.0"));
        assert!(LICENSE_TEXT.contains("NO CLAUDE EXCLUSION"));
    }

    #[test]
    fn embedded_icon_is_valid_ico_header() {
        assert!(ICON_ICO_BYTES.len() > 22);
        assert_eq!(&ICON_ICO_BYTES[0..4], &[0, 0, 1, 0]);
    }

    #[test]
    fn external_payload_loads_and_hashes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let p = dir.path().join("fake-launcher.exe");
        fs::write(&p, b"MZ\x90\x00FAKE_PE_TEST_PAYLOAD").expect("write");

        let resolved = load_payload(Some(&p)).expect("load payload");
        assert!(!resolved.is_dev_stub);
        assert_eq!(resolved.bytes, b"MZ\x90\x00FAKE_PE_TEST_PAYLOAD");
        assert_eq!(resolved.sha256.len(), 64);
    }
}
