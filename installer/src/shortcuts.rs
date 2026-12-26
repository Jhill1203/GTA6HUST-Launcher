use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct ShortcutSpec {
    pub lnk_path: PathBuf,
    pub target_path: PathBuf,
    pub working_dir: PathBuf,
    pub arguments: String,
    pub description: String,
    pub icon_path: Option<PathBuf>,
    pub icon_index: i32,
}

#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutInfo {
    pub target_path: String,
    pub working_dir: String,
    pub arguments: String,
    pub description: String,
}

#[cfg(windows)]
mod win {
    use super::ShortcutSpec;
    #[cfg(test)]
    use super::ShortcutInfo;
    use std::fs;
    #[cfg(test)]
    use std::path::Path;
    use std::path::PathBuf;
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    #[cfg(test)]
    use windows::Win32::System::Com::STGM_READ;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize, IPersistFile,
    };
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT,
        SHGetKnownFolderPath, ShellLink,
    };
    use windows_core::{GUID, HSTRING, Interface};

    struct ComGuard {
        should_uninit: bool,
    }

    impl ComGuard {
        fn init() -> Result<Self, String> {
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            if hr == S_OK || hr == S_FALSE {
                Ok(Self {
                    should_uninit: true,
                })
            } else if hr == RPC_E_CHANGED_MODE {
                // Thread is already COM-initialized with a different concurrency model (e.g. MTA).
                // COM calls remain valid; do NOT call CoUninitialize.
                Ok(Self {
                    should_uninit: false,
                })
            } else {
                Err(format!(
                    "CoInitializeEx failed with HRESULT 0x{:08X}",
                    hr.0 as u32
                ))
            }
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    fn known_folder(id: &GUID) -> Option<PathBuf> {
        unsafe {
            let pwstr = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
            let result = pwstr.to_string().ok().map(PathBuf::from);
            CoTaskMemFree(Some(pwstr.0.cast()));
            result
        }
    }

    pub fn default_local_app_data() -> PathBuf {
        known_folder(&FOLDERID_LocalAppData)
            .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public\AppData\Local"))
    }

    pub fn default_desktop_dir() -> PathBuf {
        known_folder(&FOLDERID_Desktop)
            .or_else(|| {
                std::env::var_os("USERPROFILE").map(|u| PathBuf::from(u).join("Desktop"))
            })
            .unwrap_or_else(|| default_local_app_data().join("Desktop"))
    }

    pub fn default_start_menu_programs_dir() -> PathBuf {
        known_folder(&FOLDERID_Programs)
            .or_else(|| {
                std::env::var_os("APPDATA").map(|a| {
                    PathBuf::from(a)
                        .join("Microsoft")
                        .join("Windows")
                        .join("Start Menu")
                        .join("Programs")
                })
            })
            .unwrap_or_else(|| default_local_app_data().join("Programs"))
    }

    pub fn create_shortcut(spec: &ShortcutSpec) -> Result<(), String> {
        if let Some(parent) = spec.lnk_path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "Failed to create shortcut parent directory '{}': {e}",
                    parent.display()
                )
            })?;
        }

        let _com = ComGuard::init()?;

        unsafe {
            let shell_link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("CoCreateInstance(ShellLink) failed: {e}"))?;

            let target = HSTRING::from(spec.target_path.as_os_str());
            shell_link
                .SetPath(&target)
                .map_err(|e| format!("IShellLinkW::SetPath failed: {e}"))?;

            let working = HSTRING::from(spec.working_dir.as_os_str());
            shell_link
                .SetWorkingDirectory(&working)
                .map_err(|e| format!("IShellLinkW::SetWorkingDirectory failed: {e}"))?;

            if !spec.arguments.is_empty() {
                let args = HSTRING::from(&spec.arguments);
                shell_link
                    .SetArguments(&args)
                    .map_err(|e| format!("IShellLinkW::SetArguments failed: {e}"))?;
            }

            if !spec.description.is_empty() {
                let desc = HSTRING::from(&spec.description);
                shell_link
                    .SetDescription(&desc)
                    .map_err(|e| format!("IShellLinkW::SetDescription failed: {e}"))?;
            }

            if let Some(icon_path) = &spec.icon_path {
                let icon = HSTRING::from(icon_path.as_os_str());
                shell_link
                    .SetIconLocation(&icon, spec.icon_index)
                    .map_err(|e| format!("IShellLinkW::SetIconLocation failed: {e}"))?;
            }

            let persist: IPersistFile = shell_link
                .cast()
                .map_err(|e| format!("QueryInterface(IPersistFile) failed: {e}"))?;

            let lnk = HSTRING::from(spec.lnk_path.as_os_str());
            persist.Save(&lnk, true).map_err(|e| {
                format!(
                    "IPersistFile::Save('{}') failed: {e}",
                    spec.lnk_path.display()
                )
            })?;
        }

        Ok(())
    }

    #[cfg(test)]
    pub fn read_shortcut(lnk_path: &Path) -> Result<ShortcutInfo, String> {
        let _com = ComGuard::init()?;

        unsafe {
            let shell_link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("CoCreateInstance(ShellLink) failed: {e}"))?;
            let persist: IPersistFile = shell_link
                .cast()
                .map_err(|e| format!("QueryInterface(IPersistFile) failed: {e}"))?;

            let lnk = HSTRING::from(lnk_path.as_os_str());
            persist.Load(&lnk, STGM_READ).map_err(|e| {
                format!("IPersistFile::Load('{}') failed: {e}", lnk_path.display())
            })?;

            let mut target_buf = [0u16; 1024];
            shell_link
                .GetPath(&mut target_buf, std::ptr::null_mut(), 0)
                .map_err(|e| format!("IShellLinkW::GetPath failed: {e}"))?;

            let mut wd_buf = [0u16; 1024];
            shell_link
                .GetWorkingDirectory(&mut wd_buf)
                .map_err(|e| format!("IShellLinkW::GetWorkingDirectory failed: {e}"))?;

            let mut args_buf = [0u16; 1024];
            shell_link
                .GetArguments(&mut args_buf)
                .map_err(|e| format!("IShellLinkW::GetArguments failed: {e}"))?;

            let mut desc_buf = [0u16; 1024];
            shell_link
                .GetDescription(&mut desc_buf)
                .map_err(|e| format!("IShellLinkW::GetDescription failed: {e}"))?;

            Ok(ShortcutInfo {
                target_path: wide_buf_to_string(&target_buf),
                working_dir: wide_buf_to_string(&wd_buf),
                arguments: wide_buf_to_string(&args_buf),
                description: wide_buf_to_string(&desc_buf),
            })
        }
    }

    #[cfg(test)]
    fn wide_buf_to_string(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }
}

#[cfg(windows)]
pub use win::{
    create_shortcut, default_desktop_dir, default_local_app_data, default_start_menu_programs_dir,
};
#[cfg(all(windows, test))]
pub use win::read_shortcut;

#[cfg(not(windows))]
pub fn default_local_app_data() -> PathBuf {
    PathBuf::from("/tmp/gta6hust-local")
}

#[cfg(not(windows))]
pub fn default_desktop_dir() -> PathBuf {
    PathBuf::from("/tmp/gta6hust-desktop")
}

#[cfg(not(windows))]
pub fn default_start_menu_programs_dir() -> PathBuf {
    PathBuf::from("/tmp/gta6hust-startmenu")
}

#[cfg(not(windows))]
pub fn create_shortcut(_spec: &ShortcutSpec) -> Result<(), String> {
    Err("Windows .lnk shortcuts are only supported on Windows".to_owned())
}

#[cfg(all(not(windows), test))]
pub fn read_shortcut(_lnk_path: &std::path::Path) -> Result<ShortcutInfo, String> {
    Err("Windows .lnk shortcuts are only supported on Windows".to_owned())
}

pub fn default_install_dir() -> PathBuf {
    default_local_app_data()
        .join("Programs")
        .join("GTA6HUST-Launcher")
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    #[test]
    fn creates_and_verifies_real_windows_lnk_shortcut_in_temp() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let target = tmp.path().join("GTA6HUST-Launcher.exe");
        fs::write(&target, b"MZTEST").expect("write dummy target");
        let lnk = tmp.path().join("Shortcuts").join("GTA6HUST Launcher.lnk");

        let spec = ShortcutSpec {
            lnk_path: lnk.clone(),
            target_path: target.clone(),
            working_dir: tmp.path().to_path_buf(),
            arguments: "--root test".to_owned(),
            description: "GTA6HUST Native PC Launcher".to_owned(),
            icon_path: Some(target.clone()),
            icon_index: 0,
        };

        create_shortcut(&spec).expect("create_shortcut must succeed");
        assert!(lnk.is_file(), "shortcut .lnk must exist on disk");

        let info = read_shortcut(&lnk).expect("read_shortcut must parse .lnk");
        // IShellLinkW resolves 8.3 short paths (e.g. RUNNER~1 on GitHub Actions) to long paths.
        let canon_eq = |actual: &str, expected: &Path| -> bool {
            let a = fs::canonicalize(Path::new(actual)).unwrap_or_else(|_| PathBuf::from(actual));
            let e = fs::canonicalize(expected).unwrap_or_else(|_| expected.to_path_buf());
            a.to_string_lossy().eq_ignore_ascii_case(&e.to_string_lossy())
        };
        assert!(
            canon_eq(&info.target_path, &target),
            "expected target '{}', got '{}'",
            target.display(),
            info.target_path
        );
        assert!(
            canon_eq(&info.working_dir, tmp.path()),
            "expected working_dir '{}', got '{}'",
            tmp.path().display(),
            info.working_dir
        );
        assert_eq!(info.arguments, "--root test");
        assert_eq!(info.description, "GTA6HUST Native PC Launcher");
    }
}
