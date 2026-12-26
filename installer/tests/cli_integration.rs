use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn cli_help_and_version_exit_cleanly() {
    let bin = env!("CARGO_BIN_EXE_GTA6HUST-Launcher-Setup");

    let ver = Command::new(bin)
        .arg("--version")
        .output()
        .expect("run --version");
    assert!(ver.status.success(), "--version must exit 0");
    let stdout = String::from_utf8_lossy(&ver.stdout);
    assert!(stdout.contains("GTA6HUST Launcher Setup v1.2.0"));

    let help = Command::new(bin).arg("--help").output().expect("run --help");
    assert!(help.status.success(), "--help must exit 0");
    let help_out = String::from_utf8_lossy(&help.stdout);
    assert!(help_out.contains("--silent"));
    assert!(help_out.contains("--install-dir"));
    assert!(help_out.contains("--uninstall"));
}

#[cfg(windows)]
#[test]
fn silent_cli_end_to_end_install_and_uninstall_in_temp() {
    let bin = env!("CARGO_BIN_EXE_GTA6HUST-Launcher-Setup");
    let sandbox = tempfile::tempdir().expect("tempdir");
    let install_dir = sandbox.path().join("PerUserInstall");
    let desktop_dir = sandbox.path().join("Desktop");
    let start_menu_dir = sandbox.path().join("StartMenu");
    let payload_file = sandbox.path().join("fake-launcher.exe");
    let payload_bytes = b"MZ\x90\x00INTEGRATION_TEST_GTA6HUST_BINARY_v1.2.0";
    fs::write(&payload_file, payload_bytes).expect("write fake payload");

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let test_subkey = format!(
        r"Software\GTA6HUST-Installer-CliTest-{}-{nonce}",
        std::process::id()
    );

    // 1. Silent install via real compiled Setup .exe
    let install_out = Command::new(bin)
        .args([
            "--silent",
            "--install-dir",
            &install_dir.to_string_lossy(),
            "--payload",
            &payload_file.to_string_lossy(),
            "--desktop-dir",
            &desktop_dir.to_string_lossy(),
            "--start-menu-dir",
            &start_menu_dir.to_string_lossy(),
            "--registry-subkey",
            &test_subkey,
        ])
        .output()
        .expect("run silent install");

    assert!(
        install_out.status.success(),
        "silent install failed: stdout={}, stderr={}",
        String::from_utf8_lossy(&install_out.stdout),
        String::from_utf8_lossy(&install_out.stderr)
    );

    let installed_exe = install_dir.join("GTA6HUST-Launcher.exe");
    let uninstaller_exe = install_dir.join("uninstall.exe");
    let license_txt = install_dir.join("LICENSE.txt");
    let desktop_lnk = desktop_dir.join("GTA6HUST Launcher.lnk");
    let start_lnk = start_menu_dir
        .join("GTA6HUST Launcher")
        .join("GTA6HUST Launcher.lnk");

    assert_eq!(fs::read(&installed_exe).expect("read exe"), payload_bytes);
    assert!(uninstaller_exe.is_file());
    assert!(
        fs::read_to_string(&license_txt)
            .expect("read license")
            .contains("MIT + NO CLAUDE License (MITNC-1.0)")
    );
    assert!(desktop_lnk.is_file());
    assert!(start_lnk.is_file());

    // 2. Silent uninstall via real compiled Setup .exe (cleans up test HKCU key + files + shortcuts)
    let uninstall_out = Command::new(bin)
        .args([
            "--uninstall",
            "--silent",
            "--install-dir",
            &install_dir.to_string_lossy(),
            "--desktop-dir",
            &desktop_dir.to_string_lossy(),
            "--start-menu-dir",
            &start_menu_dir.to_string_lossy(),
            "--registry-subkey",
            &test_subkey,
            "--no-self-delete",
        ])
        .output()
        .expect("run silent uninstall");

    assert!(
        uninstall_out.status.success(),
        "silent uninstall failed: stdout={}, stderr={}",
        String::from_utf8_lossy(&uninstall_out.stdout),
        String::from_utf8_lossy(&uninstall_out.stderr)
    );

    assert!(!installed_exe.exists());
    assert!(!uninstaller_exe.exists());
    assert!(!license_txt.exists());
    assert!(!desktop_lnk.exists());
    assert!(!start_lnk.exists());
    assert!(!install_dir.exists());
}

#[test]
fn wix_v4_manifest_and_rtf_license_are_well_formed() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let wxs_path = manifest_dir.join("wix").join("GTA6HUST-Launcher.wxs");
    let rtf_path = manifest_dir.join("wix").join("License.rtf");

    let wxs = fs::read_to_string(&wxs_path).expect("read wxs");
    assert!(wxs.contains(r#"xmlns="http://wixtoolset.org/schemas/v4/wxs""#));
    assert!(wxs.contains(r#"xmlns:ui="http://wixtoolset.org/schemas/v4/wxs/ui""#));
    assert!(wxs.contains(r#"Scope="perUser""#));
    assert!(wxs.contains(r#"UpgradeCode="8D4E6C2A-9B31-4F87-A52C-6E1F3A9B4C72""#));
    assert!(wxs.contains(r#"<StandardDirectory Id="LocalAppDataFolder">"#));
    assert!(wxs.contains(r#"<ui:WixUI Id="WixUI_InstallDir" InstallDirectory="INSTALLFOLDER" />"#));
    assert!(wxs.contains(r#"<WixVariable Id="WixUILicenseRtf""#));
    assert!(wxs.contains(r#"ARPPRODUCTICON"#));
    assert!(wxs.contains(r#"StartMenuLauncherShortcut"#));
    assert!(wxs.contains(r#"DesktopLauncherShortcut"#));
    assert!(wxs.contains(r#"RemoveInstallFolder"#));
    assert!(wxs.contains(r#"RemoveApplicationProgramsFolder"#));
    assert!(wxs.contains(r#"KeyPath="yes""#));

    let rtf = fs::read_to_string(&rtf_path).expect("read License.rtf");
    assert!(rtf.starts_with(r"{\rtf1"));
    assert!(rtf.trim_end().ends_with('}'));
    assert!(rtf.contains("MIT + NO CLAUDE License (MITNC-1.0)"));
    assert!(rtf.contains("LicenseRef-MITNC-1.0"));
    assert!(rtf.contains("NO CLAUDE EXCLUSION"));

    // Verify balanced RTF braces
    let mut depth: i32 = 0;
    let mut escaped = false;
    for ch in rtf.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                assert!(depth >= 0, "unbalanced closing brace in License.rtf");
            }
            _ => {}
        }
    }
    assert_eq!(depth, 0, "unbalanced braces in License.rtf");
}
