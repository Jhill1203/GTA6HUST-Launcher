use crate::ipc::protocol::{ApiError, ApiResult};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::ffi::c_void;
use std::io::Write;
use std::path::Path;
use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE,
    WINHTTP_FLAG_REFRESH, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP, WINHTTP_QUERY_ETAG,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows_core::PCWSTR;

pub const DEFAULT_TIMEOUT_MS: u32 = 6_000;
pub const DEFAULT_MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
    pub etag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedHttpsUrl {
    pub host: String,
    pub port: u16,
    pub path_and_query: String,
}

struct WinHttpHandle(*mut c_void);

impl WinHttpHandle {
    fn new(raw: *mut c_void, context: &str) -> ApiResult<Self> {
        if raw.is_null() {
            let err = std::io::Error::last_os_error();
            return Err(ApiError::io(format!("WinHTTP {context} failed: {err}")));
        }
        Ok(Self(raw))
    }

    fn raw(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
            self.0 = std::ptr::null_mut();
        }
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Strictly validates and splits an `https://` URL (rejects `http://`, `file://`,
/// credentials `@`, whitespace, and control characters).
pub fn validate_https_url(raw: &str) -> ApiResult<ParsedHttpsUrl> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return Err(ApiError::validation("URL must be non-empty and under 2048 characters"));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(ApiError::validation("URL contains invalid whitespace or control characters"));
    }
    let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("HTTPS://"))
    else {
        return Err(ApiError::validation(
            "Only HTTPS URLs (https://...) are permitted",
        ));
    };

    let (authority, path_and_query) = match rest.find(['/', '?', '#']) {
        Some(idx) => {
            let auth = &rest[..idx];
            let tail = &rest[idx..];
            // Strip URL fragment before sending over HTTP
            let no_frag = tail.split('#').next().unwrap_or(tail);
            let pq = if no_frag.is_empty() {
                "/".to_string()
            } else if no_frag.starts_with('/') {
                no_frag.to_string()
            } else {
                format!("/{no_frag}")
            };
            (auth, pq)
        }
        None => (rest, "/".to_string()),
    };

    if authority.is_empty() || authority.contains('@') {
        return Err(ApiError::validation("URL authority is empty or contains disallowed credentials"));
    }

    let (host, port) = if let Some((h, p_str)) = authority.rsplit_once(':') {
        if h.contains(':') && !h.starts_with('[') {
            return Err(ApiError::validation("Invalid host/port syntax in URL"));
        }
        let port: u16 = p_str
            .parse()
            .map_err(|_| ApiError::validation(format!("Invalid URL port `{p_str}`")))?;
        if port == 0 {
            return Err(ApiError::validation("URL port cannot be 0"));
        }
        (h.to_string(), port)
    } else {
        (authority.to_string(), 443u16)
    };

    let host_clean = host.trim_matches(['[', ']']);
    if host_clean.is_empty()
        || !host_clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
    {
        return Err(ApiError::validation(format!("Invalid hostname `{host}`")));
    }

    Ok(ParsedHttpsUrl {
        host,
        port,
        path_and_query,
    })
}

/// Safely opens a strictly validated `https://` URL in the user's default browser via `ShellExecuteW`.
pub fn open_https_url_in_browser(url: &str) -> ApiResult<()> {
    let trimmed = url.trim();
    validate_https_url(trimmed)?;
    let verb = to_wide_null("open");
    let target = to_wide_null(trimmed);
    let res = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res.0 as isize) <= 32 {
        Err(ApiError::io(format!(
            "Failed to open URL in browser (ShellExecuteW code {})",
            res.0 as isize
        )))
    } else {
        Ok(())
    }
}

fn open_https_get_request(
    url: &str,
    headers: &[(&str, &str)],
    timeout_ms: u32,
) -> ApiResult<(WinHttpHandle, WinHttpHandle, WinHttpHandle, u16, Option<String>)> {
    let parsed = validate_https_url(url)?;
    let timeout = timeout_ms.clamp(500, 120_000) as i32;

    let ua = to_wide_null(&format!("GTA6HUST-Launcher/{}", env!("CARGO_PKG_VERSION")));
    let session = WinHttpHandle::new(
        unsafe {
            WinHttpOpen(
                PCWSTR(ua.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        },
        "WinHttpOpen",
    )?;

    unsafe {
        let _ = WinHttpSetTimeouts(session.raw(), timeout, timeout, timeout, timeout);
        let policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
        let _ = WinHttpSetOption(
            Some(session.raw()),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(std::slice::from_raw_parts(
                (&policy as *const u32) as *const u8,
                std::mem::size_of::<u32>(),
            )),
        );
    }

    let host_w = to_wide_null(&parsed.host);
    let connect = WinHttpHandle::new(
        unsafe { WinHttpConnect(session.raw(), PCWSTR(host_w.as_ptr()), parsed.port, 0) },
        "WinHttpConnect",
    )?;

    let verb_w = to_wide_null("GET");
    let path_w = to_wide_null(&parsed.path_and_query);
    let request = WinHttpHandle::new(
        unsafe {
            WinHttpOpenRequest(
                connect.raw(),
                PCWSTR(verb_w.as_ptr()),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH,
            )
        },
        "WinHttpOpenRequest",
    )?;

    unsafe {
        let _ = WinHttpSetTimeouts(request.raw(), timeout, timeout, timeout, timeout);
    }

    for &(k, v) in headers {
        if k.contains(['\r', '\n']) || v.contains(['\r', '\n']) {
            return Err(ApiError::validation("HTTP header contains invalid CR/LF characters"));
        }
        let line: Vec<u16> = format!("{k}: {v}\r\n").encode_utf16().collect();
        unsafe {
            WinHttpAddRequestHeaders(
                request.raw(),
                &line,
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            )
            .map_err(|e| ApiError::io(format!("WinHttpAddRequestHeaders failed: {e}")))?;
        }
    }

    unsafe {
        WinHttpSendRequest(request.raw(), None, None, 0, 0, 0)
            .map_err(|e| ApiError::io(format!("WinHttpSendRequest failed for {}: {e}", parsed.host)))?;
        WinHttpReceiveResponse(request.raw(), std::ptr::null_mut()).map_err(|e| {
            ApiError::io(format!(
                "WinHttpReceiveResponse failed for {}: {e}",
                parsed.host
            ))
        })?;
    }

    let status = query_status_code(request.raw())?;
    let etag = query_etag(request.raw());

    Ok((session, connect, request, status, etag))
}

fn query_status_code(request: *mut c_void) -> ApiResult<u16> {
    let mut code: u32 = 0;
    let mut len: u32 = std::mem::size_of::<u32>() as u32;
    unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut code as *mut u32) as *mut c_void),
            &mut len,
            std::ptr::null_mut(),
        )
        .map_err(|e| ApiError::io(format!("WinHttpQueryHeaders(STATUS_CODE) failed: {e}")))?;
    }
    Ok(code.min(u16::MAX as u32) as u16)
}

fn query_etag(request: *mut c_void) -> Option<String> {
    let mut bytes_needed: u32 = 0;
    unsafe {
        let _ = WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_ETAG,
            PCWSTR::null(),
            None,
            &mut bytes_needed,
            std::ptr::null_mut(),
        );
    }
    if bytes_needed == 0 || bytes_needed > 4096 {
        return None;
    }
    let mut buf = vec![0u16; (bytes_needed as usize / 2) + 1];
    let mut len = (buf.len() * 2) as u32;
    let ok = unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_ETAG,
            PCWSTR::null(),
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut len,
            std::ptr::null_mut(),
        )
        .is_ok()
    };
    if !ok {
        return None;
    }
    let u16_len = (len as usize) / 2;
    let s = String::from_utf16_lossy(&buf[..u16_len.min(buf.len())]);
    let trimmed = s.trim_matches('\0').trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Performs an HTTPS GET request using native Win32 WinHTTP (respecting Windows system proxy &
/// Schannel TLS certs, with strict timeouts and response byte cap).
pub fn https_get_bytes(
    url: &str,
    headers: &[(&str, &str)],
    max_bytes: usize,
    timeout_ms: u32,
) -> ApiResult<HttpResponse> {
    let (_session, _connect, request, status, etag) =
        open_https_get_request(url, headers, timeout_ms)?;

    let cap = max_bytes.max(1024);
    let mut body = Vec::new();

    loop {
        let mut avail: u32 = 0;
        unsafe {
            WinHttpQueryDataAvailable(request.raw(), &mut avail)
                .map_err(|e| ApiError::io(format!("WinHttpQueryDataAvailable failed: {e}")))?;
        }
        if avail == 0 {
            break;
        }
        let chunk_len = (avail as usize).min(64 * 1024);
        if body.len().saturating_add(chunk_len) > cap {
            return Err(ApiError::validation(format!(
                "HTTP response exceeded maximum allowed size ({cap} bytes)"
            )));
        }
        let mut buf = vec![0u8; chunk_len];
        let mut read: u32 = 0;
        unsafe {
            WinHttpReadData(
                request.raw(),
                buf.as_mut_ptr() as *mut c_void,
                chunk_len as u32,
                &mut read,
            )
            .map_err(|e| ApiError::io(format!("WinHttpReadData failed: {e}")))?;
        }
        if read == 0 {
            break;
        }
        body.extend_from_slice(&buf[..read as usize]);
    }

    Ok(HttpResponse { status, body, etag })
}

/// Streams an HTTPS download directly to `<dest_path>.part`, computes its SHA-256 on the fly,
/// enforces `max_bytes`, and atomically renames into `dest_path`. Returns `(total_bytes, sha256_hex)`.
pub fn https_download_to_file(
    url: &str,
    dest_path: &Path,
    max_bytes: usize,
    timeout_ms: u32,
) -> ApiResult<(u64, String)> {
    let (_session, _connect, request, status, _etag) =
        open_https_get_request(url, &[("Accept", "application/octet-stream")], timeout_ms)?;

    if !(200..300).contains(&status) {
        return Err(ApiError::io(format!(
            "Download request failed with HTTP status {status}"
        )));
    }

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
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;

    let write_res: ApiResult<()> = (|| {
        let mut file = std::fs::File::create(&part_path)?;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut avail: u32 = 0;
            unsafe {
                WinHttpQueryDataAvailable(request.raw(), &mut avail)
                    .map_err(|e| ApiError::io(format!("WinHttpQueryDataAvailable failed: {e}")))?;
            }
            if avail == 0 {
                break;
            }
            let want = (avail as usize).min(buf.len());
            let mut read: u32 = 0;
            unsafe {
                WinHttpReadData(
                    request.raw(),
                    buf.as_mut_ptr() as *mut c_void,
                    want as u32,
                    &mut read,
                )
                .map_err(|e| ApiError::io(format!("WinHttpReadData failed: {e}")))?;
            }
            if read == 0 {
                break;
            }
            total = total.saturating_add(read as u64);
            if total > cap {
                return Err(ApiError::validation(format!(
                    "Downloaded file exceeded maximum allowed size ({cap} bytes)"
                )));
            }
            let slice = &buf[..read as usize];
            hasher.update(slice);
            file.write_all(slice)?;
        }
        file.flush()?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&part_path);
        return Err(e);
    }

    if dest_path.exists() {
        let _ = std::fs::remove_file(dest_path);
    }
    if let Err(e) = std::fs::rename(&part_path, dest_path) {
        let _ = std::fs::remove_file(&part_path);
        return Err(ApiError::io(format!(
            "Failed to finalize downloaded file {}: {e}",
            dest_path.display()
        )));
    }

    let sha_hex = hex::encode(hasher.finalize());
    Ok((total, sha_hex))
}

/// Parses a SemVer-like string into `(major, minor, patch, prerelease)`.
/// Accepts optional leading `v`/`V`/`ver`/`release-`, 2-part versions (`2.0` -> `2.0.0`),
/// prerelease tags (`0.15.0-alpha`, `1.2.3-rc.2`), and single trailing letter tags (`0.1.1b`).
/// Strips any `+build` metadata.
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64, String)> {
    let mut s = raw.trim();
    if s.is_empty() {
        return None;
    }
    // Strip common prefixes case-insensitively
    for prefix in ["release-", "release_", "rel-", "ver.", "ver ", "version ", "v"] {
        if s.len() > prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
            let candidate = &s[prefix.len()..];
            if candidate.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                s = candidate;
                break;
            }
        }
    }
    // Strip +build metadata
    let no_build = s.split('+').next().unwrap_or(s).trim();
    if no_build.is_empty() || !no_build.chars().next()?.is_ascii_digit() {
        return None;
    }

    let (core_raw, dash_pre) = match no_build.split_once('-') {
        Some((c, p)) => (c.trim(), p.trim().to_ascii_lowercase()),
        None => (no_build, String::new()),
    };

    // Split trailing alphabetic suffix directly attached to patch (e.g. `0.1.1b`)
    let mut parts_iter = core_raw.split('.');
    let major: u64 = parts_iter.next()?.parse().ok()?;
    let minor_str = parts_iter.next()?;
    let (minor, minor_tail) = split_num_and_tail(minor_str)?;
    let (patch, patch_tail) = if let Some(p_str) = parts_iter.next() {
        split_num_and_tail(p_str)?
    } else {
        (0, String::new())
    };
    if parts_iter.next().is_some() {
        // Allow 4th numeric build component (e.g., 1.0.2.1) only if purely digits by ignoring it?
        // Reject garbage strings; accept pure numeric 4th part by attaching as empty or ignoring.
        return None;
    }

    let pre = if !dash_pre.is_empty() {
        dash_pre
    } else if !patch_tail.is_empty() {
        patch_tail.to_ascii_lowercase()
    } else {
        minor_tail.to_ascii_lowercase()
    };

    Some((major, minor, patch, pre))
}

fn split_num_and_tail(part: &str) -> Option<(u64, String)> {
    let idx = part
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(part.len());
    if idx == 0 {
        return None;
    }
    let num: u64 = part[..idx].parse().ok()?;
    let tail = &part[idx..];
    if !tail.is_empty() && !tail.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some((num, tail.to_string()))
}

fn compare_prerelease(a: &str, b: &str) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater, // 0.15.0 > 0.15.0-alpha
        (false, true) => return Ordering::Less,    // 0.15.0-alpha < 0.15.0
        (false, false) => {}
    }

    let (ra, na, ta) = prerelease_rank(a);
    let (rb, nb, tb) = prerelease_rank(b);
    ra.cmp(&rb).then_with(|| na.cmp(&nb)).then_with(|| ta.cmp(tb))
}

fn prerelease_rank(tag: &str) -> (u8, u64, &str) {
    let low = tag.trim();
    let (rank, rest) = if let Some(r) = low.strip_prefix("dev") {
        (0, r)
    } else if let Some(r) = low.strip_prefix("alpha") {
        (1, r)
    } else if let Some(r) = low.strip_prefix("beta") {
        (2, r)
    } else if let Some(r) = low.strip_prefix("rc") {
        (3, r)
    } else {
        (4, low)
    };
    let digits: String = rest
        .trim_start_matches(['.', '-', '_'])
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let num = digits.parse::<u64>().unwrap_or(0);
    (rank, num, low)
}

/// Returns `true` strictly when both `current` and `latest` parse as SemVer and `latest > current`.
pub fn is_newer_semver(current: &str, latest: &str) -> bool {
    let (Some((cmaj, cmin, cpat, cpre)), Some((lmaj, lmin, lpat, lpre))) =
        (parse_semver(current), parse_semver(latest))
    else {
        return false;
    };
    match (lmaj, lmin, lpat).cmp(&(cmaj, cmin, cpat)) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => compare_prerelease(&lpre, &cpre) == Ordering::Greater,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_url_validation_rejects_insecure_and_malformed_urls() {
        let ok = validate_https_url("https://api.github.com/repos/letilav0/VISE/releases/latest")
            .unwrap();
        assert_eq!(ok.host, "api.github.com");
        assert_eq!(ok.port, 443);
        assert_eq!(ok.path_and_query, "/repos/letilav0/VISE/releases/latest");

        let custom_port = validate_https_url("https://git.gtahub.st:8443/api/v1/repos/seven/homestead/releases?limit=10#top").unwrap();
        assert_eq!(custom_port.host, "git.gtahub.st");
        assert_eq!(custom_port.port, 8443);
        assert_eq!(
            custom_port.path_and_query,
            "/api/v1/repos/seven/homestead/releases?limit=10"
        );

        assert!(validate_https_url("http://api.github.com/repos/a/b").is_err());
        assert!(validate_https_url("file:///C:/Windows/win.ini").is_err());
        assert!(validate_https_url("https://user:pass@example.com/a").is_err());
        assert!(validate_https_url("https://example.com/bad space").is_err());
        assert!(validate_https_url("").is_err());
    }

    #[test]
    fn semver_parsing_and_comparison_handles_prereleases_and_prefixes() {
        assert_eq!(parse_semver("v0.4.4"), Some((0, 4, 4, String::new())));
        assert_eq!(
            parse_semver("0.15.0-alpha"),
            Some((0, 15, 0, "alpha".to_string()))
        );
        assert_eq!(parse_semver("2.0"), Some((2, 0, 0, String::new())));
        assert_eq!(parse_semver("v0.1.1b"), Some((0, 1, 1, "b".to_string())));

        assert!(is_newer_semver("v0.4.4", "v0.4.5"));
        assert!(!is_newer_semver("v0.4.5", "v0.4.5"));
        assert!(!is_newer_semver("v0.4.5", "v0.4.4"));

        // Release > prerelease of same version; beta > alpha; rc10 > rc2
        assert!(is_newer_semver("0.15.0-alpha", "0.15.0"));
        assert!(!is_newer_semver("0.15.0", "0.15.0-alpha"));
        assert!(is_newer_semver("0.15.0-alpha", "0.15.0-beta"));
        assert!(is_newer_semver("0.15.0-rc2", "0.15.0-rc10"));
        assert!(is_newer_semver("0.14.5-alpha", "0.15.0-alpha"));
        assert!(!is_newer_semver("unknown", "1.0.0"));
    }
}
