use crate::ipc::protocol::{ApiError, ApiResult};
use std::path::{Path, PathBuf};

/// Resolves a top-level directory junction/symlink (if any) to its target directory,
/// or returns `path` unchanged if it is a regular directory or does not exist.
pub fn resolve_effective_dir(path: &Path) -> PathBuf {
    if let Some(target) = read_junction_target(path) {
        target
    } else {
        path.to_path_buf()
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED, HANDLE,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_WRITE,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW, OPEN_EXISTING,
    };
    use windows::Win32::System::IO::DeviceIoControl;
    use windows_core::{HSTRING, PCWSTR};

    /// Win32 `FSCTL_SET_REPARSE_POINT` (0x000900A4).
    const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
    /// Win32 `FSCTL_GET_REPARSE_POINT` (0x000900A8).
    const FSCTL_GET_REPARSE_POINT: u32 = 0x0009_00A8;
    /// Win32 `IO_REPARSE_TAG_MOUNT_POINT` (NTFS Directory Junction).
    const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
    /// Win32 `IO_REPARSE_TAG_SYMLINK`.
    const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;
    /// Maximum size of a Win32 `REPARSE_DATA_BUFFER` (16 KiB).
    const MAX_REPARSE_BUFFER: usize = 16 * 1024;

    struct HandleGuard(HANDLE);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    fn encode_wide_nul(path: &Path) -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn strip_dos_prefix(raw: &str) -> String {
        if let Some(s) = raw.strip_prefix(r"\??\UNC\") {
            format!(r"\\{s}")
        } else if let Some(s) = raw.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{s}")
        } else if let Some(s) = raw.strip_prefix(r"\??\") {
            s.to_string()
        } else if let Some(s) = raw.strip_prefix(r"\\?\") {
            s.to_string()
        } else {
            raw.to_string()
        }
    }

    pub fn is_directory_junction(path: &Path) -> bool {
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            return false;
        };
        let attrs = meta.file_attributes();
        let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
        let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0;
        if !is_dir || !is_reparse {
            return false;
        }
        read_junction_target(path).is_some()
    }

    pub fn read_junction_target(path: &Path) -> Option<PathBuf> {
        let meta = std::fs::symlink_metadata(path).ok()?;
        let attrs = meta.file_attributes();
        if (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) == 0 {
            return None;
        }

        let wide = encode_wide_nul(path);
        let handle = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )
        }
        .ok()?;
        let _guard = HandleGuard(handle);

        let mut buf = vec![0u8; MAX_REPARSE_BUFFER];
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_GET_REPARSE_POINT,
                None,
                0,
                Some(buf.as_mut_ptr().cast()),
                buf.len() as u32,
                Some(&mut returned),
                None,
            )
        };
        if ok.is_err() || (returned as usize) < 16 {
            return None;
        }
        let slice = &buf[..returned as usize];
        let tag = u32::from_le_bytes(slice[0..4].try_into().ok()?);

        let (sub_off, sub_len, print_off, print_len, path_buf_start) = match tag {
            IO_REPARSE_TAG_MOUNT_POINT => {
                if slice.len() < 16 {
                    return None;
                }
                let sub_off = u16::from_le_bytes(slice[8..10].try_into().ok()?) as usize;
                let sub_len = u16::from_le_bytes(slice[10..12].try_into().ok()?) as usize;
                let print_off = u16::from_le_bytes(slice[12..14].try_into().ok()?) as usize;
                let print_len = u16::from_le_bytes(slice[14..16].try_into().ok()?) as usize;
                (sub_off, sub_len, print_off, print_len, 16usize)
            }
            IO_REPARSE_TAG_SYMLINK => {
                if slice.len() < 20 {
                    return None;
                }
                let sub_off = u16::from_le_bytes(slice[8..10].try_into().ok()?) as usize;
                let sub_len = u16::from_le_bytes(slice[10..12].try_into().ok()?) as usize;
                let print_off = u16::from_le_bytes(slice[12..14].try_into().ok()?) as usize;
                let print_len = u16::from_le_bytes(slice[14..16].try_into().ok()?) as usize;
                (sub_off, sub_len, print_off, print_len, 20usize)
            }
            _ => return None,
        };

        let path_bytes = slice.get(path_buf_start..)?;
        let extract_utf16 = |off: usize, len: usize| -> Option<String> {
            if len == 0 || len % 2 != 0 || off + len > path_bytes.len() {
                return None;
            }
            let units: Vec<u16> = path_bytes[off..off + len]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let os = std::ffi::OsString::from_wide(&units);
            Some(os.to_string_lossy().into_owned())
        };

        let raw = extract_utf16(print_off, print_len)
            .filter(|s| !s.is_empty())
            .or_else(|| extract_utf16(sub_off, sub_len))?;
        let cleaned = strip_dos_prefix(&raw);
        if cleaned.is_empty() {
            None
        } else {
            Some(PathBuf::from(cleaned))
        }
    }

    pub fn create_directory_junction(link_path: &Path, target_path: &Path) -> ApiResult<()> {
        if link_path.exists() || std::fs::symlink_metadata(link_path).is_ok() {
            return Err(ApiError::validation(format!(
                "Cannot create junction — path already exists: {}",
                link_path.display()
            )));
        }
        if !target_path.is_dir() {
            return Err(ApiError::validation(format!(
                "Junction target directory does not exist: {}",
                target_path.display()
            )));
        }

        let abs_target =
            std::fs::canonicalize(target_path).unwrap_or_else(|_| target_path.to_path_buf());
        let clean_target = strip_dos_prefix(&abs_target.to_string_lossy())
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_string();

        if clean_target.starts_with(r"\\") {
            return Err(ApiError::validation(
                "NTFS directory junctions require a local drive path (e.g. D:\\GTA6Saves); network UNC shares are not supported for active game saves (use Custom Save Backup Folder instead).",
            ));
        }
        if clean_target.len() < 3 || clean_target.as_bytes()[1] != b':' {
            return Err(ApiError::validation(format!(
                "Junction target must be an absolute local drive path: {clean_target}"
            )));
        }

        if let Some(parent) = link_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::create_dir(link_path).map_err(|e| {
            ApiError::io(format!(
                "Failed creating junction mount directory {}: {e}",
                link_path.display()
            ))
        })?;

        let setup_res = (|| -> ApiResult<()> {
            let wide_link = encode_wide_nul(link_path);
            let handle = unsafe {
                CreateFileW(
                    PCWSTR(wide_link.as_ptr()),
                    FILE_GENERIC_WRITE.0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
                    None,
                )
            }
            .map_err(|e| {
                ApiError::io(format!(
                    "Failed opening {} for NTFS reparse point write: {e}",
                    link_path.display()
                ))
            })?;
            let _guard = HandleGuard(handle);

            let substitute_str = format!(r"\??\{clean_target}");
            let sub_utf16: Vec<u16> = substitute_str.encode_utf16().collect();
            let print_utf16: Vec<u16> = clean_target.encode_utf16().collect();

            let sub_bytes_len = sub_utf16.len() * 2;
            let print_bytes_len = print_utf16.len() * 2;
            let reparse_data_len = 8 + sub_bytes_len + 2 + print_bytes_len + 2;
            if reparse_data_len + 8 > MAX_REPARSE_BUFFER || reparse_data_len > u16::MAX as usize {
                return Err(ApiError::validation(
                    "Target save folder path is too long for an NTFS junction.",
                ));
            }

            let mut buf = Vec::with_capacity(8 + reparse_data_len);
            buf.extend_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
            buf.extend_from_slice(&(reparse_data_len as u16).to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            let sub_offset: u16 = 0;
            let sub_len_u16: u16 = sub_bytes_len as u16;
            let print_offset: u16 = (sub_bytes_len + 2) as u16;
            let print_len_u16: u16 = print_bytes_len as u16;
            buf.extend_from_slice(&sub_offset.to_le_bytes());
            buf.extend_from_slice(&sub_len_u16.to_le_bytes());
            buf.extend_from_slice(&print_offset.to_le_bytes());
            buf.extend_from_slice(&print_len_u16.to_le_bytes());
            for unit in &sub_utf16 {
                buf.extend_from_slice(&unit.to_le_bytes());
            }
            buf.extend_from_slice(&0u16.to_le_bytes());
            for unit in &print_utf16 {
                buf.extend_from_slice(&unit.to_le_bytes());
            }
            buf.extend_from_slice(&0u16.to_le_bytes());

            let mut bytes_returned = 0u32;
            let ioctl_res = unsafe {
                DeviceIoControl(
                    handle,
                    FSCTL_SET_REPARSE_POINT,
                    Some(buf.as_ptr().cast()),
                    buf.len() as u32,
                    None,
                    0,
                    Some(&mut bytes_returned),
                    None,
                )
            };
            if let Err(err) = ioctl_res {
                let code = (err.code().0 as u32) & 0xFFFF;
                if code == ERROR_INVALID_FUNCTION.0 || code == ERROR_NOT_SUPPORTED.0 {
                    return Err(ApiError::validation(
                        "Custom Active Save Folder requires the launcher's data\\ directory to reside on an NTFS volume (reparse points are unsupported on this filesystem). You can still use a Custom Save Backup Folder on any drive.",
                    ));
                }
                return Err(ApiError::io(format!(
                    "Win32 FSCTL_SET_REPARSE_POINT failed linking {} -> {}: {err}",
                    link_path.display(),
                    clean_target
                )));
            }
            Ok(())
        })();

        if let Err(err) = setup_res {
            let _ = std::fs::remove_dir(link_path);
            return Err(err);
        }
        Ok(())
    }

    pub fn remove_junction_only(link_path: &Path) -> ApiResult<()> {
        if !is_directory_junction(link_path) {
            return Err(ApiError::validation(format!(
                "Refusing to unlink non-junction path: {}",
                link_path.display()
            )));
        }
        std::fs::remove_dir(link_path).map_err(|e| {
            ApiError::io(format!(
                "Failed removing NTFS junction {}: {e}",
                link_path.display()
            ))
        })?;
        Ok(())
    }

    pub fn disk_free_bytes(path: &Path) -> Option<u64> {
        let mut cur = path;
        while !cur.exists() {
            cur = cur.parent()?;
        }
        let mut free_avail = 0u64;
        let ok = unsafe {
            GetDiskFreeSpaceExW(&HSTRING::from(cur), Some(&mut free_avail), None, None)
        };
        ok.ok().map(|_| free_avail)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn is_directory_junction(path: &Path) -> bool {
        std::fs::symlink_metadata(path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
    }

    pub fn read_junction_target(path: &Path) -> Option<PathBuf> {
        if !is_directory_junction(path) {
            return None;
        }
        std::fs::read_link(path).ok()
    }

    pub fn create_directory_junction(link_path: &Path, target_path: &Path) -> ApiResult<()> {
        if link_path.exists() || std::fs::symlink_metadata(link_path).is_ok() {
            return Err(ApiError::validation(format!(
                "Cannot create symlink — path already exists: {}",
                link_path.display()
            )));
        }
        if !target_path.is_dir() {
            return Err(ApiError::validation(format!(
                "Target directory does not exist: {}",
                target_path.display()
            )));
        }
        if let Some(parent) = link_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target_path, link_path).map_err(|e| {
                ApiError::io(format!(
                    "Failed creating symlink {} -> {}: {e}",
                    link_path.display(),
                    target_path.display()
                ))
            })?;
            Ok(())
        }
        #[cfg(not(unix))]
        {
            let _ = target_path;
            Err(ApiError::validation(
                "Directory linking is unsupported on this operating system.",
            ))
        }
    }

    pub fn remove_junction_only(link_path: &Path) -> ApiResult<()> {
        if !is_directory_junction(link_path) {
            return Err(ApiError::validation(format!(
                "Refusing to unlink non-symlink path: {}",
                link_path.display()
            )));
        }
        std::fs::remove_file(link_path).map_err(|e| {
            ApiError::io(format!(
                "Failed removing symlink {}: {e}",
                link_path.display()
            ))
        })?;
        Ok(())
    }

    pub fn disk_free_bytes(path: &Path) -> Option<u64> {
        crate::core::linux_compat::disk_free_bytes(path)
    }
}

/// Returns `true` if `path` is an NTFS directory junction / symlink (Windows)
/// or directory symlink (Unix). Never matches OneDrive cloud placeholders.
pub fn is_directory_junction(path: &Path) -> bool {
    imp::is_directory_junction(path)
}

/// Reads the target path of a directory junction (Windows `FSCTL_GET_REPARSE_POINT`)
/// or symlink (Unix `read_link`).
pub fn read_junction_target(path: &Path) -> Option<PathBuf> {
    imp::read_junction_target(path)
}

/// Creates a non-admin NTFS Directory Junction (`FSCTL_SET_REPARSE_POINT` on Windows)
/// or POSIX directory symlink (Unix) at `link_path -> target_path`.
pub fn create_directory_junction(link_path: &Path, target_path: &Path) -> ApiResult<()> {
    imp::create_directory_junction(link_path, target_path)
}

/// Safely removes ONLY the junction/symlink reparse point without touching target files.
pub fn remove_junction_only(link_path: &Path) -> ApiResult<()> {
    imp::remove_junction_only(link_path)
}

/// Returns available free bytes on the volume hosting `path` (or its nearest existing ancestor).
pub fn disk_free_bytes(path: &Path) -> Option<u64> {
    imp::disk_free_bytes(path)
}
