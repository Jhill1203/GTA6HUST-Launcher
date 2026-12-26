use std::path::Path;

pub const DEFAULT_UNINSTALL_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\GTA6HUST-Launcher";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallRegistration {
    pub display_name: String,
    pub display_version: String,
    pub publisher: String,
    pub install_location: String,
    pub uninstall_string: String,
    pub quiet_uninstall_string: String,
    pub display_icon: String,
    pub url_info_about: String,
    pub estimated_size_kb: u32,
    pub no_modify: u32,
    pub no_repair: u32,
}

impl UninstallRegistration {
    pub fn build_for_install(install_dir: &Path, version: &str, estimated_size_kb: u32) -> Self {
        let dir_str = install_dir.to_string_lossy().to_string();
        let launcher_exe = install_dir.join(crate::payload::APP_EXE_NAME);
        let uninstaller_exe = install_dir.join(crate::payload::UNINSTALLER_EXE_NAME);
        Self {
            display_name: crate::payload::APP_DISPLAY_NAME.to_owned(),
            display_version: version.to_owned(),
            publisher: crate::payload::APP_PUBLISHER.to_owned(),
            install_location: dir_str,
            uninstall_string: format!("\"{}\" --uninstall", uninstaller_exe.display()),
            quiet_uninstall_string: format!(
                "\"{}\" --uninstall --silent",
                uninstaller_exe.display()
            ),
            display_icon: format!("{},0", launcher_exe.display()),
            url_info_about: crate::payload::APP_HOMEPAGE_URL.to_owned(),
            estimated_size_kb: estimated_size_kb.max(1),
            no_modify: 1,
            no_repair: 1,
        }
    }
}

#[cfg(windows)]
mod win {
    use super::UninstallRegistration;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, WIN32_ERROR};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
        REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW,
        RegQueryValueExW, RegSetValueExW,
    };
    use windows_core::PCWSTR;

    struct RegKeyGuard(HKEY);

    impl Drop for RegKeyGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn set_reg_sz(hkey: HKEY, name: &str, value: &str) -> Result<(), String> {
        let name_w = to_wide_null(name);
        let value_w = to_wide_null(value);
        let byte_slice: &[u8] = unsafe {
            std::slice::from_raw_parts(value_w.as_ptr().cast::<u8>(), value_w.len() * 2)
        };
        let status = unsafe {
            RegSetValueExW(
                hkey,
                PCWSTR(name_w.as_ptr()),
                Some(0),
                REG_SZ,
                Some(byte_slice),
            )
        };
        if status.is_ok() {
            Ok(())
        } else {
            Err(format!(
                "RegSetValueExW('{name}') failed with Win32 error {}",
                status.0
            ))
        }
    }

    fn set_reg_dword(hkey: HKEY, name: &str, value: u32) -> Result<(), String> {
        let name_w = to_wide_null(name);
        let bytes = value.to_le_bytes();
        let status = unsafe {
            RegSetValueExW(
                hkey,
                PCWSTR(name_w.as_ptr()),
                Some(0),
                REG_DWORD,
                Some(&bytes),
            )
        };
        if status.is_ok() {
            Ok(())
        } else {
            Err(format!(
                "RegSetValueExW('{name}') failed with Win32 error {}",
                status.0
            ))
        }
    }

    fn query_reg_sz(hkey: HKEY, name: &str) -> Option<String> {
        let name_w = to_wide_null(name);
        let mut value_type = REG_VALUE_TYPE(0);
        let mut byte_len: u32 = 0;
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(name_w.as_ptr()),
                None,
                Some(&mut value_type),
                None,
                Some(&mut byte_len),
            )
        };
        if !status.is_ok() || value_type != REG_SZ || byte_len == 0 {
            return None;
        }
        let mut buf = vec![0u8; byte_len as usize];
        let status2 = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(name_w.as_ptr()),
                None,
                Some(&mut value_type),
                Some(buf.as_mut_ptr()),
                Some(&mut byte_len),
            )
        };
        if !status2.is_ok() {
            return None;
        }
        let wide: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&w| w != 0)
            .collect();
        Some(String::from_utf16_lossy(&wide))
    }

    fn query_reg_dword(hkey: HKEY, name: &str) -> Option<u32> {
        let name_w = to_wide_null(name);
        let mut value_type = REG_VALUE_TYPE(0);
        let mut bytes = [0u8; 4];
        let mut byte_len: u32 = 4;
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(name_w.as_ptr()),
                None,
                Some(&mut value_type),
                Some(bytes.as_mut_ptr()),
                Some(&mut byte_len),
            )
        };
        if status.is_ok() && value_type == REG_DWORD && byte_len == 4 {
            Some(u32::from_le_bytes(bytes))
        } else {
            None
        }
    }

    pub fn write_uninstall_entry(
        subkey: &str,
        entry: &UninstallRegistration,
    ) -> Result<(), String> {
        let subkey_w = to_wide_null(subkey);
        let mut raw_hkey = HKEY::default();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                Some(0),
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE | KEY_READ,
                None,
                &mut raw_hkey,
                None,
            )
        };
        if !status.is_ok() {
            return Err(format!(
                "RegCreateKeyExW('HKCU\\{subkey}') failed with Win32 error {}",
                status.0
            ));
        }
        let guard = RegKeyGuard(raw_hkey);

        set_reg_sz(guard.0, "DisplayName", &entry.display_name)?;
        set_reg_sz(guard.0, "DisplayVersion", &entry.display_version)?;
        set_reg_sz(guard.0, "Publisher", &entry.publisher)?;
        set_reg_sz(guard.0, "InstallLocation", &entry.install_location)?;
        set_reg_sz(guard.0, "UninstallString", &entry.uninstall_string)?;
        set_reg_sz(guard.0, "QuietUninstallString", &entry.quiet_uninstall_string)?;
        set_reg_sz(guard.0, "DisplayIcon", &entry.display_icon)?;
        set_reg_sz(guard.0, "URLInfoAbout", &entry.url_info_about)?;
        set_reg_dword(guard.0, "EstimatedSize", entry.estimated_size_kb)?;
        set_reg_dword(guard.0, "NoModify", entry.no_modify)?;
        set_reg_dword(guard.0, "NoRepair", entry.no_repair)?;
        Ok(())
    }

    pub fn read_uninstall_entry(subkey: &str) -> Result<Option<UninstallRegistration>, String> {
        let subkey_w = to_wide_null(subkey);
        let mut raw_hkey = HKEY::default();
        let status: WIN32_ERROR = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                Some(0),
                KEY_READ,
                &mut raw_hkey,
            )
        };
        if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
            return Ok(None);
        }
        if !status.is_ok() {
            return Err(format!(
                "RegOpenKeyExW('HKCU\\{subkey}') failed with Win32 error {}",
                status.0
            ));
        }
        let guard = RegKeyGuard(raw_hkey);
        Ok(Some(UninstallRegistration {
            display_name: query_reg_sz(guard.0, "DisplayName").unwrap_or_default(),
            display_version: query_reg_sz(guard.0, "DisplayVersion").unwrap_or_default(),
            publisher: query_reg_sz(guard.0, "Publisher").unwrap_or_default(),
            install_location: query_reg_sz(guard.0, "InstallLocation").unwrap_or_default(),
            uninstall_string: query_reg_sz(guard.0, "UninstallString").unwrap_or_default(),
            quiet_uninstall_string: query_reg_sz(guard.0, "QuietUninstallString")
                .unwrap_or_default(),
            display_icon: query_reg_sz(guard.0, "DisplayIcon").unwrap_or_default(),
            url_info_about: query_reg_sz(guard.0, "URLInfoAbout").unwrap_or_default(),
            estimated_size_kb: query_reg_dword(guard.0, "EstimatedSize").unwrap_or(0),
            no_modify: query_reg_dword(guard.0, "NoModify").unwrap_or(0),
            no_repair: query_reg_dword(guard.0, "NoRepair").unwrap_or(0),
        }))
    }

    pub fn remove_uninstall_entry(subkey: &str) -> Result<bool, String> {
        let subkey_w = to_wide_null(subkey);
        let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(subkey_w.as_ptr())) };
        if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
            return Ok(false);
        }
        if status.is_ok() {
            Ok(true)
        } else {
            Err(format!(
                "RegDeleteTreeW('HKCU\\{subkey}') failed with Win32 error {}",
                status.0
            ))
        }
    }
}

#[cfg(windows)]
pub use win::{read_uninstall_entry, remove_uninstall_entry, write_uninstall_entry};

#[cfg(not(windows))]
pub fn write_uninstall_entry(_subkey: &str, _entry: &UninstallRegistration) -> Result<(), String> {
    Err("Windows registry is only supported on Windows".to_owned())
}

#[cfg(not(windows))]
pub fn read_uninstall_entry(_subkey: &str) -> Result<Option<UninstallRegistration>, String> {
    Ok(None)
}

#[cfg(not(windows))]
pub fn remove_uninstall_entry(_subkey: &str) -> Result<bool, String> {
    Ok(false)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TestKeyCleanup(String);

    impl Drop for TestKeyCleanup {
        fn drop(&mut self) {
            let _ = remove_uninstall_entry(&self.0);
        }
    }

    #[test]
    fn isolated_hkcu_registry_roundtrip_and_clean_delete() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let pid = std::process::id();
        let test_subkey = format!(r"Software\GTA6HUST-Installer-Test-{pid}-{nonce}");
        let _cleanup = TestKeyCleanup(test_subkey.clone());

        assert!(
            read_uninstall_entry(&test_subkey)
                .expect("initial read")
                .is_none()
        );

        let reg = UninstallRegistration::build_for_install(
            Path::new(r"C:\Temp\GTA6HUST-Test"),
            "1.2.0",
            14_336,
        );
        write_uninstall_entry(&test_subkey, &reg).expect("write uninstall key");

        let read_back = read_uninstall_entry(&test_subkey)
            .expect("read back")
            .expect("entry must exist");
        assert_eq!(read_back, reg);
        assert_eq!(read_back.display_name, "GTA6HUST Launcher");
        assert_eq!(read_back.display_version, "1.2.0");
        assert_eq!(read_back.publisher, "Jhill1203");
        assert_eq!(read_back.estimated_size_kb, 14_336);
        assert_eq!(read_back.no_modify, 1);

        let removed = remove_uninstall_entry(&test_subkey).expect("remove key");
        assert!(removed);
        assert!(
            read_uninstall_entry(&test_subkey)
                .expect("read after delete")
                .is_none()
        );
        // Second remove is idempotent
        assert!(!remove_uninstall_entry(&test_subkey).expect("second remove"));
    }
}
