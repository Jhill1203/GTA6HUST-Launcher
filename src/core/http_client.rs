use crate::ipc::protocol::{ApiError, ApiResult};
#[cfg(windows)]
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::path::Path;
use std::sync::atomic::AtomicBool;
#[cfg(windows)]
use std::sync::atomic::Ordering as AtomicOrdering;
#[cfg(windows)]
use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE,
    WINHTTP_ENABLE_SSL_REVOCATION, WINHTTP_FLAG_REFRESH, WINHTTP_FLAG_SECURE,
    WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
    WINHTTP_OPTION_ENABLE_FEATURE, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_OPTION_SECURE_PROTOCOLS,
    WINHTTP_QUERY_ACCEPT_RANGES, WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_CONTENT_RANGE,
    WINHTTP_QUERY_ETAG, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION,
    WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts,
};
#[cfg(windows)]
use windows::Win32::UI::Shell::ShellExecuteW;
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
#[cfg(windows)]
use windows_core::PCWSTR;

pub const DEFAULT_TIMEOUT_MS: u32 = 6_000;
pub const DOWNLOAD_TIMEOUT_MS: u32 = 30_000;
pub const DEFAULT_MAX_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_ARCHIVE_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_REDIRECT_HOPS: usize = 5;

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
    pub etag: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HeadProbe {
    pub final_url: String,
    pub status: u16,
    pub content_length: Option<u64>,
    pub accept_ranges: bool,
    pub etag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedHttpsUrl {
    pub host: String,
    pub port: u16,
    pub path_and_query: String,
}

#[cfg(windows)]
struct WinHttpHandle(*mut c_void);

#[cfg(windows)]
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

#[cfg(windows)]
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

#[cfg(windows)]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Returns `true` if `ip` belongs to a loopback, private (RFC 1918), link-local,
/// CGNAT (100.64/10), ULA (fc00::/7), unspecified, multicast, documentation, or
/// reserved range (including IPv4-mapped / IPv4-compatible / 6to4 / NAT64 IPv6).
pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_ipv4(v4),
        IpAddr::V6(v6) => is_forbidden_ipv6(v6),
    }
}

fn is_forbidden_ipv4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_unspecified()
        || o[0] == 0 // 0.0.0.0/8 ("this network")
        || v4.is_loopback() // 127.0.0.0/8
        || v4.is_private() // 10/8, 172.16/12, 192.168/16
        || v4.is_link_local() // 169.254.0.0/16
        || v4.is_broadcast() // 255.255.255.255
        || v4.is_multicast() // 224.0.0.0/4
        || (o[0] == 100 && (o[1] & 0xC0) == 64) // 100.64.0.0/10 CGNAT
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0.0/24 IETF protocol
        || (o[0] == 192 && o[1] == 0 && o[2] == 2) // 192.0.2.0/24 TEST-NET-1
        || (o[0] == 198 && (o[1] & 0xFE) == 18) // 198.18.0.0/15 benchmarking
        || (o[0] == 198 && o[1] == 51 && o[2] == 100) // 198.51.100.0/24 TEST-NET-2
        || (o[0] == 203 && o[1] == 0 && o[2] == 113) // 203.0.113.0/24 TEST-NET-3
        || o[0] >= 240 // 240.0.0.0/4 reserved
}

fn is_forbidden_ipv6(v6: Ipv6Addr) -> bool {
    if v6.is_unspecified() || v6.is_loopback() || v6.is_multicast() {
        return true;
    }
    let seg = v6.segments();
    // Unique local (fc00::/7)
    if (seg[0] & 0xfe00) == 0xfc00 {
        return true;
    }
    // Link-local unicast (fe80::/10) & deprecated site-local (fec0::/10)
    if (seg[0] & 0xffc0) == 0xfe80 || (seg[0] & 0xffc0) == 0xfec0 {
        return true;
    }
    // Documentation prefix (2001:db8::/32)
    if seg[0] == 0x2001 && seg[1] == 0x0db8 {
        return true;
    }
    // IPv4-mapped IPv6 (::ffff:a.b.c.d)
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return is_forbidden_ipv4(mapped);
    }
    // Deprecated IPv4-compatible IPv6 (::a.b.c.d)
    if seg[0] == 0 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0 && seg[4] == 0 && seg[5] == 0 {
        let embedded = Ipv4Addr::new(
            (seg[6] >> 8) as u8,
            (seg[6] & 0xff) as u8,
            (seg[7] >> 8) as u8,
            (seg[7] & 0xff) as u8,
        );
        return is_forbidden_ipv4(embedded);
    }
    // 6to4 (2002::/16) embedding an IPv4 address
    if seg[0] == 0x2002 {
        let embedded = Ipv4Addr::new(
            (seg[1] >> 8) as u8,
            (seg[1] & 0xff) as u8,
            (seg[2] >> 8) as u8,
            (seg[2] & 0xff) as u8,
        );
        if is_forbidden_ipv4(embedded) {
            return true;
        }
    }
    // NAT64 well-known prefix (64:ff9b::/96)
    if seg[0] == 0x0064
        && seg[1] == 0xff9b
        && seg[2] == 0
        && seg[3] == 0
        && seg[4] == 0
        && seg[5] == 0
    {
        let embedded = Ipv4Addr::new(
            (seg[6] >> 8) as u8,
            (seg[6] & 0xff) as u8,
            (seg[7] >> 8) as u8,
            (seg[7] & 0xff) as u8,
        );
        if is_forbidden_ipv4(embedded) {
            return true;
        }
    }
    false
}

/// Pure syntactic host check (zero DNS/network I/O) enforcing SSRF protection.
pub fn validate_public_host(raw_host: &str) -> ApiResult<()> {
    let trimmed = raw_host.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed.len() > 253 {
        return Err(ApiError::validation(format!("Invalid hostname `{raw_host}`")));
    }

    // Handle bracketed IPv6 literal `[...]`
    if trimmed.starts_with('[') || trimmed.ends_with(']') || trimmed.contains(':') {
        let inner = trimmed
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(trimmed);
        let v6: Ipv6Addr = inner.parse().map_err(|_| {
            ApiError::validation(format!("Invalid IPv6 host literal `{raw_host}`"))
        })?;
        if is_forbidden_ipv6(v6) {
            return Err(ApiError::validation(format!(
                "Blocked non-public IPv6 address `{raw_host}` (SSRF guard)"
            )));
        }
        return Ok(());
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower == "localhost"
        || lower == "ip6-localhost"
        || lower == "ip6-loopback"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
        || lower.ends_with(".home.arpa")
        || lower.ends_with(".lan")
    {
        return Err(ApiError::validation(format!(
            "Blocked local/internal host `{raw_host}` (SSRF guard)"
        )));
    }

    // Standard dotted IPv4 literal
    if let Ok(v4) = lower.parse::<Ipv4Addr>() {
        if is_forbidden_ipv4(v4) {
            return Err(ApiError::validation(format!(
                "Blocked private/local IPv4 address `{raw_host}` (SSRF guard)"
            )));
        }
        return Ok(());
    }

    // Reject single-label hosts (intranet names, decimal/hex integer IPs like `2130706433` or `0x7f000001`)
    if !lower.contains('.') {
        return Err(ApiError::validation(format!(
            "Blocked single-label or obfuscated host `{raw_host}` (SSRF guard)"
        )));
    }

    // Reject obfuscated multi-part numeric/octal/hex IPv4 forms (e.g. `0177.0.0.1`, `127.1`, `0x7f.0.0.1`)
    let labels: Vec<&str> = lower.split('.').collect();
    if labels.iter().all(|l| is_numeric_or_hex_label(l)) {
        return Err(ApiError::validation(format!(
            "Blocked non-canonical numeric IP host `{raw_host}` (SSRF guard)"
        )));
    }

    for label in &labels {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(ApiError::validation(format!(
                "Invalid DNS hostname label in `{raw_host}`"
            )));
        }
    }

    Ok(())
}

fn is_numeric_or_hex_label(label: &str) -> bool {
    if label.is_empty() {
        return false;
    }
    if let Some(hex_part) = label.strip_prefix("0x") {
        !hex_part.is_empty() && hex_part.chars().all(|c| c.is_ascii_hexdigit())
    } else {
        label.chars().all(|c| c.is_ascii_digit())
    }
}

/// DNS-resolved SSRF guard run right before `WinHttpConnect` on every hop.
/// If local DNS resolves `host`, EVERY returned IP must be a public routable address.
pub fn validate_resolved_host(host: &str, port: u16) -> ApiResult<()> {
    let bare = host.trim_matches(['[', ']']);
    if let Ok(ip) = bare.parse::<IpAddr>() {
        if is_forbidden_ip(ip) {
            return Err(ApiError::validation(format!(
                "Blocked connection to non-public IP `{ip}` (SSRF guard)"
            )));
        }
        return Ok(());
    }
    if let Ok(addrs) = (bare, port).to_socket_addrs() {
        for sock in addrs {
            if is_forbidden_ip(sock.ip()) {
                return Err(ApiError::validation(format!(
                    "Blocked host `{host}` resolving to non-public IP `{}` (DNS SSRF guard)",
                    sock.ip()
                )));
            }
        }
    }
    Ok(())
}

/// Strictly validates and splits an `https://` URL:
/// - HTTPS scheme only (rejects `http://`, `file://`, `ftp://`, etc.)
/// - Port 443 only (rejects non-443 ports to block internal service SSRF)
/// - Rejects embedded credentials (`user:pass@host`), backslashes in authority, whitespace & control chars
/// - Enforces syntactic SSRF guard (rejects localhost, `.local`, private/loopback/link-local/CGNAT/ULA/IPv4-mapped IPv6)
pub fn validate_https_url(raw: &str) -> ApiResult<ParsedHttpsUrl> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return Err(ApiError::validation(
            "URL must be non-empty and under 2048 characters",
        ));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(ApiError::validation(
            "URL contains invalid whitespace or control characters",
        ));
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

    if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
        return Err(ApiError::validation(
            "URL authority is empty or contains disallowed credentials/characters",
        ));
    }

    let (host, port) = if authority.starts_with('[') {
        let Some(close_idx) = authority.find(']') else {
            return Err(ApiError::validation("Unterminated IPv6 host bracket in URL"));
        };
        let host_part = &authority[..=close_idx];
        let after = &authority[close_idx + 1..];
        let port = if after.is_empty() {
            443u16
        } else if let Some(p_str) = after.strip_prefix(':') {
            p_str
                .parse::<u16>()
                .map_err(|_| ApiError::validation(format!("Invalid URL port `{p_str}`")))?
        } else {
            return Err(ApiError::validation("Invalid IPv6 authority syntax in URL"));
        };
        (host_part.to_string(), port)
    } else if let Some((h, p_str)) = authority.rsplit_once(':') {
        if h.contains(':') {
            return Err(ApiError::validation("Invalid host/port syntax in URL"));
        }
        let port: u16 = p_str
            .parse()
            .map_err(|_| ApiError::validation(format!("Invalid URL port `{p_str}`")))?;
        (h.to_string(), port)
    } else {
        (authority.to_string(), 443u16)
    };

    if port != 443 {
        return Err(ApiError::validation(format!(
            "Only standard HTTPS port 443 is permitted (got port {port})"
        )));
    }

    validate_public_host(&host)?;

    Ok(ParsedHttpsUrl {
        host,
        port,
        path_and_query,
    })
}

/// Resolves an HTTP `Location` redirect target against `current` and strictly validates the result.
/// Rejects HTTPS->HTTP downgrades, non-HTTPS schemes, credentials, non-443 ports, and SSRF hosts.
pub fn resolve_redirect_url(current: &ParsedHttpsUrl, raw_location: &str) -> ApiResult<String> {
    let loc = raw_location.trim();
    if loc.is_empty() || loc.len() > 2048 {
        return Err(ApiError::validation("Empty or oversized HTTP redirect Location"));
    }
    if loc.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(ApiError::validation(
            "Redirect Location contains invalid whitespace or control characters",
        ));
    }

    let candidate = if loc.len() >= 8 && loc[..8].eq_ignore_ascii_case("https://") {
        loc.to_string()
    } else if loc.starts_with("//") {
        format!("https:{loc}")
    } else if loc.contains("://")
        || loc
            .split('/')
            .next()
            .is_some_and(|seg| seg.contains(':') && !seg.starts_with('['))
    {
        return Err(ApiError::validation(format!(
            "Blocked non-HTTPS redirect target `{loc}`"
        )));
    } else if loc.starts_with('/') {
        format!("https://{}{loc}", current.host)
    } else {
        let base_path = current
            .path_and_query
            .split('?')
            .next()
            .unwrap_or("/");
        let dir = match base_path.rfind('/') {
            Some(idx) => &base_path[..=idx],
            None => "/",
        };
        format!("https://{}{dir}{loc}", current.host)
    };

    // Re-validate every redirect hop through the exact same HTTPS + port 443 + SSRF guard!
    validate_https_url(&candidate)?;
    Ok(candidate)
}

/// Safely opens a strictly validated `https://` URL in the user's default browser
/// (Windows: `ShellExecuteW`, Linux: `xdg-open`).
#[cfg(windows)]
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

#[cfg(not(windows))]
pub fn open_https_url_in_browser(url: &str) -> ApiResult<()> {
    crate::core::linux_compat::http::open_https_url_in_browser(url)
}

#[cfg(windows)]
fn configure_hardened_session(session: *mut c_void, timeout_ms: u32) -> ApiResult<()> {
    let timeout = timeout_ms.clamp(500, 120_000) as i32;
    unsafe {
        let _ = WinHttpSetTimeouts(session, timeout, timeout, timeout, timeout);

        // Enforce TLS 1.2 / 1.3 ONLY (disables SSLv2, SSLv3, TLS 1.0, TLS 1.1).
        let tls_12_13: u32 =
            WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3;
        if WinHttpSetOption(
            Some(session as *const c_void),
            WINHTTP_OPTION_SECURE_PROTOCOLS,
            Some(&tls_12_13.to_ne_bytes()),
        )
        .is_err()
        {
            // Older Windows 10 builds reject TLS 1.3 flag; fall back strictly to TLS 1.2 only.
            let tls_12_only: u32 = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
            WinHttpSetOption(
                Some(session as *const c_void),
                WINHTTP_OPTION_SECURE_PROTOCOLS,
                Some(&tls_12_only.to_ne_bytes()),
            )
            .map_err(|e| ApiError::io(format!("Failed enforcing TLS 1.2+ in WinHTTP: {e}")))?;
        }

        // Disable automatic redirects so EVERY redirect hop is manually verified (HTTPS-only,
        // port 443, SSRF host & DNS IP checks, max 5 hops).
        let policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        WinHttpSetOption(
            Some(session as *const c_void),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&policy.to_ne_bytes()),
        )
        .map_err(|e| ApiError::io(format!("Failed setting WinHTTP redirect policy: {e}")))?;
    }
    Ok(())
}

#[cfg(windows)]
fn configure_hardened_request(request: *mut c_void, timeout_ms: u32) {
    let timeout = timeout_ms.clamp(500, 120_000) as i32;
    unsafe {
        let _ = WinHttpSetTimeouts(request, timeout, timeout, timeout, timeout);
        // Enable SSL certificate revocation checking (CRL/OCSP). NEVER set SECURITY_FLAG_IGNORE_*.
        let rev_flag: u32 = WINHTTP_ENABLE_SSL_REVOCATION;
        let _ = WinHttpSetOption(
            Some(request as *const c_void),
            WINHTTP_OPTION_ENABLE_FEATURE,
            Some(&rev_flag.to_ne_bytes()),
        );
    }
}

#[cfg(windows)]
fn is_redirect_status(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

#[cfg(windows)]
fn header_safe_across_origin(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    !matches!(low.as_str(), "authorization" | "cookie" | "proxy-authorization")
}

#[cfg(windows)]
struct OpenedHttpRequest {
    _session: WinHttpHandle,
    _connect: WinHttpHandle,
    request: WinHttpHandle,
    final_url: String,
    status: u16,
    etag: Option<String>,
}

#[cfg(windows)]
fn open_https_request_with_redirects(
    method: &str,
    initial_url: &str,
    headers: &[(&str, &str)],
    timeout_ms: u32,
    cancel: Option<&AtomicBool>,
) -> ApiResult<OpenedHttpRequest> {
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
    configure_hardened_session(session.raw(), timeout_ms)?;

    let initial_parsed = validate_https_url(initial_url)?;
    let initial_host = initial_parsed.host.to_ascii_lowercase();
    let mut current_url = initial_url.trim().to_string();

    for hop in 0..=MAX_REDIRECT_HOPS {
        if cancel.is_some_and(|c| c.load(AtomicOrdering::Relaxed)) {
            return Err(ApiError::io("Download cancelled"));
        }

        let parsed = validate_https_url(&current_url)?;
        validate_resolved_host(&parsed.host, parsed.port)?;

        let host_w = to_wide_null(&parsed.host);
        let connect = WinHttpHandle::new(
            unsafe { WinHttpConnect(session.raw(), PCWSTR(host_w.as_ptr()), parsed.port, 0) },
            "WinHttpConnect",
        )?;

        let verb_w = to_wide_null(method);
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

        configure_hardened_request(request.raw(), timeout_ms);

        let same_origin = parsed.host.eq_ignore_ascii_case(&initial_host);
        for &(k, v) in headers {
            if !same_origin && !header_safe_across_origin(k) {
                continue;
            }
            if k.contains(['\r', '\n']) || v.contains(['\r', '\n']) {
                return Err(ApiError::validation(
                    "HTTP header contains invalid CR/LF characters",
                ));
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
            WinHttpSendRequest(request.raw(), None, None, 0, 0, 0).map_err(|e| {
                ApiError::io(format!(
                    "WinHttpSendRequest failed for {}: {e}",
                    parsed.host
                ))
            })?;
            WinHttpReceiveResponse(request.raw(), std::ptr::null_mut()).map_err(|e| {
                ApiError::io(format!(
                    "WinHttpReceiveResponse failed for {}: {e}",
                    parsed.host
                ))
            })?;
        }

        let status = query_status_code(request.raw())?;
        if is_redirect_status(status) {
            if hop >= MAX_REDIRECT_HOPS {
                return Err(ApiError::validation(format!(
                    "Exceeded maximum HTTP redirect hops ({MAX_REDIRECT_HOPS})"
                )));
            }
            let Some(loc) = query_string_header(request.raw(), WINHTTP_QUERY_LOCATION) else {
                return Err(ApiError::io(format!(
                    "HTTP {status} redirect missing Location header"
                )));
            };
            current_url = resolve_redirect_url(&parsed, &loc)?;
            continue;
        }

        let etag = query_string_header(request.raw(), WINHTTP_QUERY_ETAG);
        return Ok(OpenedHttpRequest {
            _session: session,
            _connect: connect,
            request,
            final_url: current_url,
            status,
            etag,
        });
    }

    Err(ApiError::validation(format!(
        "Exceeded maximum HTTP redirect hops ({MAX_REDIRECT_HOPS})"
    )))
}

#[cfg(windows)]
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

#[cfg(windows)]
fn query_string_header(request: *mut c_void, query_flag: u32) -> Option<String> {
    let mut bytes_needed: u32 = 0;
    unsafe {
        let _ = WinHttpQueryHeaders(
            request,
            query_flag,
            PCWSTR::null(),
            None,
            &mut bytes_needed,
            std::ptr::null_mut(),
        );
    }
    if bytes_needed == 0 || bytes_needed > 8192 {
        return None;
    }
    let mut buf = vec![0u16; (bytes_needed as usize / 2) + 1];
    let mut len = (buf.len() * 2) as u32;
    let ok = unsafe {
        WinHttpQueryHeaders(
            request,
            query_flag,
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

/// Parses `Content-Range: bytes 0-0/123456` -> `Some(123456)`.
pub fn parse_content_range_total(header: &str) -> Option<u64> {
    let trimmed = header.trim();
    let (_, total_str) = trimmed.rsplit_once('/')?;
    let total_str = total_str.trim();
    if total_str == "*" || total_str.is_empty() {
        return None;
    }
    total_str.parse::<u64>().ok()
}

/// Probes an HTTPS download URL using `HEAD` (and falls back to a 1-byte `Range: bytes=0-0`
/// request if `HEAD` is unsupported or omits `Content-Length`/`Accept-Ranges`).
/// Resolves validated HTTPS redirects so subsequent parallel range workers hit the final URL.
#[cfg(windows)]
pub fn https_probe_download(
    url: &str,
    timeout_ms: u32,
    cancel: Option<&AtomicBool>,
) -> ApiResult<HeadProbe> {
    let mut head_probe = match open_https_request_with_redirects(
        "HEAD",
        url,
        &[("Accept", "*/*")],
        timeout_ms,
        cancel,
    ) {
        Ok(opened) => {
            let content_length = query_string_header(opened.request.raw(), WINHTTP_QUERY_CONTENT_LENGTH)
                .and_then(|s| s.parse::<u64>().ok());
            let accept_ranges = query_string_header(opened.request.raw(), WINHTTP_QUERY_ACCEPT_RANGES)
                .is_some_and(|s| s.to_ascii_lowercase().contains("bytes"));
            Some(HeadProbe {
                final_url: opened.final_url,
                status: opened.status,
                content_length,
                accept_ranges,
                etag: opened.etag,
            })
        }
        Err(_) => None,
    };

    // If HEAD succeeded with 2xx AND reported both Content-Length and Accept-Ranges, done!
    if let Some(ref p) = head_probe {
        if (200..300).contains(&p.status) && p.content_length.is_some() && p.accept_ranges {
            return Ok(p.clone());
        }
    }

    // Fallback probe: `GET` with `Range: bytes=0-0` to discover total size & true range support.
    let probe_target = head_probe
        .as_ref()
        .filter(|p| (200..300).contains(&p.status))
        .map(|p| p.final_url.as_str())
        .unwrap_or(url);

    if let Ok(opened) = open_https_request_with_redirects(
        "GET",
        probe_target,
        &[("Accept", "*/*"), ("Range", "bytes=0-0")],
        timeout_ms,
        cancel,
    ) {
        if opened.status == 206 {
            let total = query_string_header(opened.request.raw(), WINHTTP_QUERY_CONTENT_RANGE)
                .and_then(|cr| parse_content_range_total(&cr));
            return Ok(HeadProbe {
                final_url: opened.final_url,
                status: 206,
                content_length: total,
                accept_ranges: total.is_some(),
                etag: opened.etag,
            });
        }
        if (200..300).contains(&opened.status) {
            let content_length =
                query_string_header(opened.request.raw(), WINHTTP_QUERY_CONTENT_LENGTH)
                    .and_then(|s| s.parse::<u64>().ok());
            return Ok(HeadProbe {
                final_url: opened.final_url,
                status: opened.status,
                content_length,
                accept_ranges: false,
                etag: opened.etag,
            });
        }
        if head_probe.is_none() {
            head_probe = Some(HeadProbe {
                final_url: opened.final_url,
                status: opened.status,
                content_length: None,
                accept_ranges: false,
                etag: opened.etag,
            });
        }
    }

    head_probe.ok_or_else(|| ApiError::io(format!("Failed probing download URL {url}")))
}

#[cfg(not(windows))]
pub fn https_probe_download(
    url: &str,
    timeout_ms: u32,
    cancel: Option<&AtomicBool>,
) -> ApiResult<HeadProbe> {
    let p = crate::core::linux_compat::http::https_probe_download(url, timeout_ms, cancel)?;
    Ok(HeadProbe {
        final_url: p.final_url,
        status: p.status,
        content_length: p.content_length,
        accept_ranges: p.accept_ranges,
        etag: p.etag,
    })
}

/// Streams an HTTPS `GET` (optionally with an inclusive byte `range = Some((start, end))`)
/// invoking `on_chunk` for every 64 KiB block while checking `cancel` and enforcing `max_bytes`.
/// Returns `(http_status, bytes_streamed)`.
#[cfg(windows)]
pub fn https_stream_range(
    url: &str,
    range: Option<(u64, u64)>,
    extra_headers: &[(&str, &str)],
    max_bytes: u64,
    timeout_ms: u32,
    cancel: &AtomicBool,
    on_chunk: &mut dyn FnMut(&[u8]) -> ApiResult<()>,
) -> ApiResult<(u16, u64)> {
    let mut owned_headers: Vec<(String, String)> = extra_headers
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
    if let Some((start, end)) = range {
        owned_headers.push(("Range".to_string(), format!("bytes={start}-{end}")));
    }
    let hdr_refs: Vec<(&str, &str)> = owned_headers
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();

    let opened =
        open_https_request_with_redirects("GET", url, &hdr_refs, timeout_ms, Some(cancel))?;

    if range.is_some() && opened.status != 206 {
        return Ok((opened.status, 0));
    }
    if !(200..300).contains(&opened.status) {
        return Ok((opened.status, 0));
    }

    let mut buf = vec![0u8; 64 * 1024];
    let mut total: u64 = 0;

    loop {
        if cancel.load(AtomicOrdering::Relaxed) {
            return Err(ApiError::io("Download cancelled"));
        }
        let mut avail: u32 = 0;
        unsafe {
            WinHttpQueryDataAvailable(opened.request.raw(), &mut avail)
                .map_err(|e| ApiError::io(format!("WinHttpQueryDataAvailable failed: {e}")))?;
        }
        if avail == 0 {
            break;
        }
        let want = (avail as usize).min(buf.len());
        let mut read: u32 = 0;
        unsafe {
            WinHttpReadData(
                opened.request.raw(),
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
        if total > max_bytes {
            return Err(ApiError::validation(format!(
                "Downloaded stream exceeded maximum allowed size ({max_bytes} bytes)"
            )));
        }
        on_chunk(&buf[..read as usize])?;
    }

    Ok((opened.status, total))
}

#[cfg(not(windows))]
pub fn https_stream_range(
    url: &str,
    range: Option<(u64, u64)>,
    extra_headers: &[(&str, &str)],
    max_bytes: u64,
    timeout_ms: u32,
    cancel: &AtomicBool,
    on_chunk: &mut dyn FnMut(&[u8]) -> ApiResult<()>,
) -> ApiResult<(u16, u64)> {
    crate::core::linux_compat::http::https_stream_range(
        url,
        range,
        extra_headers,
        max_bytes,
        timeout_ms,
        cancel,
        on_chunk,
    )
}

/// Performs a hardened HTTPS GET request (Windows: native WinHTTP with TLS 1.2/1.3,
/// SSL revocation checks, manual validated redirects up to 5 hops, SSRF guard;
/// Linux: strict TLS 1.2/1.3 `curl` with manual SSRF-checked redirects & byte cap).
#[cfg(windows)]
pub fn https_get_bytes(
    url: &str,
    headers: &[(&str, &str)],
    max_bytes: usize,
    timeout_ms: u32,
) -> ApiResult<HttpResponse> {
    let opened = open_https_request_with_redirects("GET", url, headers, timeout_ms, None)?;
    let cap = max_bytes.max(1024);
    let mut body = Vec::new();

    loop {
        let mut avail: u32 = 0;
        unsafe {
            WinHttpQueryDataAvailable(opened.request.raw(), &mut avail)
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
                opened.request.raw(),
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

    Ok(HttpResponse {
        status: opened.status,
        body,
        etag: opened.etag,
    })
}

#[cfg(not(windows))]
pub fn https_get_bytes(
    url: &str,
    headers: &[(&str, &str)],
    max_bytes: usize,
    timeout_ms: u32,
) -> ApiResult<HttpResponse> {
    crate::core::linux_compat::http::https_get_bytes(url, headers, max_bytes, timeout_ms)
}

/// Streams a hardened HTTPS download directly to `<dest_path>.part`, computes its SHA-256
/// on the fly, enforces `max_bytes`, and atomically renames into `dest_path`.
/// Returns `(total_bytes, sha256_hex)`.
#[cfg(windows)]
pub fn https_download_to_file(
    url: &str,
    dest_path: &Path,
    max_bytes: usize,
    timeout_ms: u32,
) -> ApiResult<(u64, String)> {
    let opened = open_https_request_with_redirects(
        "GET",
        url,
        &[("Accept", "application/octet-stream")],
        timeout_ms,
        None,
    )?;

    if !(200..300).contains(&opened.status) {
        return Err(ApiError::io(format!(
            "Download request failed with HTTP status {}",
            opened.status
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
                WinHttpQueryDataAvailable(opened.request.raw(), &mut avail)
                    .map_err(|e| ApiError::io(format!("WinHttpQueryDataAvailable failed: {e}")))?;
            }
            if avail == 0 {
                break;
            }
            let want = (avail as usize).min(buf.len());
            let mut read: u32 = 0;
            unsafe {
                WinHttpReadData(
                    opened.request.raw(),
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

#[cfg(not(windows))]
pub fn https_download_to_file(
    url: &str,
    dest_path: &Path,
    max_bytes: usize,
    timeout_ms: u32,
) -> ApiResult<(u64, String)> {
    crate::core::linux_compat::http::https_download_to_file(url, dest_path, max_bytes, timeout_ms)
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
    for prefix in ["release-", "release_", "rel-", "ver.", "ver ", "version ", "v"] {
        if s.len() > prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
            let candidate = &s[prefix.len()..];
            if candidate.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                s = candidate;
                break;
            }
        }
    }
    let no_build = s.split('+').next().unwrap_or(s).trim();
    if no_build.is_empty() || !no_build.chars().next()?.is_ascii_digit() {
        return None;
    }

    let (core_raw, dash_pre) = match no_build.split_once('-') {
        Some((c, p)) => (c.trim(), p.trim().to_ascii_lowercase()),
        None => (no_build, String::new()),
    };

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
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        (false, false) => {}
    }

    let (ra, na, ta) = prerelease_rank(a);
    let (rb, nb, tb) = prerelease_rank(b);
    ra.cmp(&rb)
        .then_with(|| na.cmp(&nb))
        .then_with(|| ta.cmp(tb))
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
    fn https_url_validation_enforces_https_port443_and_ssrf_guard() {
        let ok = validate_https_url("https://api.github.com/repos/letilav0/VISE/releases/latest")
            .unwrap();
        assert_eq!(ok.host, "api.github.com");
        assert_eq!(ok.port, 443);
        assert_eq!(ok.path_and_query, "/repos/letilav0/VISE/releases/latest");

        let explicit_443 =
            validate_https_url("https://git.gtahub.st:443/api/v1/repos/seven/homestead/releases?limit=10#top")
                .unwrap();
        assert_eq!(explicit_443.host, "git.gtahub.st");
        assert_eq!(explicit_443.port, 443);
        assert_eq!(
            explicit_443.path_and_query,
            "/api/v1/repos/seven/homestead/releases?limit=10"
        );

        // Non-443 ports must be rejected
        assert!(validate_https_url("https://git.gtahub.st:8443/api").is_err());
        assert!(validate_https_url("https://example.com:8080/a").is_err());

        // Non-HTTPS, credentials, control chars, whitespace
        assert!(validate_https_url("http://api.github.com/repos/a/b").is_err());
        assert!(validate_https_url("file:///C:/Windows/win.ini").is_err());
        assert!(validate_https_url("ftp://example.com/file.zip").is_err());
        assert!(validate_https_url("https://user:pass@example.com/a").is_err());
        assert!(validate_https_url("https://example.com/bad space").is_err());
        assert!(validate_https_url("https://example.com/bad\r\nheader").is_err());
        assert!(validate_https_url("").is_err());

        // SSRF local/private/loopback/link-local/CGNAT/ULA/IPv4-mapped IPv6
        for blocked in [
            "https://localhost/api",
            "https://foo.localhost/api",
            "https://router.local/api",
            "https://metadata.google.internal/computeMetadata",
            "https://intranet/secret",
            "https://127.0.0.1/api",
            "https://127.255.255.254/api",
            "https://0.0.0.0/api",
            "https://10.0.0.1/api",
            "https://172.16.0.1/api",
            "https://172.31.255.1/api",
            "https://192.168.1.1/api",
            "https://169.254.169.254/latest/meta-data",
            "https://100.64.0.1/api",
            "https://2130706433/api",
            "https://0x7f000001/api",
            "https://0177.0.0.1/api",
            "https://[::1]/api",
            "https://[::]/api",
            "https://[fe80::1]/api",
            "https://[fc00::1]/api",
            "https://[fd12:3456::1]/api",
            "https://[::ffff:127.0.0.1]/api",
            "https://[::ffff:192.168.1.10]/api",
            "https://[::ffff:169.254.169.254]/api",
            "https://[2002:7f00:0001::1]/api",
        ] {
            assert!(
                validate_https_url(blocked).is_err(),
                "SSRF guard should reject `{blocked}`"
            );
        }

        // Public IPv4 literal is allowed on port 443
        assert!(validate_https_url("https://1.1.1.1/release.zip").is_ok());
    }

    #[test]
    fn redirect_resolution_blocks_downgrades_and_ssrf_hops() {
        let base =
            validate_https_url("https://github.com/recompdev/tequila/releases/download/v0.7.1/tequila.zip")
                .unwrap();

        let cdn = resolve_redirect_url(
            &base,
            "https://objects.githubusercontent.com/github-production-release-asset/1234",
        )
        .unwrap();
        assert!(cdn.starts_with("https://objects.githubusercontent.com/"));

        let rel = resolve_redirect_url(&base, "/mirror/tequila.zip").unwrap();
        assert_eq!(rel, "https://github.com/mirror/tequila.zip");

        let proto_rel = resolve_redirect_url(&base, "//cdn.example.org/file.zip").unwrap();
        assert_eq!(proto_rel, "https://cdn.example.org/file.zip");

        // Block HTTPS->HTTP downgrade, file://, non-443, and SSRF target
        assert!(resolve_redirect_url(&base, "http://objects.githubusercontent.com/a").is_err());
        assert!(resolve_redirect_url(&base, "file:///C:/Windows/win.ini").is_err());
        assert!(resolve_redirect_url(&base, "https://127.0.0.1/evil.zip").is_err());
        assert!(resolve_redirect_url(&base, "https://169.254.169.254/latest").is_err());
        assert!(resolve_redirect_url(&base, "https://cdn.example.org:8443/a.zip").is_err());
        assert!(resolve_redirect_url(&base, "https://user:pass@cdn.example.org/a.zip").is_err());
    }

    #[test]
    fn content_range_and_semver_parsers_work() {
        assert_eq!(parse_content_range_total("bytes 0-0/45678912"), Some(45678912));
        assert_eq!(parse_content_range_total("bytes 0-1023/*"), None);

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
        assert!(is_newer_semver("0.15.0-alpha", "0.15.0"));
        assert!(!is_newer_semver("0.15.0", "0.15.0-alpha"));
        assert!(is_newer_semver("0.15.0-alpha", "0.15.0-beta"));
        assert!(is_newer_semver("0.15.0-rc2", "0.15.0-rc10"));
        assert!(is_newer_semver("0.14.5-alpha", "0.15.0-alpha"));
        assert!(!is_newer_semver("unknown", "1.0.0"));
    }
}
