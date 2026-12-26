use crate::core::http_client::{ParsedHttpsUrl, validate_https_url};
use crate::ipc::protocol::{ApiError, ApiResult};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::path::{Path, PathBuf};

/// Parsed HTTP response headers from a single `curl -D` response block.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedHttpHeaders {
    pub status: u16,
    pub etag: Option<String>,
    pub location: Option<String>,
    pub content_length: Option<u64>,
    pub content_range: Option<String>,
    pub accept_ranges: bool,
}

/// Probe result matching `http_client::HeadProbe` for Linux range downloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxHeadProbe {
    pub final_url: String,
    pub status: u16,
    pub content_length: Option<u64>,
    pub accept_ranges: bool,
    pub etag: Option<String>,
}

/// Parses one or more HTTP header blocks (such as `curl -D` output) and returns
/// metadata from the final HTTP status block.
pub fn parse_http_headers(raw: &[u8]) -> ParsedHttpHeaders {
    let text = String::from_utf8_lossy(raw);
    let mut current = ParsedHttpHeaders::default();
    let mut saw_status = false;

    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.starts_with("HTTP/") {
            if saw_status {
                current = ParsedHttpHeaders::default();
            }
            saw_status = true;
            if let Some(code_str) = line.split_whitespace().nth(1) {
                if let Ok(code) = code_str.parse::<u16>() {
                    current.status = code;
                }
            }
            continue;
        }
        if line.is_empty() {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim();
            let val = v.trim();
            if val.is_empty() {
                continue;
            }
            if key.eq_ignore_ascii_case("etag") {
                current.etag = Some(val.to_string());
            } else if key.eq_ignore_ascii_case("location") {
                current.location = Some(val.to_string());
            } else if key.eq_ignore_ascii_case("content-length") {
                if let Ok(n) = val.parse::<u64>() {
                    current.content_length = Some(n);
                }
            } else if key.eq_ignore_ascii_case("content-range") {
                current.content_range = Some(val.to_string());
            } else if key.eq_ignore_ascii_case("accept-ranges") {
                if val
                    .split(',')
                    .any(|tok| tok.trim().eq_ignore_ascii_case("bytes"))
                {
                    current.accept_ranges = true;
                }
            }
        }
    }

    current
}

/// Parses total size from a `Content-Range` header (e.g. `bytes 0-0/12345` -> `Some(12345)`).
pub fn parse_content_range_total(header_val: &str) -> Option<u64> {
    let (_, total_str) = header_val.trim().rsplit_once('/')?;
    let total_str = total_str.trim();
    if total_str == "*" {
        return None;
    }
    total_str.parse::<u64>().ok()
}

/// Returns `true` if `ip` is loopback, private (RFC 1918), link-local, CGNAT, ULA,
/// multicast, broadcast, unspecified, or IPv4-mapped/embedded private IPv6.
pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_v4(v4),
        IpAddr::V6(v6) => is_forbidden_v6(v6),
    }
}

fn is_forbidden_v4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_broadcast()
        || v4.is_multicast()
        || v4.is_unspecified()
        || v4.is_documentation()
        || (o[0] == 100 && (64..=127).contains(&o[1])) // RFC 6598 CGNAT 100.64.0.0/10
        || o[0] == 0 // 0.0.0.0/8
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19)) // 198.18.0.0/15 benchmark
        || o[0] >= 240 // 240.0.0.0/4 reserved
}

fn is_forbidden_v6(v6: Ipv6Addr) -> bool {
    if v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() {
        return true;
    }
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return is_forbidden_v4(mapped);
    }
    let segs = v6.segments();
    // Unique local fc00::/7
    if (segs[0] & 0xfe00) == 0xfc00 {
        return true;
    }
    // Link-local fe80::/10
    if (segs[0] & 0xffc0) == 0xfe80 {
        return true;
    }
    // Site-local (deprecated) fec0::/10
    if (segs[0] & 0xffc0) == 0xfec0 {
        return true;
    }
    // 6to4 2002::/16 embedding an IPv4 address
    if segs[0] == 0x2002 {
        let embedded = Ipv4Addr::new(
            (segs[1] >> 8) as u8,
            (segs[1] & 0xff) as u8,
            (segs[2] >> 8) as u8,
            (segs[2] & 0xff) as u8,
        );
        if is_forbidden_v4(embedded) {
            return true;
        }
    }
    // NAT64 well-known prefix 64:ff9b::/96
    if segs[0] == 0x0064
        && segs[1] == 0xff9b
        && segs[2] == 0
        && segs[3] == 0
        && segs[4] == 0
        && segs[5] == 0
    {
        let embedded = Ipv4Addr::new(
            (segs[6] >> 8) as u8,
            (segs[6] & 0xff) as u8,
            (segs[7] >> 8) as u8,
            (segs[7] & 0xff) as u8,
        );
        if is_forbidden_v4(embedded) {
            return true;
        }
    }
    false
}

/// Validates syntactic public host rules (rejecting localhost, `.local`, `.internal`, raw private IPs).
pub fn validate_public_host(host: &str) -> ApiResult<()> {
    let trimmed = host.trim().trim_matches(['[', ']']);
    let lower = trimmed.to_ascii_lowercase();
    if lower.is_empty()
        || lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
        || lower.ends_with(".lan")
        || lower.ends_with(".home.arpa")
    {
        return Err(ApiError::validation(format!(
            "Refusing request to local/internal host `{host}`"
        )));
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        if is_forbidden_ip(ip) {
            return Err(ApiError::validation(format!(
                "Refusing request to private/non-routable IP `{host}`"
            )));
        }
    }
    // Reject purely numeric single-label integer IP obfuscations like `2130706433` or `0x7f000001`.
    if !lower.contains('.') && !lower.contains(':') {
        if lower.chars().all(|c| c.is_ascii_digit())
            || lower
                .strip_prefix("0x")
                .is_some_and(|hex_s| !hex_s.is_empty() && hex_s.chars().all(|c| c.is_ascii_hexdigit()))
        {
            return Err(ApiError::validation(format!(
                "Refusing obfuscated numeric host `{host}`"
            )));
        }
    }
    Ok(())
}

/// Resolves DNS for `(host, port)` and verifies every resolved address is public/routable.
pub fn validate_resolved_host(host: &str, port: u16) -> ApiResult<()> {
    validate_public_host(host)?;
    let clean_host = host.trim().trim_matches(['[', ']']);
    let addrs = (clean_host, port)
        .to_socket_addrs()
        .map_err(|e| ApiError::io(format!("DNS resolution failed for `{host}`: {e}")))?;
    let mut saw_any = false;
    for sa in addrs {
        saw_any = true;
        if is_forbidden_ip(sa.ip()) {
            return Err(ApiError::validation(format!(
                "Refusing request: `{host}` resolved to non-public IP {}",
                sa.ip()
            )));
        }
    }
    if !saw_any {
        return Err(ApiError::io(format!(
            "DNS resolution returned no addresses for `{host}`"
        )));
    }
    Ok(())
}

/// Resolves an HTTP `Location` redirect target relative to `base`, enforcing HTTPS-only.
pub fn resolve_redirect_url(base: &ParsedHttpsUrl, location: &str) -> ApiResult<String> {
    let loc = location.trim();
    if loc.is_empty() {
        return Err(ApiError::validation("Empty HTTP redirect Location header"));
    }
    let resolved = if loc.starts_with("https://") || loc.starts_with("HTTPS://") {
        loc.to_string()
    } else if loc.starts_with("http://") || loc.starts_with("HTTP://") {
        return Err(ApiError::validation(
            "Refusing insecure HTTPS -> HTTP redirect downgrade",
        ));
    } else if let Some(rest) = loc.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        let host_port = if base.port == 443 {
            base.host.clone()
        } else {
            format!("{}:{}", base.host, base.port)
        };
        if loc.starts_with('/') {
            format!("https://{host_port}{loc}")
        } else {
            let base_dir = base
                .path_and_query
                .split('?')
                .next()
                .unwrap_or("/")
                .rsplit_once('/')
                .map(|(prefix, _)| prefix)
                .unwrap_or("");
            format!("https://{host_port}{base_dir}/{loc}")
        }
    };
    validate_https_url(&resolved)?;
    Ok(resolved)
}

/// Parses Linux `/proc/meminfo` text into `(total_mb, available_mb)`.
pub fn parse_proc_meminfo_mb(text: &str) -> Option<(u64, u64)> {
    let mut total_kb: Option<u64> = None;
    let mut avail_kb: Option<u64> = None;
    let mut free_kb: u64 = 0;
    let mut buffers_kb: u64 = 0;
    let mut cached_kb: u64 = 0;

    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let val_kb = rest
            .split_whitespace()
            .next()
            .and_then(|s| s.parse::<u64>().ok());
        let Some(kb) = val_kb else {
            continue;
        };
        match key.trim() {
            "MemTotal" => total_kb = Some(kb),
            "MemAvailable" => avail_kb = Some(kb),
            "MemFree" => free_kb = kb,
            "Buffers" => buffers_kb = kb,
            "Cached" => cached_kb = kb,
            _ => {}
        }
    }

    let total = total_kb?;
    let avail = avail_kb.unwrap_or_else(|| free_kb.saturating_add(buffers_kb).saturating_add(cached_kb));
    Some((total / 1024, avail / 1024))
}

/// Reads `/proc/meminfo` on Linux and returns `(total_mb, available_mb)`.
pub fn query_system_ram_mb() -> Option<(u64, u64)> {
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        parse_proc_meminfo_mb(&text)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Returns free disk space (in bytes) available to unprivileged users on the filesystem containing `path`.
pub fn disk_free_bytes(path: &Path) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let mut target = path;
        while !target.exists() {
            target = target.parent()?;
        }
        let cpath = CString::new(target.as_os_str().as_bytes()).ok()?;
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::statvfs(cpath.as_ptr(), &mut stat) };
        if rc == 0 {
            Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
        } else {
            None
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        None
    }
}

/// Candidate Linux Unix domain socket paths for Discord IPC (`discord-ipc-{0..9}`).
/// Checks standard `$XDG_RUNTIME_DIR`, Flatpak Discord, Snap Discord, `$TMPDIR`, and `/tmp`.
pub fn discord_ipc_socket_candidates() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for var in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
        if let Some(val) = std::env::var_os(var) {
            let p = PathBuf::from(val);
            if !p.as_os_str().is_empty() && !dirs.contains(&p) {
                dirs.push(p.clone());
                let flatpak = p.join("app").join("com.discordapp.Discord");
                if !dirs.contains(&flatpak) {
                    dirs.push(flatpak);
                }
                let snap = p.join("snap.discord");
                if !dirs.contains(&snap) {
                    dirs.push(snap);
                }
            }
        }
    }
    let tmp = PathBuf::from("/tmp");
    if !dirs.contains(&tmp) {
        dirs.push(tmp);
    }

    let mut sockets = Vec::new();
    for dir in dirs {
        for slot in 0..10u8 {
            sockets.push(dir.join(format!("discord-ipc-{slot}")));
        }
    }
    sockets
}

/// Connects to the first responsive Linux Discord IPC Unix domain socket (`discord-ipc-{0..9}`).
#[cfg(unix)]
pub fn connect_discord_ipc_socket() -> std::io::Result<std::os::unix::net::UnixStream> {
    use std::os::unix::net::UnixStream;
    let mut last_err = std::io::Error::new(
        std::io::ErrorKind::NotFound,
        "No active Discord IPC Unix domain socket found",
    );
    for candidate in discord_ipc_socket_candidates() {
        if !candidate.exists() {
            continue;
        }
        match UnixStream::connect(&candidate) {
            Ok(stream) => return Ok(stream),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

/// POSIX symlink helpers for Linux saves-directory redirection (`feat/saves` parity).
#[cfg(unix)]
pub fn create_dir_symlink(link_path: &Path, target_dir: &Path) -> ApiResult<()> {
    if let Some(parent) = link_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::os::unix::fs::symlink(target_dir, link_path).map_err(|e| {
        ApiError::io(format!(
            "Failed to create POSIX symlink {} -> {}: {e}",
            link_path.display(),
            target_dir.display()
        ))
    })
}

#[cfg(unix)]
pub fn is_dir_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

#[cfg(unix)]
pub fn read_dir_symlink_target(path: &Path) -> Option<PathBuf> {
    if !is_dir_symlink(path) {
        return None;
    }
    std::fs::read_link(path).ok()
}

#[cfg(unix)]
pub fn remove_dir_symlink_only(path: &Path) -> ApiResult<()> {
    if !is_dir_symlink(path) {
        return Err(ApiError::validation(format!(
            "Path is not a POSIX symlink: {}",
            path.display()
        )));
    }
    std::fs::remove_file(path)
        .map_err(|e| ApiError::io(format!("Failed to remove symlink {}: {e}", path.display())))
}

/// Parses Steam's `libraryfolders.vdf` extracting every `"path" "..."` library root.
pub fn parse_steam_library_folders_vdf(vdf_text: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in vdf_text.lines() {
        let trimmed = line.trim();
        let mut parts = Vec::new();
        let mut in_quotes = false;
        let mut cur = String::new();
        let mut chars = trimmed.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '"' {
                if in_quotes {
                    parts.push(std::mem::take(&mut cur));
                    in_quotes = false;
                } else {
                    in_quotes = true;
                }
            } else if in_quotes {
                if c == '\\' {
                    if let Some(next) = chars.next() {
                        cur.push(next);
                    }
                } else {
                    cur.push(c);
                }
            }
        }
        if parts.len() >= 2 && parts[0].eq_ignore_ascii_case("path") && !parts[1].is_empty() {
            let p = PathBuf::from(&parts[1]);
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// Enumerates candidate Linux root directories where GTA VI game copies / Wine / Proton
/// installs typically live (Steam libraries, Flatpak Steam, Heroic, Lutris, Bottles, mounts).
pub fn enumerate_linux_game_scan_roots(launcher_root: &Path) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !p.as_os_str().is_empty() && !roots.contains(&p) {
            roots.push(p);
        }
    };

    if let Some(parent) = launcher_root.parent() {
        push_unique(parent.to_path_buf());
    }

    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let steam_bases = [
            home.join(".local/share/Steam"),
            home.join(".steam/steam"),
            home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
        ];
        for base in &steam_bases {
            let common = base.join("steamapps/common");
            if common.is_dir() {
                push_unique(common);
            }
            let vdf = base.join("steamapps/libraryfolders.vdf");
            if let Ok(text) = std::fs::read_to_string(&vdf) {
                for lib in parse_steam_library_folders_vdf(&text) {
                    let lib_common = lib.join("steamapps/common");
                    if lib_common.is_dir() {
                        push_unique(lib_common);
                    }
                }
            }
        }

        for rel in [
            "Games",
            "Games/Heroic",
            "Games/Lutris",
            ".local/share/bottles/bottles",
            ".wine/drive_c",
        ] {
            let p = home.join(rel);
            if p.is_dir() {
                push_unique(p);
            }
        }
    }

    for mount_root in ["/mnt", "/media", "/run/media"] {
        let mr = Path::new(mount_root);
        if let Ok(entries) = std::fs::read_dir(mr) {
            for entry in entries.flatten() {
                if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    push_unique(entry.path());
                }
            }
        }
    }

    roots
}

/// Linux compatibility layer for launching Windows `.exe` runners (`larp.exe`, `vodka.exe`,
/// `shadermaker.exe`, `hustler.exe`) via `umu-run`, Steam Proton, or Wine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsCompatKind {
    UmuRun,
    SteamProton,
    Wine,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsCompatRuntime {
    pub kind: WindowsCompatKind,
    pub executable: PathBuf,
    pub label: String,
    pub steam_root: Option<PathBuf>,
}

/// Returns `true` if `path` looks like a Windows executable or script (`.exe`/`.cmd`/`.bat`/`.ps1`).
pub fn is_windows_executable_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "exe" | "cmd" | "bat" | "ps1" | "msi"
            )
        })
        .unwrap_or(false)
}

/// Detects an installed Linux compatibility runtime (`umu-run`, Steam Proton, or Wine).
pub fn detect_windows_compat_runtime(
    env_overrides: Option<&BTreeMap<String, String>>,
) -> Option<WindowsCompatRuntime> {
    let lookup_override = |key: &str| -> Option<String> {
        env_overrides
            .and_then(|m| m.get(key))
            .cloned()
            .or_else(|| std::env::var(key).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };

    if let Some(custom_proton) = lookup_override("GTA6HUST_PROTON").or_else(|| lookup_override("PROTON_PATH")) {
        let p = PathBuf::from(&custom_proton);
        let exe = if p.is_dir() { p.join("proton") } else { p };
        if exe.is_file() {
            return Some(WindowsCompatRuntime {
                kind: WindowsCompatKind::SteamProton,
                executable: exe,
                label: "Custom Proton".to_string(),
                steam_root: find_steam_root(),
            });
        }
    }

    if let Some(custom_wine) = lookup_override("GTA6HUST_WINE").or_else(|| lookup_override("WINE")) {
        let p = PathBuf::from(&custom_wine);
        if p.is_file() {
            return Some(WindowsCompatRuntime {
                kind: WindowsCompatKind::Wine,
                executable: p,
                label: "Custom Wine".to_string(),
                steam_root: None,
            });
        }
    }

    if let Some(umu) = find_in_path("umu-run") {
        return Some(WindowsCompatRuntime {
            kind: WindowsCompatKind::UmuRun,
            executable: umu,
            label: "umu-run (Proton)".to_string(),
            steam_root: find_steam_root(),
        });
    }

    if let Some(proton) = find_steam_proton() {
        return Some(proton);
    }

    for wine_bin in ["wine64", "wine"] {
        if let Some(wine) = find_in_path(wine_bin) {
            return Some(WindowsCompatRuntime {
                kind: WindowsCompatKind::Wine,
                executable: wine,
                label: format!("Wine ({wine_bin})"),
                steam_root: None,
            });
        }
    }

    None
}

/// Builds `(host_executable, host_args, extra_env)` to invoke a Windows `.exe` through `runtime`.
pub fn build_compat_command(
    runtime: &WindowsCompatRuntime,
    target_exe: &Path,
    target_args: &[String],
    wineprefix: &Path,
) -> (PathBuf, Vec<String>, Vec<(String, String)>) {
    let mut args = Vec::new();
    let mut extra_env = Vec::new();
    let target_str = target_exe.display().to_string();

    match runtime.kind {
        WindowsCompatKind::UmuRun => {
            args.push(target_str);
            args.extend(target_args.iter().cloned());
            extra_env.push(("WINEPREFIX".to_string(), wineprefix.display().to_string()));
            extra_env.push(("GAMEID".to_string(), "0".to_string()));
        }
        WindowsCompatKind::SteamProton => {
            args.push("run".to_string());
            args.push(target_str);
            args.extend(target_args.iter().cloned());
            extra_env.push((
                "STEAM_COMPAT_DATA_PATH".to_string(),
                wineprefix.display().to_string(),
            ));
            let steam_root = runtime
                .steam_root
                .clone()
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".steam/steam")))
                .unwrap_or_else(|| PathBuf::from("/tmp"));
            extra_env.push((
                "STEAM_COMPAT_CLIENT_INSTALL_PATH".to_string(),
                steam_root.display().to_string(),
            ));
        }
        WindowsCompatKind::Wine => {
            args.push(target_str);
            args.extend(target_args.iter().cloned());
            extra_env.push(("WINEPREFIX".to_string(), wineprefix.display().to_string()));
        }
    }

    (runtime.executable.clone(), args, extra_env)
}

fn find_in_path(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_steam_root() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    [
        home.join(".local/share/Steam"),
        home.join(".steam/steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ]
    .into_iter()
    .find(|p| p.is_dir())
}

fn find_steam_proton() -> Option<WindowsCompatRuntime> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let steam_root = find_steam_root();
    let search_dirs = [
        home.join(".steam/root/compatibilitytools.d"),
        home.join(".steam/steam/compatibilitytools.d"),
        home.join(".local/share/Steam/compatibilitytools.d"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam/compatibilitytools.d"),
        home.join(".local/share/Steam/steamapps/common"),
        home.join(".steam/steam/steamapps/common"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/common"),
    ];

    let mut candidates: Vec<(String, PathBuf)> = Vec::new();
    for dir in search_dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let low = name.to_ascii_lowercase();
            if !low.contains("proton") {
                continue;
            }
            let proton_script = entry.path().join("proton");
            if proton_script.is_file() {
                candidates.push((name, proton_script));
            }
        }
    }

    // Prefer GE-Proton / Proton Experimental / highest version lexicographically
    candidates.sort_by(|a, b| {
        let rank = |n: &str| -> u8 {
            let l = n.to_ascii_lowercase();
            if l.starts_with("ge-proton") {
                3
            } else if l.contains("experimental") {
                2
            } else {
                1
            }
        };
        rank(&b.0).cmp(&rank(&a.0)).then_with(|| b.0.cmp(&a.0))
    });

    candidates.into_iter().next().map(|(name, exe)| WindowsCompatRuntime {
        kind: WindowsCompatKind::SteamProton,
        executable: exe,
        label: name,
        steam_root,
    })
}

/// Linux atomic self-replacement helper (for `@settings-specialist`'s auto-updater seam):
/// marks `staged_new_bin` executable (`0o755`) and atomically `rename()`s it over `current_exe`.
#[cfg(unix)]
pub fn linux_atomic_self_replace(staged_new_bin: &Path, current_exe: &Path) -> ApiResult<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = std::fs::metadata(staged_new_bin)?.permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(staged_new_bin, perms)?;
    std::fs::rename(staged_new_bin, current_exe).map_err(|e| {
        ApiError::io(format!(
            "Failed to atomically replace launcher binary {} -> {}: {e}",
            staged_new_bin.display(),
            current_exe.display()
        ))
    })
}

/// Linux HTTPS transport backed by distro `curl` (strict TLS 1.2/1.3, manual SSRF-checked
/// redirects, zero C cross-compilation, system CA store & `HTTPS_PROXY` support).
#[cfg(not(windows))]
pub mod http {
    use super::*;
    use crate::core::http_client::HttpResponse;
    use sha2::{Digest, Sha256};
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    const MAX_REDIRECT_HOPS: usize = 5;
    static CURL_HDR_NONCE: AtomicU64 = AtomicU64::new(1);

    struct TempHeaderFile(PathBuf);
    impl TempHeaderFile {
        fn create() -> Self {
            let nonce = CURL_HDR_NONCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "gta6hust-curl-hdr-{}-{nonce}.txt",
                std::process::id()
            ));
            Self(path)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempHeaderFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    pub fn open_https_url_in_browser(url: &str) -> ApiResult<()> {
        let trimmed = url.trim();
        validate_https_url(trimmed)?;
        Command::new("xdg-open")
            .arg(trimmed)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                ApiError::io(format!(
                    "Failed to open URL in browser via `xdg-open`: {e}"
                ))
            })?;
        Ok(())
    }

    fn build_curl_base_args(
        url: &str,
        method: &str,
        headers: &[(&str, &str)],
        timeout_ms: u32,
        header_dump_path: &Path,
    ) -> ApiResult<Vec<String>> {
        let timeout_secs = (timeout_ms.clamp(500, 120_000) as f64 / 1000.0).max(1.0);
        let connect_secs = timeout_secs.min(15.0);
        let ua = format!("GTA6HUST-Launcher/{}", env!("CARGO_PKG_VERSION"));

        let mut args = vec![
            "--silent".to_string(),
            "--show-error".to_string(),
            "--proto".to_string(),
            "=https".to_string(),
            "--proto-redir".to_string(),
            "=https".to_string(),
            "--tlsv1.2".to_string(),
            "--max-redirs".to_string(),
            "0".to_string(),
            "--connect-timeout".to_string(),
            format!("{connect_secs:.2}"),
            "--max-time".to_string(),
            format!("{timeout_secs:.2}"),
            "--user-agent".to_string(),
            ua,
            "--dump-header".to_string(),
            header_dump_path.display().to_string(),
        ];

        if method == "HEAD" {
            args.push("--head".to_string());
        }

        for &(k, v) in headers {
            if k.contains(['\r', '\n', '\0']) || v.contains(['\r', '\n', '\0']) {
                return Err(ApiError::validation(
                    "HTTP header contains invalid CR/LF/NUL characters",
                ));
            }
            args.push("-H".to_string());
            args.push(format!("{k}: {v}"));
        }

        args.push("--".to_string());
        args.push(url.to_string());
        Ok(args)
    }

    fn is_redirect_status(status: u16) -> bool {
        matches!(status, 301 | 302 | 303 | 307 | 308)
    }

    fn strip_sensitive_headers_if_cross_origin(
        orig_host: &str,
        next_host: &str,
        headers: &mut Vec<(&str, &str)>,
    ) {
        if !orig_host.eq_ignore_ascii_case(next_host) {
            headers.retain(|(k, _)| {
                !k.eq_ignore_ascii_case("authorization") && !k.eq_ignore_ascii_case("cookie")
            });
        }
    }

    fn spawn_curl(args: &[String]) -> ApiResult<std::process::Child> {
        Command::new("curl")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    ApiError::io(
                        "HTTPS requests on Linux require `curl` in PATH (e.g. `sudo apt install curl`).",
                    )
                } else {
                    ApiError::io(format!("Failed to execute `curl`: {e}"))
                }
            })
    }

    fn read_stderr_string(stderr: Option<std::process::ChildStderr>) -> String {
        let mut s = String::new();
        if let Some(mut e) = stderr {
            let _ = e.read_to_string(&mut s);
        }
        s.trim().to_string()
    }

    pub fn https_get_bytes(
        url: &str,
        headers: &[(&str, &str)],
        max_bytes: usize,
        timeout_ms: u32,
    ) -> ApiResult<HttpResponse> {
        let cap = max_bytes.max(1024);
        let mut current_url = url.trim().to_string();
        let mut active_headers: Vec<(&str, &str)> = headers.to_vec();

        for hop in 0..=MAX_REDIRECT_HOPS {
            let parsed = validate_https_url(&current_url)?;
            validate_resolved_host(&parsed.host, parsed.port)?;

            let hdr_file = TempHeaderFile::create();
            let args = build_curl_base_args(
                &current_url,
                "GET",
                &active_headers,
                timeout_ms,
                hdr_file.path(),
            )?;
            let mut child = spawn_curl(&args)?;
            let mut stdout = child
                .stdout
                .take()
                .ok_or_else(|| ApiError::io("Failed to capture curl stdout"))?;
            let stderr = child.stderr.take();

            let mut body = Vec::new();
            let mut buf = [0u8; 32 * 1024];
            let mut overflowed = false;
            loop {
                let n = stdout
                    .read(&mut buf)
                    .map_err(|e| ApiError::io(format!("Reading HTTPS response failed: {e}")))?;
                if n == 0 {
                    break;
                }
                if body.len().saturating_add(n) > cap {
                    overflowed = true;
                    let _ = child.kill();
                    break;
                }
                body.extend_from_slice(&buf[..n]);
            }

            let status_exit = child
                .wait()
                .map_err(|e| ApiError::io(format!("Waiting for curl failed: {e}")))?;
            if overflowed {
                return Err(ApiError::validation(format!(
                    "HTTP response exceeded maximum allowed size ({cap} bytes)"
                )));
            }

            let hdr_bytes = std::fs::read(hdr_file.path()).unwrap_or_default();
            let parsed_hdrs = parse_http_headers(&hdr_bytes);
            if parsed_hdrs.status == 0 {
                let err_msg = read_stderr_string(stderr);
                return Err(ApiError::io(format!(
                    "HTTPS request failed for {}: {}",
                    parsed.host,
                    if err_msg.is_empty() {
                        format!("curl exit {:?}", status_exit.code())
                    } else {
                        err_msg
                    }
                )));
            }

            if is_redirect_status(parsed_hdrs.status) {
                if hop >= MAX_REDIRECT_HOPS {
                    return Err(ApiError::validation(format!(
                        "Exceeded maximum HTTP redirects ({MAX_REDIRECT_HOPS})"
                    )));
                }
                let loc = parsed_hdrs
                    .location
                    .as_deref()
                    .ok_or_else(|| ApiError::io("HTTP redirect missing Location header"))?;
                let next_url = resolve_redirect_url(&parsed, loc)?;
                let next_parsed = validate_https_url(&next_url)?;
                strip_sensitive_headers_if_cross_origin(
                    &parsed.host,
                    &next_parsed.host,
                    &mut active_headers,
                );
                current_url = next_url;
                continue;
            }

            if !status_exit.success() && parsed_hdrs.status == 0 {
                let err_msg = read_stderr_string(stderr);
                return Err(ApiError::io(format!("HTTPS transfer error: {err_msg}")));
            }

            return Ok(HttpResponse {
                status: parsed_hdrs.status,
                body,
                etag: parsed_hdrs.etag,
            });
        }

        Err(ApiError::validation("Exceeded maximum HTTP redirects"))
    }

    pub fn https_download_to_file(
        url: &str,
        dest_path: &Path,
        max_bytes: usize,
        timeout_ms: u32,
    ) -> ApiResult<(u64, String)> {
        if let Some(parent) = dest_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let part_path = dest_path.with_extension(format!(
            "{}.part",
            dest_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("dl")
        ));

        let cap = max_bytes.max(1024) as u64;
        let cancel = AtomicBool::new(false);
        let mut hasher = Sha256::new();
        let mut total: u64 = 0;

        let write_res: ApiResult<u16> = (|| {
            let mut file = std::fs::File::create(&part_path)?;
            let (status, _) = https_stream_range(
                url,
                None,
                &[("Accept", "application/octet-stream")],
                cap,
                timeout_ms,
                &cancel,
                &mut |chunk| {
                    total = total.saturating_add(chunk.len() as u64);
                    hasher.update(chunk);
                    file.write_all(chunk)?;
                    Ok(())
                },
            )?;
            file.flush()?;
            Ok(status)
        })();

        let status = match write_res {
            Ok(s) => s,
            Err(e) => {
                let _ = std::fs::remove_file(&part_path);
                return Err(e);
            }
        };

        if !(200..300).contains(&status) {
            let _ = std::fs::remove_file(&part_path);
            return Err(ApiError::io(format!(
                "Download request failed with HTTP status {status}"
            )));
        }

        if let Err(e) = std::fs::rename(&part_path, dest_path) {
            let _ = std::fs::remove_file(&part_path);
            return Err(ApiError::io(format!(
                "Failed to finalize downloaded file {}: {e}",
                dest_path.display()
            )));
        }

        Ok((total, hex::encode(hasher.finalize())))
    }

    pub fn https_probe_download(
        url: &str,
        timeout_ms: u32,
        cancel: Option<&AtomicBool>,
    ) -> ApiResult<LinuxHeadProbe> {
        let mut current_url = url.trim().to_string();
        for hop in 0..=MAX_REDIRECT_HOPS {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return Err(ApiError::io("Download probe cancelled"));
            }
            let parsed = validate_https_url(&current_url)?;
            validate_resolved_host(&parsed.host, parsed.port)?;

            let hdr_file = TempHeaderFile::create();
            let args = build_curl_base_args(&current_url, "HEAD", &[], timeout_ms, hdr_file.path())?;
            let output = Command::new("curl")
                .args(&args)
                .stdin(Stdio::null())
                .output()
                .map_err(|e| ApiError::io(format!("Failed to execute `curl`: {e}")))?;

            let hdr_bytes = std::fs::read(hdr_file.path()).unwrap_or_default();
            let hdrs = parse_http_headers(&hdr_bytes);
            if hdrs.status == 0 {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                return Err(ApiError::io(format!(
                    "HTTPS HEAD probe failed for {}: {stderr}",
                    parsed.host
                )));
            }

            if is_redirect_status(hdrs.status) {
                if hop >= MAX_REDIRECT_HOPS {
                    return Err(ApiError::validation("Exceeded maximum HTTP redirects"));
                }
                let loc = hdrs
                    .location
                    .as_deref()
                    .ok_or_else(|| ApiError::io("HTTP redirect missing Location header"))?;
                current_url = resolve_redirect_url(&parsed, loc)?;
                continue;
            }

            // If server rejected HEAD (405/403/501) or omitted Content-Length/Accept-Ranges,
            // fall back to a 1-byte `Range: bytes=0-0` GET probe.
            if matches!(hdrs.status, 403 | 405 | 501)
                || (hdrs.content_length.is_none() && !hdrs.accept_ranges)
            {
                let range_hdr = TempHeaderFile::create();
                let r_args = build_curl_base_args(
                    &current_url,
                    "GET",
                    &[("Range", "bytes=0-0")],
                    timeout_ms,
                    range_hdr.path(),
                )?;
                let mut child = spawn_curl(&r_args)?;
                if let Some(mut out) = child.stdout.take() {
                    let mut drain = [0u8; 1024];
                    let _ = out.read(&mut drain);
                }
                let _ = child.kill();
                let _ = child.wait();

                let r_bytes = std::fs::read(range_hdr.path()).unwrap_or_default();
                let r_hdrs = parse_http_headers(&r_bytes);
                if r_hdrs.status == 206 {
                    let total = r_hdrs
                        .content_range
                        .as_deref()
                        .and_then(parse_content_range_total)
                        .or(r_hdrs.content_length);
                    return Ok(LinuxHeadProbe {
                        final_url: current_url,
                        status: r_hdrs.status,
                        content_length: total,
                        accept_ranges: true,
                        etag: r_hdrs.etag.or(hdrs.etag),
                    });
                }
            }

            return Ok(LinuxHeadProbe {
                final_url: current_url,
                status: hdrs.status,
                content_length: hdrs.content_length,
                accept_ranges: hdrs.accept_ranges,
                etag: hdrs.etag,
            });
        }

        Err(ApiError::validation("Exceeded maximum HTTP redirects"))
    }

    pub fn https_stream_range(
        url: &str,
        range: Option<(u64, u64)>,
        extra_headers: &[(&str, &str)],
        max_bytes: u64,
        timeout_ms: u32,
        cancel: &AtomicBool,
        on_chunk: &mut dyn FnMut(&[u8]) -> ApiResult<()>,
    ) -> ApiResult<(u16, u64)> {
        let cap = max_bytes.max(1024);
        let range_val = range.map(|(start, end)| format!("bytes={start}-{end}"));
        let mut current_url = url.trim().to_string();
        let mut active_headers: Vec<(&str, &str)> = extra_headers.to_vec();

        for hop in 0..=MAX_REDIRECT_HOPS {
            if cancel.load(Ordering::Relaxed) {
                return Err(ApiError::io("Download cancelled"));
            }
            let parsed = validate_https_url(&current_url)?;
            validate_resolved_host(&parsed.host, parsed.port)?;

            let mut hop_headers = active_headers.clone();
            if let Some(ref rv) = range_val {
                hop_headers.push(("Range", rv.as_str()));
            }

            let hdr_file = TempHeaderFile::create();
            let args = build_curl_base_args(
                &current_url,
                "GET",
                &hop_headers,
                timeout_ms,
                hdr_file.path(),
            )?;
            let mut child = spawn_curl(&args)?;
            let mut stdout = child
                .stdout
                .take()
                .ok_or_else(|| ApiError::io("Failed to capture curl stdout"))?;
            let stderr = child.stderr.take();

            // Buffer the first read so we can inspect headers before emitting chunks on redirects.
            let mut total: u64 = 0;
            let mut buf = [0u8; 64 * 1024];
            let mut first_buf: Option<Vec<u8>> = None;
            let mut aborted_err: Option<ApiError> = None;

            loop {
                if cancel.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    aborted_err = Some(ApiError::io("Download cancelled"));
                    break;
                }
                let n = match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) => {
                        let _ = child.kill();
                        aborted_err = Some(ApiError::io(format!("HTTPS stream read failed: {e}")));
                        break;
                    }
                };

                // Inspect headers once the first body byte arrives; if this hop is a redirect,
                // do not feed the HTML redirect body into `on_chunk`.
                if first_buf.is_none() {
                    let hdr_bytes = std::fs::read(hdr_file.path()).unwrap_or_default();
                    let preview = parse_http_headers(&hdr_bytes);
                    if is_redirect_status(preview.status) {
                        first_buf = Some(Vec::new());
                        continue;
                    }
                    first_buf = Some(Vec::new());
                } else {
                    // Check if we're draining a redirect body
                    let hdr_bytes = std::fs::read(hdr_file.path()).unwrap_or_default();
                    let preview = parse_http_headers(&hdr_bytes);
                    if is_redirect_status(preview.status) {
                        continue;
                    }
                }

                total = total.saturating_add(n as u64);
                if total > cap {
                    let _ = child.kill();
                    aborted_err = Some(ApiError::validation(format!(
                        "Downloaded stream exceeded maximum allowed size ({cap} bytes)"
                    )));
                    break;
                }
                if let Err(e) = on_chunk(&buf[..n]) {
                    let _ = child.kill();
                    aborted_err = Some(e);
                    break;
                }
            }

            let status_exit = child
                .wait()
                .map_err(|e| ApiError::io(format!("Waiting for curl failed: {e}")))?;
            if let Some(err) = aborted_err {
                return Err(err);
            }

            let hdr_bytes = std::fs::read(hdr_file.path()).unwrap_or_default();
            let parsed_hdrs = parse_http_headers(&hdr_bytes);
            if parsed_hdrs.status == 0 {
                let err_msg = read_stderr_string(stderr);
                return Err(ApiError::io(format!(
                    "HTTPS transfer failed for {}: {}",
                    parsed.host,
                    if err_msg.is_empty() {
                        format!("curl exit {:?}", status_exit.code())
                    } else {
                        err_msg
                    }
                )));
            }

            if is_redirect_status(parsed_hdrs.status) {
                if hop >= MAX_REDIRECT_HOPS {
                    return Err(ApiError::validation("Exceeded maximum HTTP redirects"));
                }
                let loc = parsed_hdrs
                    .location
                    .as_deref()
                    .ok_or_else(|| ApiError::io("HTTP redirect missing Location header"))?;
                let next_url = resolve_redirect_url(&parsed, loc)?;
                let next_parsed = validate_https_url(&next_url)?;
                strip_sensitive_headers_if_cross_origin(
                    &parsed.host,
                    &next_parsed.host,
                    &mut active_headers,
                );
                current_url = next_url;
                continue;
            }

            if !status_exit.success() {
                let err_msg = read_stderr_string(stderr);
                return Err(ApiError::io(format!(
                    "HTTPS transfer failed (status {}): {err_msg}",
                    parsed_hdrs.status
                )));
            }

            return Ok((parsed_hdrs.status, total));
        }

        Err(ApiError::validation("Exceeded maximum HTTP redirects"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_http_headers_extracts_final_block_status_etag_range_and_location() {
        let raw = b"HTTP/1.1 302 Found\r\nLocation: https://objects.githubusercontent.com/file.zip\r\n\r\nHTTP/2 206\r\netag: \"abc123\"\r\naccept-ranges: bytes\r\ncontent-range: bytes 0-0/98765432\r\ncontent-length: 1\r\n\r\n";
        let hdrs = parse_http_headers(raw);
        assert_eq!(hdrs.status, 206);
        assert_eq!(hdrs.etag.as_deref(), Some("\"abc123\""));
        assert!(hdrs.accept_ranges);
        assert_eq!(hdrs.content_length, Some(1));
        assert_eq!(
            parse_content_range_total(hdrs.content_range.as_deref().unwrap()),
            Some(98_765_432)
        );
    }

    #[test]
    fn ssrf_ip_and_host_guards_block_private_local_and_mapped_ips() {
        assert!(is_forbidden_ip("127.0.0.1".parse().unwrap()));
        assert!(is_forbidden_ip("10.0.0.1".parse().unwrap()));
        assert!(is_forbidden_ip("172.16.5.2".parse().unwrap()));
        assert!(is_forbidden_ip("192.168.1.50".parse().unwrap()));
        assert!(is_forbidden_ip("169.254.169.254".parse().unwrap()));
        assert!(is_forbidden_ip("100.64.0.1".parse().unwrap()));
        assert!(is_forbidden_ip("::1".parse().unwrap()));
        assert!(is_forbidden_ip("fc00::1".parse().unwrap()));
        assert!(is_forbidden_ip("fe80::1".parse().unwrap()));
        assert!(is_forbidden_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(!is_forbidden_ip("140.82.113.4".parse().unwrap()));
        assert!(!is_forbidden_ip("2606:4700:4700::1111".parse().unwrap()));

        assert!(validate_public_host("localhost").is_err());
        assert!(validate_public_host("api.local").is_err());
        assert!(validate_public_host("2130706433").is_err());
        assert!(validate_public_host("0x7f000001").is_err());
        assert!(validate_public_host("api.github.com").is_ok());
    }

    #[test]
    fn redirect_resolver_blocks_downgrade_and_resolves_relative_paths() {
        let base = validate_https_url("https://api.github.com/repos/a/b/releases/latest").unwrap();
        assert!(resolve_redirect_url(&base, "http://evil.example.com/x").is_err());
        assert_eq!(
            resolve_redirect_url(&base, "/new/path?x=1").unwrap(),
            "https://api.github.com/new/path?x=1"
        );
        assert_eq!(
            resolve_redirect_url(&base, "//cdn.example.com/archive.zip").unwrap(),
            "https://cdn.example.com/archive.zip"
        );
    }

    #[test]
    fn parse_proc_meminfo_extracts_total_and_available_ram() {
        let sample = "\
MemTotal:       32864000 kB
MemFree:         4096000 kB
MemAvailable:   18432000 kB
Buffers:          512000 kB
Cached:          8192000 kB
";
        assert_eq!(parse_proc_meminfo_mb(sample), Some((32093, 18000)));

        let legacy_no_avail = "\
MemTotal:       16384000 kB
MemFree:         2048000 kB
Buffers:         1024000 kB
Cached:          3072000 kB
";
        assert_eq!(parse_proc_meminfo_mb(legacy_no_avail), Some((16000, 6000)));
    }

    #[test]
    fn steam_library_vdf_and_compat_command_builder_work() {
        let vdf = r#"
"libraryfolders"
{
    "0"
    {
        "path"      "/home/gamer/.local/share/Steam"
    }
    "1"
    {
        "path"      "/mnt/nvme/SteamLibrary"
    }
}
"#;
        let libs = parse_steam_library_folders_vdf(vdf);
        assert_eq!(libs.len(), 2);
        assert_eq!(libs[0], PathBuf::from("/home/gamer/.local/share/Steam"));
        assert_eq!(libs[1], PathBuf::from("/mnt/nvme/SteamLibrary"));

        let proton = WindowsCompatRuntime {
            kind: WindowsCompatKind::SteamProton,
            executable: PathBuf::from("/opt/proton/proton"),
            label: "GE-Proton9-20".to_string(),
            steam_root: Some(PathBuf::from("/home/gamer/.steam/steam")),
        };
        let (exe, args, env) = build_compat_command(
            &proton,
            Path::new("/games/gta6hust/bin/larp.exe"),
            &["--console".to_string(), "series-s".to_string()],
            Path::new("/games/gta6hust/.launcher/wineprefix"),
        );
        assert_eq!(exe, PathBuf::from("/opt/proton/proton"));
        assert_eq!(args[0], "run");
        assert!(args[1].ends_with("larp.exe"));
        assert_eq!(args[2], "--console");
        assert!(env.iter().any(|(k, _)| k == "STEAM_COMPAT_DATA_PATH"));
        assert!(env.iter().any(|(k, _)| k == "STEAM_COMPAT_CLIENT_INSTALL_PATH"));

        assert!(is_windows_executable_path(Path::new("/tmp/larp.exe")));
        assert!(!is_windows_executable_path(Path::new("/tmp/larp")));
    }

    #[test]
    fn discord_ipc_candidates_always_include_tmp_slots() {
        let cands = discord_ipc_socket_candidates();
        assert!(cands.iter().any(|p| p == Path::new("/tmp/discord-ipc-0")));
        assert!(cands.iter().any(|p| p == Path::new("/tmp/discord-ipc-9")));
    }
}
