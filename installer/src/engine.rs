use crate::payload::{
    self, APP_DISPLAY_NAME, APP_EXE_NAME, APP_VERSION, LICENSE_FILE_NAME, LICENSE_TEXT,
    UNINSTALLER_EXE_NAME,
};
use crate::registry::{self, DEFAULT_UNINSTALL_SUBKEY, UninstallRegistration};
use crate::shortcuts::{self, ShortcutSpec};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const INSTALL_MANIFEST_NAME: &str = ".gta6hust-install.json";
pub const START_MENU_FOLDER_NAME: &str = "GTA6HUST Launcher";
pub const DESKTOP_SHORTCUT_NAME: &str = "GTA6HUST Launcher.lnk";
pub const START_MENU_SHORTCUT_NAME: &str = "GTA6HUST Launcher.lnk";
pub const UNINSTALL_SHORTCUT_NAME: &str = "Uninstall GTA6HUST Launcher.lnk";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallManifest {
    pub app_name: String,
    pub version: String,
    pub install_dir: String,
    pub launcher_sha256: String,
    pub installed_files: Vec<String>,
    pub shortcuts: Vec<String>,
    pub start_menu_folder: Option<String>,
    pub registry_subkey: Option<String>,
    pub dev_stub: bool,
}

#[derive(Debug, Clone)]
pub struct InstallRequest {
    pub install_dir: PathBuf,
    pub payload_path: Option<PathBuf>,
    pub create_desktop_shortcut: bool,
    pub create_start_menu_shortcut: bool,
    pub desktop_dir_override: Option<PathBuf>,
    pub start_menu_dir_override: Option<PathBuf>,
    pub registry_subkey_override: Option<String>,
    pub skip_registry: bool,
}

#[derive(Debug, Clone)]
pub struct InstallProgress {
    pub fraction: f32,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct InstallReport {
    pub install_dir: PathBuf,
    pub launcher_exe: PathBuf,
    pub uninstaller_exe: PathBuf,
    pub license_file: PathBuf,
    pub manifest_file: PathBuf,
    pub shortcuts_created: Vec<PathBuf>,
    pub registry_subkey_written: Option<String>,
    pub launcher_sha256: String,
    pub total_bytes: u64,
    pub is_dev_stub: bool,
}

#[derive(Debug, Clone)]
pub struct UninstallRequest {
    pub install_dir: Option<PathBuf>,
    pub desktop_dir_override: Option<PathBuf>,
    pub start_menu_dir_override: Option<PathBuf>,
    pub registry_subkey_override: Option<String>,
    pub skip_registry: bool,
    pub no_self_delete: bool,
}

#[derive(Debug, Clone)]
pub struct UninstallReport {
    pub install_dir: PathBuf,
    pub files_removed: Vec<PathBuf>,
    pub shortcuts_removed: Vec<PathBuf>,
    pub registry_removed: bool,
    pub install_dir_removed: bool,
    pub self_delete_scheduled: bool,
}

pub fn validate_install_dir(path: &Path) -> Result<PathBuf, String> {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Installation folder cannot be empty.".to_owned());
    }
    let normalized = PathBuf::from(trimmed);
    if normalized.exists() && !normalized.is_dir() {
        return Err(format!(
            "Selected path '{}' is an existing file, not a folder.",
            normalized.display()
        ));
    }
    Ok(normalized)
}

pub fn detect_existing_install_dir(registry_subkey: Option<&str>) -> Option<PathBuf> {
    let subkey = registry_subkey.unwrap_or(DEFAULT_UNINSTALL_SUBKEY);
    let entry = registry::read_uninstall_entry(subkey).ok().flatten()?;
    let trimmed = entry.install_location.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

pub fn write_file_atomic(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = dest
        .parent()
        .ok_or_else(|| format!("Invalid destination path '{}'", dest.display()))?;
    fs::create_dir_all(parent)
        .map_err(|e| format!("Failed to create directory '{}': {e}", parent.display()))?;

    let tmp_name = format!(
        ".{}.install.tmp",
        dest.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("payload")
    );
    let tmp_path = parent.join(tmp_name);
    fs::write(&tmp_path, bytes)
        .map_err(|e| format!("Failed to write temporary file '{}': {e}", tmp_path.display()))?;

    if let Err(err) = fs::rename(&tmp_path, dest) {
        // Retry once after removing existing destination on older filesystems
        let _ = fs::remove_file(dest);
        if let Err(err2) = fs::rename(&tmp_path, dest) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "Failed to move '{}' into place at '{}': {err} / {err2}",
                tmp_path.display(),
                dest.display()
            ));
        }
    }
    Ok(())
}

pub fn perform_install<F>(req: &InstallRequest, mut on_progress: F) -> Result<InstallReport, String>
where
    F: FnMut(InstallProgress),
{
    let install_dir = validate_install_dir(&req.install_dir)?;

    on_progress(InstallProgress {
        fraction: 0.10,
        message: format!("Creating destination folder {}...", install_dir.display()),
    });
    fs::create_dir_all(&install_dir).map_err(|e| {
        format!(
            "Failed to create installation directory '{}': {e}",
            install_dir.display()
        )
    })?;

    on_progress(InstallProgress {
        fraction: 0.28,
        message: "Extracting & verifying GTA6HUST-Launcher.exe...".to_owned(),
    });
    let resolved = payload::load_payload(req.payload_path.as_deref())?;
    on_progress(InstallProgress {
        fraction: 0.34,
        message: format!("Payload verified: {}", resolved.description),
    });
    let launcher_exe = install_dir.join(APP_EXE_NAME);
    write_file_atomic(&launcher_exe, &resolved.bytes)?;

    on_progress(InstallProgress {
        fraction: 0.45,
        message: "Writing MITNC-1.0 LICENSE.txt...".to_owned(),
    });
    let license_file = install_dir.join(LICENSE_FILE_NAME);
    write_file_atomic(&license_file, LICENSE_TEXT.as_bytes())?;

    on_progress(InstallProgress {
        fraction: 0.60,
        message: "Installing uninstaller (uninstall.exe)...".to_owned(),
    });
    let uninstaller_exe = install_dir.join(UNINSTALLER_EXE_NAME);
    let current_exe = std::env::current_exe()
        .map_err(|e| format!("Failed to determine running installer path: {e}"))?;
    let same_exe = paths_refer_to_same_file(&current_exe, &uninstaller_exe);
    if !same_exe {
        let exe_bytes = fs::read(&current_exe).map_err(|e| {
            format!(
                "Failed to read running setup executable '{}': {e}",
                current_exe.display()
            )
        })?;
        write_file_atomic(&uninstaller_exe, &exe_bytes)?;
    }

    let mut installed_files = vec![
        APP_EXE_NAME.to_owned(),
        LICENSE_FILE_NAME.to_owned(),
        UNINSTALLER_EXE_NAME.to_owned(),
    ];

    let mut shortcuts_created: Vec<PathBuf> = Vec::new();
    let mut start_menu_folder_recorded: Option<String> = None;

    on_progress(InstallProgress {
        fraction: 0.75,
        message: "Creating Windows shortcuts...".to_owned(),
    });
    if req.create_desktop_shortcut {
        let desktop_dir = req
            .desktop_dir_override
            .clone()
            .unwrap_or_else(shortcuts::default_desktop_dir);
        let desktop_lnk = desktop_dir.join(DESKTOP_SHORTCUT_NAME);
        shortcuts::create_shortcut(&ShortcutSpec {
            lnk_path: desktop_lnk.clone(),
            target_path: launcher_exe.clone(),
            working_dir: install_dir.clone(),
            arguments: String::new(),
            description: "GTA6HUST Native PC Launcher, Config Studio & Mod Manager".to_owned(),
            icon_path: Some(launcher_exe.clone()),
            icon_index: 0,
        })?;
        shortcuts_created.push(desktop_lnk);
    }

    if req.create_start_menu_shortcut {
        let start_programs = req
            .start_menu_dir_override
            .clone()
            .unwrap_or_else(shortcuts::default_start_menu_programs_dir);
        let sm_folder = start_programs.join(START_MENU_FOLDER_NAME);
        let launch_lnk = sm_folder.join(START_MENU_SHORTCUT_NAME);
        let uninstall_lnk = sm_folder.join(UNINSTALL_SHORTCUT_NAME);

        shortcuts::create_shortcut(&ShortcutSpec {
            lnk_path: launch_lnk.clone(),
            target_path: launcher_exe.clone(),
            working_dir: install_dir.clone(),
            arguments: String::new(),
            description: "GTA6HUST Native PC Launcher, Config Studio & Mod Manager".to_owned(),
            icon_path: Some(launcher_exe.clone()),
            icon_index: 0,
        })?;
        shortcuts_created.push(launch_lnk);

        shortcuts::create_shortcut(&ShortcutSpec {
            lnk_path: uninstall_lnk.clone(),
            target_path: uninstaller_exe.clone(),
            working_dir: install_dir.clone(),
            arguments: "--uninstall".to_owned(),
            description: "Uninstall GTA6HUST Launcher".to_owned(),
            icon_path: Some(uninstaller_exe.clone()),
            icon_index: 0,
        })?;
        shortcuts_created.push(uninstall_lnk);
        start_menu_folder_recorded = Some(sm_folder.to_string_lossy().to_string());
    }

    let total_bytes = [launcher_exe.as_path(), license_file.as_path(), uninstaller_exe.as_path()]
        .iter()
        .filter_map(|p| fs::metadata(p).ok().map(|m| m.len()))
        .sum::<u64>();
    let estimated_size_kb = ((total_bytes + 1023) / 1024).clamp(1, u32::MAX as u64) as u32;

    let mut registry_subkey_written: Option<String> = None;
    if !req.skip_registry {
        let subkey = req
            .registry_subkey_override
            .as_deref()
            .unwrap_or(DEFAULT_UNINSTALL_SUBKEY);
        on_progress(InstallProgress {
            fraction: 0.88,
            message: "Registering in Windows Settings -> Apps (HKCU)...".to_owned(),
        });
        let reg = UninstallRegistration::build_for_install(
            &install_dir,
            APP_VERSION,
            estimated_size_kb,
        );
        registry::write_uninstall_entry(subkey, &reg)?;
        registry_subkey_written = Some(subkey.to_owned());
    }

    on_progress(InstallProgress {
        fraction: 0.95,
        message: "Writing installation manifest...".to_owned(),
    });
    let manifest_file = install_dir.join(INSTALL_MANIFEST_NAME);
    installed_files.sort();
    installed_files.dedup();
    let manifest = InstallManifest {
        app_name: APP_DISPLAY_NAME.to_owned(),
        version: APP_VERSION.to_owned(),
        install_dir: install_dir.to_string_lossy().to_string(),
        launcher_sha256: resolved.sha256.clone(),
        installed_files,
        shortcuts: shortcuts_created
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect(),
        start_menu_folder: start_menu_folder_recorded,
        registry_subkey: registry_subkey_written.clone(),
        dev_stub: resolved.is_dev_stub,
    };
    let manifest_json = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| format!("Failed to serialize install manifest: {e}"))?;
    write_file_atomic(&manifest_file, &manifest_json)?;

    on_progress(InstallProgress {
        fraction: 1.0,
        message: "Installation complete!".to_owned(),
    });

    Ok(InstallReport {
        install_dir,
        launcher_exe,
        uninstaller_exe,
        license_file,
        manifest_file,
        shortcuts_created,
        registry_subkey_written,
        launcher_sha256: resolved.sha256,
        total_bytes,
        is_dev_stub: resolved.is_dev_stub,
    })
}

pub fn resolve_uninstall_dir(req: &UninstallRequest) -> PathBuf {
    if let Some(dir) = &req.install_dir {
        return dir.clone();
    }
    if !req.skip_registry {
        if let Some(from_reg) =
            detect_existing_install_dir(req.registry_subkey_override.as_deref())
        {
            return from_reg;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if crate::cli::invoked_as_uninstaller(Some(&exe)) {
            if let Some(parent) = exe.parent() {
                return parent.to_path_buf();
            }
        }
    }
    shortcuts::default_install_dir()
}

pub fn perform_uninstall<F>(
    req: &UninstallRequest,
    mut on_progress: F,
) -> Result<UninstallReport, String>
where
    F: FnMut(InstallProgress),
{
    let install_dir = resolve_uninstall_dir(req);
    let manifest_path = install_dir.join(INSTALL_MANIFEST_NAME);
    let manifest: Option<InstallManifest> = fs::read(&manifest_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());

    on_progress(InstallProgress {
        fraction: 0.20,
        message: "Removing Windows shortcuts...".to_owned(),
    });
    let mut shortcuts_removed: Vec<PathBuf> = Vec::new();
    if let Some(m) = &manifest {
        for s in &m.shortcuts {
            let p = PathBuf::from(s);
            if p.is_file() && fs::remove_file(&p).is_ok() {
                shortcuts_removed.push(p);
            }
        }
        if let Some(sm_folder) = &m.start_menu_folder {
            let _ = fs::remove_dir(Path::new(sm_folder));
        }
    } else {
        // Fallback cleanup when manifest is missing: remove only known shortcuts
        let desktop_dir = req
            .desktop_dir_override
            .clone()
            .unwrap_or_else(shortcuts::default_desktop_dir);
        let sm_dir = req
            .start_menu_dir_override
            .clone()
            .unwrap_or_else(shortcuts::default_start_menu_programs_dir)
            .join(START_MENU_FOLDER_NAME);

        for candidate in [
            desktop_dir.join(DESKTOP_SHORTCUT_NAME),
            sm_dir.join(START_MENU_SHORTCUT_NAME),
            sm_dir.join(UNINSTALL_SHORTCUT_NAME),
        ] {
            if candidate.is_file() && fs::remove_file(&candidate).is_ok() {
                shortcuts_removed.push(candidate);
            }
        }
        let _ = fs::remove_dir(&sm_dir);
    }

    on_progress(InstallProgress {
        fraction: 0.45,
        message: "Removing Windows Apps registration (HKCU)...".to_owned(),
    });
    let mut registry_removed = false;
    if !req.skip_registry {
        let subkey = req
            .registry_subkey_override
            .as_deref()
            .or_else(|| manifest.as_ref().and_then(|m| m.registry_subkey.as_deref()))
            .unwrap_or(DEFAULT_UNINSTALL_SUBKEY);
        registry_removed = registry::remove_uninstall_entry(subkey)?;
    }

    on_progress(InstallProgress {
        fraction: 0.72,
        message: "Removing GTA6HUST Launcher files (preserving user game/config data)..."
            .to_owned(),
    });
    let files_to_remove: Vec<String> = manifest
        .as_ref()
        .map(|m| m.installed_files.clone())
        .unwrap_or_else(|| {
            vec![
                APP_EXE_NAME.to_owned(),
                LICENSE_FILE_NAME.to_owned(),
                UNINSTALLER_EXE_NAME.to_owned(),
            ]
        });

    let current_exe = std::env::current_exe().ok();
    let mut files_removed: Vec<PathBuf> = Vec::new();
    let mut self_delete_target: Option<PathBuf> = None;

    for rel_name in files_to_remove {
        // Defense-in-depth: never allow path traversal out of install_dir from manifest
        let rel_path = Path::new(&rel_name);
        if rel_path.is_absolute()
            || rel_path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            continue;
        }
        let full = install_dir.join(rel_path);
        if !full.exists() {
            continue;
        }
        let is_running_exe = current_exe
            .as_ref()
            .map(|cur| paths_refer_to_same_file(cur, &full))
            .unwrap_or(false);
        if is_running_exe {
            self_delete_target = Some(full);
            continue;
        }
        if fs::remove_file(&full).is_ok() {
            files_removed.push(full);
        }
    }

    if manifest_path.is_file() && fs::remove_file(&manifest_path).is_ok() {
        files_removed.push(manifest_path);
    }

    on_progress(InstallProgress {
        fraction: 0.90,
        message: "Cleaning up empty install directory...".to_owned(),
    });

    let mut self_delete_scheduled = false;
    if let Some(target_exe) = self_delete_target {
        if !req.no_self_delete {
            self_delete_scheduled = schedule_self_delete(&target_exe, &install_dir);
        }
    }

    // ONLY remove install_dir if completely empty (NEVER remove_dir_all — protects H:\GTA6HUST!)
    let install_dir_removed = fs::remove_dir(&install_dir).is_ok();

    on_progress(InstallProgress {
        fraction: 1.0,
        message: "Uninstall complete.".to_owned(),
    });

    Ok(UninstallReport {
        install_dir,
        files_removed,
        shortcuts_removed,
        registry_removed,
        install_dir_removed,
        self_delete_scheduled,
    })
}

pub fn launch_installed_launcher(install_dir: &Path) -> Result<(), String> {
    let exe = install_dir.join(APP_EXE_NAME);
    if !exe.is_file() {
        return Err(format!(
            "Cannot launch '{}': file does not exist.",
            exe.display()
        ));
    }
    Command::new(&exe)
        .current_dir(install_dir)
        .spawn()
        .map_err(|e| format!("Failed to launch '{}': {e}", exe.display()))?;
    Ok(())
}

fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy()),
    }
}

#[cfg(windows)]
fn schedule_self_delete(exe_path: &Path, install_dir: &Path) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let exe_str = exe_path.to_string_lossy().replace('"', "");
    let dir_str = install_dir.to_string_lossy().replace('"', "");
    // `rmdir` without `/S` removes the folder ONLY if empty — never touches user files!
    let script = format!(
        "ping 127.0.0.1 -n 2 > nul & del /F /Q \"{exe_str}\" & rmdir \"{dir_str}\" 2>nul"
    );
    Command::new("cmd.exe")
        .args(["/C", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .is_ok()
}

#[cfg(not(windows))]
fn schedule_self_delete(_exe_path: &Path, _install_dir: &Path) -> bool {
    false
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct RegKeyCleanup(String);
    impl Drop for RegKeyCleanup {
        fn drop(&mut self) {
            let _ = registry::remove_uninstall_entry(&self.0);
        }
    }

    #[test]
    fn full_isolated_install_shortcuts_registry_and_clean_uninstall() {
        let sandbox = tempfile::tempdir().expect("sandbox tempdir");
        let install_dir = sandbox.path().join("AppInstall");
        let desktop_dir = sandbox.path().join("Desktop");
        let start_menu_dir = sandbox.path().join("StartMenuPrograms");
        let payload_file = sandbox.path().join("payload.exe");
        let payload_bytes = b"MZ\x90\x00SYNTHETIC_GTA6HUST_LAUNCHER_BINARY_FOR_TEST";
        fs::write(&payload_file, payload_bytes).expect("write payload");

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let test_subkey = format!(
            r"Software\GTA6HUST-Installer-EngineTest-{}-{nonce}",
            std::process::id()
        );
        let _reg_guard = RegKeyCleanup(test_subkey.clone());

        let req = InstallRequest {
            install_dir: install_dir.clone(),
            payload_path: Some(payload_file),
            create_desktop_shortcut: true,
            create_start_menu_shortcut: true,
            desktop_dir_override: Some(desktop_dir.clone()),
            start_menu_dir_override: Some(start_menu_dir.clone()),
            registry_subkey_override: Some(test_subkey.clone()),
            skip_registry: false,
        };

        let mut progress_steps = Vec::new();
        let report = perform_install(&req, |p| progress_steps.push(p)).expect("install succeeds");

        assert!(!progress_steps.is_empty());
        assert_eq!(progress_steps.last().unwrap().fraction, 1.0);
        assert!(!report.is_dev_stub);
        assert_eq!(
            fs::read(&report.launcher_exe).expect("read installed exe"),
            payload_bytes
        );
        assert!(report.uninstaller_exe.is_file());
        assert!(
            fs::read_to_string(&report.license_file)
                .expect("read license")
                .contains("MITNC-1.0")
        );
        assert!(report.manifest_file.is_file());
        assert_eq!(report.shortcuts_created.len(), 3);

        // Verify real Win32 COM .lnk targets
        let desktop_lnk = desktop_dir.join(DESKTOP_SHORTCUT_NAME);
        let sm_lnk = start_menu_dir
            .join(START_MENU_FOLDER_NAME)
            .join(START_MENU_SHORTCUT_NAME);
        let uninst_lnk = start_menu_dir
            .join(START_MENU_FOLDER_NAME)
            .join(UNINSTALL_SHORTCUT_NAME);
        assert!(desktop_lnk.is_file());
        assert!(sm_lnk.is_file());
        assert!(uninst_lnk.is_file());

        let desktop_info = shortcuts::read_shortcut(&desktop_lnk).expect("read desktop lnk");
        let actual_target = fs::canonicalize(Path::new(&desktop_info.target_path))
            .unwrap_or_else(|_| PathBuf::from(&desktop_info.target_path));
        let expected_target = fs::canonicalize(&report.launcher_exe)
            .unwrap_or_else(|_| report.launcher_exe.clone());
        assert!(
            actual_target
                .to_string_lossy()
                .eq_ignore_ascii_case(&expected_target.to_string_lossy()),
            "expected desktop shortcut target '{}', got '{}'",
            expected_target.display(),
            actual_target.display()
        );

        let uninst_info = shortcuts::read_shortcut(&uninst_lnk).expect("read uninstall lnk");
        assert_eq!(uninst_info.arguments, "--uninstall");

        // Verify isolated HKCU registry ARP entry
        let arp = registry::read_uninstall_entry(&test_subkey)
            .expect("read arp")
            .expect("arp must exist");
        assert_eq!(arp.display_name, "GTA6HUST Launcher");
        assert_eq!(arp.display_version, APP_VERSION);
        assert_eq!(arp.publisher, "Jhill1203");
        assert!(arp.uninstall_string.contains("--uninstall"));

        // Now uninstall and verify 100% clean removal
        let ureq = UninstallRequest {
            install_dir: Some(install_dir.clone()),
            desktop_dir_override: Some(desktop_dir.clone()),
            start_menu_dir_override: Some(start_menu_dir.clone()),
            registry_subkey_override: Some(test_subkey.clone()),
            skip_registry: false,
            no_self_delete: true,
        };
        let ureport = perform_uninstall(&ureq, |_| {}).expect("uninstall succeeds");
        assert!(ureport.registry_removed);
        assert!(ureport.install_dir_removed);
        assert_eq!(ureport.shortcuts_removed.len(), 3);
        assert!(!install_dir.exists());
        assert!(!desktop_lnk.exists());
        assert!(!start_menu_dir.join(START_MENU_FOLDER_NAME).exists());
        assert!(
            registry::read_uninstall_entry(&test_subkey)
                .expect("read after uninstall")
                .is_none()
        );
    }

    #[test]
    fn uninstall_from_game_port_folder_preserves_user_game_and_config_files() {
        let sandbox = tempfile::tempdir().expect("sandbox tempdir");
        let port_dir = sandbox.path().join("GTA6HUST");
        fs::create_dir_all(port_dir.join("data")).expect("create data");
        fs::create_dir_all(port_dir.join(".launcher")).expect("create .launcher");
        fs::write(port_dir.join("PLAY.cmd"), b"@echo off\r\n").expect("write PLAY.cmd");
        fs::write(port_dir.join("data").join("settings.ini"), b"[picture]\n").expect("settings");
        fs::write(port_dir.join(".launcher").join("prefs.json"), b"{}").expect("prefs");

        let desktop_dir = sandbox.path().join("Desktop");
        let req = InstallRequest {
            install_dir: port_dir.clone(),
            payload_path: None, // dev stub
            create_desktop_shortcut: true,
            create_start_menu_shortcut: false,
            desktop_dir_override: Some(desktop_dir.clone()),
            start_menu_dir_override: None,
            registry_subkey_override: None,
            skip_registry: true,
        };

        let report = perform_install(&req, |_| {}).expect("install into port dir");
        assert!(report.is_dev_stub);
        assert!(port_dir.join(APP_EXE_NAME).is_file());

        let ureq = UninstallRequest {
            install_dir: Some(port_dir.clone()),
            desktop_dir_override: Some(desktop_dir.clone()),
            start_menu_dir_override: None,
            registry_subkey_override: None,
            skip_registry: true,
            no_self_delete: true,
        };
        let ureport = perform_uninstall(&ureq, |_| {}).expect("uninstall from port dir");

        // Installer files & shortcuts MUST be gone
        assert!(!port_dir.join(APP_EXE_NAME).exists());
        assert!(!port_dir.join(UNINSTALLER_EXE_NAME).exists());
        assert!(!port_dir.join(INSTALL_MANIFEST_NAME).exists());
        assert!(!desktop_dir.join(DESKTOP_SHORTCUT_NAME).exists());

        // User's port directory and files MUST be 100% untouched!
        assert!(!ureport.install_dir_removed);
        assert!(port_dir.join("PLAY.cmd").is_file());
        assert!(port_dir.join("data").join("settings.ini").is_file());
        assert!(port_dir.join(".launcher").join("prefs.json").is_file());
    }

    #[test]
    fn upgrade_in_place_replaces_binary_atomically_and_updates_manifest() {
        let sandbox = tempfile::tempdir().expect("sandbox tempdir");
        let install_dir = sandbox.path().join("UpgradeTarget");
        let payload_v1 = sandbox.path().join("v1.exe");
        let payload_v2 = sandbox.path().join("v2.exe");
        fs::write(&payload_v1, b"MZ\x90\x00VERSION_ONE_BINARY").expect("write v1");
        fs::write(&payload_v2, b"MZ\x90\x00VERSION_TWO_UPGRADED_BINARY").expect("write v2");

        let req_v1 = InstallRequest {
            install_dir: install_dir.clone(),
            payload_path: Some(payload_v1),
            create_desktop_shortcut: false,
            create_start_menu_shortcut: false,
            desktop_dir_override: None,
            start_menu_dir_override: None,
            registry_subkey_override: None,
            skip_registry: true,
        };
        let r1 = perform_install(&req_v1, |_| {}).expect("v1 install");

        let req_v2 = InstallRequest {
            install_dir: install_dir.clone(),
            payload_path: Some(payload_v2),
            create_desktop_shortcut: false,
            create_start_menu_shortcut: false,
            desktop_dir_override: None,
            start_menu_dir_override: None,
            registry_subkey_override: None,
            skip_registry: true,
        };
        let r2 = perform_install(&req_v2, |_| {}).expect("v2 upgrade");

        assert_ne!(r1.launcher_sha256, r2.launcher_sha256);
        assert_eq!(
            fs::read(&r2.launcher_exe).expect("read upgraded exe"),
            b"MZ\x90\x00VERSION_TWO_UPGRADED_BINARY"
        );
        let manifest: InstallManifest =
            serde_json::from_slice(&fs::read(&r2.manifest_file).expect("read manifest"))
                .expect("parse manifest");
        assert_eq!(manifest.launcher_sha256, r2.launcher_sha256);
    }
}
