use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::io::Write;
use std::path::PathBuf;

const AS_INVOKER_MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity
      version="1.2.0.0"
      processorArchitecture="*"
      name="Jhill1203.GTA6HUSTLauncher.Setup"
      type="win32"/>
  <description>GTA6HUST Launcher Per-User Setup</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
</assembly>
"#;

fn main() {
    println!("cargo:rerun-if-env-changed=GTA6HUST_PAYLOAD_EXE");
    println!("cargo:rerun-if-env-changed=GTA6HUST_VERSION");
    println!("cargo:rerun-if-changed=../assets/icon.ico");
    println!("cargo:rerun-if-changed=../LICENSE");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR must be set"));
    let version = env::var("GTA6HUST_VERSION")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());

    let generated_path = out_dir.join("payload_generated.rs");
    let gz_path = out_dir.join("payload.bin.gz");

    let payload_env = env::var("GTA6HUST_PAYLOAD_EXE")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());

    let generated_rs = if let Some(payload_str) = payload_env {
        let payload_path = PathBuf::from(&payload_str);
        if !payload_path.is_file() {
            panic!(
                "GTA6HUST_PAYLOAD_EXE points to a missing file: {}",
                payload_path.display()
            );
        }
        println!("cargo:rerun-if-changed={}", payload_path.display());

        let raw = fs::read(&payload_path).unwrap_or_else(|e| {
            panic!(
                "Failed to read GTA6HUST_PAYLOAD_EXE ({}): {e}",
                payload_path.display()
            )
        });
        if raw.is_empty() {
            panic!(
                "GTA6HUST_PAYLOAD_EXE is empty: {}",
                payload_path.display()
            );
        }

        let sha256_hex = hex::encode(Sha256::digest(&raw));
        let mut encoder = GzEncoder::new(Vec::new(), Compression::new(6));
        encoder
            .write_all(&raw)
            .expect("Failed to compress payload bytes");
        let compressed = encoder
            .finish()
            .expect("Failed to finish gzip compression");
        fs::write(&gz_path, &compressed).expect("Failed to write compressed payload");

        format!(
            "pub const APP_VERSION: &str = {version:?};\n\
             pub const PAYLOAD_EMBEDDED: bool = true;\n\
             pub const PAYLOAD_RAW_SIZE: u64 = {}u64;\n\
             pub const PAYLOAD_SHA256: &str = {sha256_hex:?};\n\
             pub const PAYLOAD_GZIP_BYTES: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/payload.bin.gz\"));\n",
            raw.len()
        )
    } else {
        format!(
            "pub const APP_VERSION: &str = {version:?};\n\
             pub const PAYLOAD_EMBEDDED: bool = false;\n\
             pub const PAYLOAD_RAW_SIZE: u64 = 0u64;\n\
             pub const PAYLOAD_SHA256: &str = \"\";\n\
             pub const PAYLOAD_GZIP_BYTES: &[u8] = &[];\n"
        )
    };

    fs::write(&generated_path, generated_rs).expect("Failed to write payload_generated.rs");

    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        if std::path::Path::new("../assets/icon.ico").exists() {
            res.set_icon("../assets/icon.ico");
        }
        res.set_manifest(AS_INVOKER_MANIFEST);
        res.set("ProductName", "GTA6HUST Launcher Setup");
        res.set(
            "FileDescription",
            "Grand Theft Auto VI — Hustler Native PC Launcher Setup & Uninstaller",
        );
        res.set("CompanyName", "Jhill1203");
        res.set("ProductVersion", &version);
        res.set("FileVersion", &version);
        res.set("OriginalFilename", "GTA6HUST-Launcher-Setup.exe");
        res.set(
            "LegalCopyright",
            "Copyright (c) 2026 James Hill (Jhill1203) — MITNC-1.0",
        );
        if let Err(err) = res.compile() {
            println!("cargo:warning=winresource compile skipped: {err}");
        }
    }
}
