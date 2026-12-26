use crate::ipc::protocol::{ApiError, ApiResult, EventEmitter};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Official Discord IPC opcodes (binary LE `[op: u32, len: u32] + UTF-8 JSON`).
pub const OP_HANDSHAKE: u32 = 0;
pub const OP_FRAME: u32 = 1;
pub const OP_CLOSE: u32 = 2;
pub const OP_PING: u32 = 3;
pub const OP_PONG: u32 = 4;

pub const MAX_IPC_FRAME_BYTES: usize = 256 * 1024;

/// Built-in default Discord Application Client ID (users can override with their own
/// Discord Developer Portal Application ID inside Settings -> Controller & Discord).
pub const DEFAULT_DISCORD_CLIENT_ID: &str = "1358492014829310016";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscordStatusKind {
    Disabled,
    Connecting,
    Connected,
    DiscordNotRunning,
    InvalidClientId,
    Error,
}

impl DiscordStatusKind {
    pub fn label(self) -> &'static str {
        match self {
            DiscordStatusKind::Disabled => "Disabled",
            DiscordStatusKind::Connecting => "Connecting...",
            DiscordStatusKind::Connected => "Connected",
            DiscordStatusKind::DiscordNotRunning => "Discord Not Running",
            DiscordStatusKind::InvalidClientId => "Invalid Client ID",
            DiscordStatusKind::Error => "Connection Error",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscordStatusSnapshot {
    pub state: DiscordStatusKind,
    pub label: String,
    pub enabled: bool,
    pub client_id: String,
    pub using_default_client_id: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pipe_index: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity_details: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity_state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

impl Default for DiscordStatusSnapshot {
    fn default() -> Self {
        Self {
            state: DiscordStatusKind::Disabled,
            label: DiscordStatusKind::Disabled.label().to_string(),
            enabled: false,
            client_id: DEFAULT_DISCORD_CLIENT_ID.to_string(),
            using_default_client_id: true,
            pipe_index: None,
            username: None,
            activity_details: None,
            activity_state: None,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscordPresenceUpdate {
    pub game_running: bool,
    pub console_label: String,
    pub runner_name: String,
    pub active_view_label: String,
}

impl Default for DiscordPresenceUpdate {
    fn default() -> Self {
        Self {
            game_running: false,
            console_label: "Series X".to_string(),
            runner_name: "Hustler — Current Install".to_string(),
            active_view_label: "Launch Hub".to_string(),
        }
    }
}

impl DiscordPresenceUpdate {
    pub fn details_and_state(&self) -> (String, String) {
        if self.game_running {
            (
                "Playing Grand Theft Auto VI".to_string(),
                format!("{} · {}", self.console_label, self.runner_name),
            )
        } else {
            (
                "In Hustler Native Launcher".to_string(),
                format!("{} · {}", self.active_view_label, self.console_label),
            )
        }
    }
}

/// Validates a Discord Application Client ID (empty string falls back to `DEFAULT_DISCORD_CLIENT_ID`;
/// non-empty must be a 17–20 digit numeric Discord snowflake).
pub fn validate_client_id(raw: &str) -> ApiResult<(String, bool)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok((DEFAULT_DISCORD_CLIENT_ID.to_string(), true));
    }
    if !(17..=20).contains(&trimmed.len()) || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ApiError::validation(
            "Discord Client ID must be a 17-20 digit numeric Application ID (or left blank for default).",
        ));
    }
    Ok((trimmed.to_string(), false))
}

/// Encodes an official Discord IPC frame: `[opcode: u32 LE][len: u32 LE][utf8 json]`.
pub fn encode_ipc_frame(opcode: u32, payload: &Value) -> ApiResult<Vec<u8>> {
    let body = serde_json::to_vec(payload).map_err(|e| ApiError::internal(e.to_string()))?;
    if body.len() > MAX_IPC_FRAME_BYTES {
        return Err(ApiError::validation("Discord IPC payload exceeds maximum size"));
    }
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&opcode.to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

/// Decodes a Discord IPC frame from a byte slice, returning `(opcode, json_value, total_bytes_consumed)`.
pub fn decode_ipc_frame(bytes: &[u8]) -> ApiResult<(u32, Value, usize)> {
    if bytes.len() < 8 {
        return Err(ApiError::io("Incomplete Discord IPC frame header"));
    }
    let opcode = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let len = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    if len > MAX_IPC_FRAME_BYTES {
        return Err(ApiError::validation(format!(
            "Discord IPC frame length {len} exceeds {MAX_IPC_FRAME_BYTES} byte safety cap"
        )));
    }
    if bytes.len() < 8 + len {
        return Err(ApiError::io("Incomplete Discord IPC frame payload"));
    }
    let val: Value = serde_json::from_slice(&bytes[8..8 + len])
        .map_err(|e| ApiError::io(format!("Invalid Discord IPC JSON: {e}")))?;
    Ok((opcode, val, 8 + len))
}

pub fn build_handshake_payload(client_id: &str) -> Value {
    json!({
        "v": 1,
        "client_id": client_id,
    })
}

pub fn build_set_activity_payload(
    pid: u32,
    presence: &DiscordPresenceUpdate,
    start_epoch_secs: u64,
    nonce: u64,
) -> Value {
    let (details, state) = presence.details_and_state();
    json!({
        "cmd": "SET_ACTIVITY",
        "nonce": format!("gta6hust-{pid}-{nonce}"),
        "args": {
            "pid": pid,
            "activity": {
                "details": details,
                "state": state,
                "timestamps": {
                    "start": start_epoch_secs
                },
                "assets": {
                    "large_image": "gta6_logo",
                    "large_text": "Grand Theft Auto VI — Hustler Launcher"
                }
            }
        }
    })
}

pub fn build_clear_activity_payload(pid: u32, nonce: u64) -> Value {
    json!({
        "cmd": "SET_ACTIVITY",
        "nonce": format!("gta6hust-clear-{pid}-{nonce}"),
        "args": {
            "pid": pid,
            "activity": null
        }
    })
}

// =========================================================================
// Native Win32 Named Pipe Transport (`\\.\pipe\discord-ipc-0`..`9`)
// =========================================================================

#[cfg(windows)]
mod transport {
    use super::*;
    use std::ffi::c_void;
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE, OPEN_EXISTING, ReadFile, WriteFile,
    };
    use windows::Win32::System::Pipes::PeekNamedPipe;
    use windows_core::PCWSTR;

    pub struct DiscordPipe {
        handle: HANDLE,
        pub pipe_index: u8,
    }

    // SAFETY: Win32 file/pipe HANDLE is owned exclusively by a single background worker thread.
    unsafe impl Send for DiscordPipe {}

    impl Drop for DiscordPipe {
        fn drop(&mut self) {
            if !self.handle.is_invalid() && self.handle != INVALID_HANDLE_VALUE {
                unsafe {
                    let _ = CloseHandle(self.handle);
                }
                self.handle = INVALID_HANDLE_VALUE;
            }
        }
    }

    impl DiscordPipe {
        pub fn connect_any() -> Option<Self> {
            for idx in 0..=9u8 {
                let path = format!(r"\\.\pipe\discord-ipc-{idx}");
                if let Some(pipe) = Self::open_exact(&path, idx) {
                    return Some(pipe);
                }
            }
            None
        }

        pub fn open_exact(pipe_path: &str, pipe_index: u8) -> Option<Self> {
            let wide: Vec<u16> = pipe_path.encode_utf16().chain(std::iter::once(0)).collect();
            let handle = unsafe {
                CreateFileW(
                    PCWSTR(wide.as_ptr()),
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                )
            }
            .ok()?;
            if handle.is_invalid() || handle == INVALID_HANDLE_VALUE {
                return None;
            }
            Some(Self { handle, pipe_index })
        }

        pub fn send_frame(&mut self, opcode: u32, payload: &Value) -> ApiResult<()> {
            let frame = encode_ipc_frame(opcode, payload)?;
            let mut written_total = 0usize;
            while written_total < frame.len() {
                let mut written: u32 = 0;
                unsafe {
                    WriteFile(
                        self.handle,
                        Some(&frame[written_total..]),
                        Some(&mut written),
                        None,
                    )
                    .map_err(|e| ApiError::io(format!("Discord pipe write failed: {e}")))?;
                }
                if written == 0 {
                    return Err(ApiError::io("Discord pipe closed during write"));
                }
                written_total += written as usize;
            }
            Ok(())
        }

        /// Non-blocking check for available bytes via `PeekNamedPipe`.
        /// Returns `Err` if the pipe is broken/disconnected.
        pub fn peek_available(&self) -> ApiResult<u32> {
            let mut avail: u32 = 0;
            unsafe {
                PeekNamedPipe(self.handle, None, 0, None, Some(&mut avail), None)
                    .map_err(|e| ApiError::io(format!("Discord pipe disconnected: {e}")))?;
            }
            Ok(avail)
        }

        fn read_exact(&mut self, buf: &mut [u8], deadline: Instant) -> ApiResult<()> {
            let mut offset = 0usize;
            while offset < buf.len() {
                let avail = self.peek_available()?;
                if avail == 0 {
                    if Instant::now() >= deadline {
                        return Err(ApiError::io("Timed out waiting for Discord IPC response"));
                    }
                    std::thread::sleep(Duration::from_millis(15));
                    continue;
                }
                let want = (buf.len() - offset).min(avail as usize);
                let mut read: u32 = 0;
                unsafe {
                    ReadFile(
                        self.handle,
                        Some(&mut buf[offset..offset + want]),
                        Some(&mut read),
                        None,
                    )
                    .map_err(|e| ApiError::io(format!("Discord pipe read failed: {e}")))?;
                }
                if read == 0 {
                    return Err(ApiError::io("Discord pipe closed unexpectedly"));
                }
                offset += read as usize;
            }
            Ok(())
        }

        pub fn recv_frame_timeout(&mut self, timeout: Duration) -> ApiResult<(u32, Value)> {
            let deadline = Instant::now() + timeout;
            let mut header = [0u8; 8];
            self.read_exact(&mut header, deadline)?;
            let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
            let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
            if len > MAX_IPC_FRAME_BYTES {
                return Err(ApiError::validation("Discord IPC frame too large"));
            }
            let mut body = vec![0u8; len];
            if len > 0 {
                self.read_exact(&mut body, deadline)?;
            }
            let val: Value = serde_json::from_slice(&body)
                .map_err(|e| ApiError::io(format!("Invalid Discord IPC response JSON: {e}")))?;
            let _ = std::ptr::null::<c_void>();
            Ok((opcode, val))
        }
    }
}

#[cfg(unix)]
mod transport {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    /// Native Linux/Unix Discord IPC transport over `$XDG_RUNTIME_DIR/discord-ipc-0..9`
    /// (also probing Flatpak & Snap Discord socket paths via `linux_compat`).
    pub struct DiscordPipe {
        stream: UnixStream,
        pub pipe_index: u8,
    }

    impl DiscordPipe {
        pub fn connect_any() -> Option<Self> {
            let stream = crate::core::linux_compat::connect_discord_ipc_socket().ok()?;
            Some(Self {
                stream,
                pipe_index: 0,
            })
        }

        pub fn send_frame(&mut self, opcode: u32, payload: &Value) -> ApiResult<()> {
            let frame = encode_ipc_frame(opcode, payload)?;
            let _ = self.stream.set_write_timeout(Some(Duration::from_secs(2)));
            self.stream
                .write_all(&frame)
                .map_err(|e| ApiError::io(format!("Discord IPC socket write failed: {e}")))?;
            Ok(())
        }

        pub fn peek_available(&self) -> ApiResult<u32> {
            #[cfg(target_os = "linux")]
            {
                use std::os::unix::io::AsRawFd;
                let mut avail: libc::c_int = 0;
                let rc = unsafe { libc::ioctl(self.stream.as_raw_fd(), libc::FIONREAD, &mut avail) };
                if rc == 0 {
                    // Also check whether the peer closed cleanly with POLLHUP/POLLERR.
                    let mut pfd = libc::pollfd {
                        fd: self.stream.as_raw_fd(),
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    let prc = unsafe { libc::poll(&mut pfd, 1, 0) };
                    if prc > 0 && (pfd.revents & (libc::POLLHUP | libc::POLLERR)) != 0 && avail == 0 {
                        return Err(ApiError::io("Discord IPC socket closed by peer"));
                    }
                    return Ok(avail.max(0) as u32);
                }
                return Err(ApiError::io("Discord IPC socket FIONREAD failed"));
            }
            #[cfg(not(target_os = "linux"))]
            {
                Ok(0)
            }
        }

        pub fn recv_frame_timeout(&mut self, timeout: Duration) -> ApiResult<(u32, Value)> {
            let _ = self.stream.set_read_timeout(Some(timeout));
            let mut header = [0u8; 8];
            self.stream
                .read_exact(&mut header)
                .map_err(|e| ApiError::io(format!("Discord IPC socket read failed: {e}")))?;
            let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
            let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
            if len > MAX_IPC_FRAME_BYTES {
                return Err(ApiError::validation("Discord IPC frame too large"));
            }
            let mut body = vec![0u8; len];
            if len > 0 {
                self.stream
                    .read_exact(&mut body)
                    .map_err(|e| ApiError::io(format!("Discord IPC payload read failed: {e}")))?;
            }
            let val: Value = serde_json::from_slice(&body)
                .map_err(|e| ApiError::io(format!("Invalid Discord IPC response JSON: {e}")))?;
            Ok((opcode, val))
        }
    }
}

#[cfg(all(not(windows), not(unix)))]
mod transport {
    use super::*;

    pub struct DiscordPipe {
        pub pipe_index: u8,
    }

    impl DiscordPipe {
        pub fn connect_any() -> Option<Self> {
            None
        }
        pub fn send_frame(&mut self, _opcode: u32, _payload: &Value) -> ApiResult<()> {
            Err(ApiError::io("Discord IPC transport unsupported on this OS"))
        }
        pub fn peek_available(&self) -> ApiResult<u32> {
            Ok(0)
        }
        pub fn recv_frame_timeout(&mut self, _timeout: Duration) -> ApiResult<(u32, Value)> {
            Err(ApiError::io("Discord IPC transport unsupported on this OS"))
        }
    }
}

use transport::DiscordPipe;

enum WorkerCmd {
    Reconfigure { client_id: String, using_default: bool },
    Presence(DiscordPresenceUpdate),
    Shutdown,
}

struct ManagerInner {
    enabled: bool,
    client_id: String,
    using_default: bool,
    presence: DiscordPresenceUpdate,
    tx: Option<Sender<WorkerCmd>>,
    handle: Option<JoinHandle<()>>,
}

/// Thread-safe native Discord Rich Presence lifecycle manager stored in `AppContext`.
/// Guarantees **0 threads and 0.0% idle CPU** whenever disabled.
pub struct DiscordRpcManager {
    inner: Mutex<ManagerInner>,
    status: Arc<Mutex<DiscordStatusSnapshot>>,
}

impl Default for DiscordRpcManager {
    fn default() -> Self {
        Self::new()
    }
}

impl DiscordRpcManager {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(ManagerInner {
                enabled: false,
                client_id: DEFAULT_DISCORD_CLIENT_ID.to_string(),
                using_default: true,
                presence: DiscordPresenceUpdate::default(),
                tx: None,
                handle: None,
            }),
            status: Arc::new(Mutex::new(DiscordStatusSnapshot::default())),
        }
    }

    pub fn status(&self) -> DiscordStatusSnapshot {
        self.status.lock().unwrap().clone()
    }

    pub fn configure(
        &self,
        enabled: bool,
        raw_client_id: &str,
        emitter: &EventEmitter,
    ) -> ApiResult<DiscordStatusSnapshot> {
        let (client_id, using_default) = if enabled {
            validate_client_id(raw_client_id)?
        } else {
            validate_client_id(raw_client_id)
                .unwrap_or_else(|_| (DEFAULT_DISCORD_CLIENT_ID.to_string(), true))
        };

        let mut old_handle: Option<JoinHandle<()>> = None;
        {
            let mut inner = self.inner.lock().unwrap();
            inner.enabled = enabled;
            inner.client_id = client_id.clone();
            inner.using_default = using_default;

            if !enabled {
                if let Some(tx) = inner.tx.take() {
                    let _ = tx.send(WorkerCmd::Shutdown);
                }
                old_handle = inner.handle.take();
            } else if let Some(ref tx) = inner.tx {
                let _ = tx.send(WorkerCmd::Reconfigure {
                    client_id: client_id.clone(),
                    using_default,
                });
            } else {
                let (tx, rx) = unbounded::<WorkerCmd>();
                let status_arc = Arc::clone(&self.status);
                let em = emitter.clone();
                let init_presence = inner.presence.clone();
                let init_cid = client_id.clone();
                let handle = std::thread::Builder::new()
                    .name("discord-rpc-ipc".to_string())
                    .spawn(move || {
                        run_discord_worker(rx, status_arc, em, init_cid, using_default, init_presence);
                    })
                    .map_err(|e| ApiError::io(format!("Failed to start Discord RPC worker: {e}")))?;
                inner.tx = Some(tx);
                inner.handle = Some(handle);
            }
        }

        if let Some(h) = old_handle {
            let _ = h.join();
        }

        if !enabled {
            let snap = DiscordStatusSnapshot {
                state: DiscordStatusKind::Disabled,
                label: DiscordStatusKind::Disabled.label().to_string(),
                enabled: false,
                client_id,
                using_default_client_id: using_default,
                pipe_index: None,
                username: None,
                activity_details: None,
                activity_state: None,
                last_error: None,
            };
            publish_status(&self.status, emitter, snap.clone());
            return Ok(snap);
        }

        Ok(self.status())
    }

    pub fn update_presence(&self, presence: DiscordPresenceUpdate) {
        let mut inner = self.inner.lock().unwrap();
        if inner.presence == presence {
            return;
        }
        inner.presence = presence.clone();
        if inner.enabled {
            if let Some(ref tx) = inner.tx {
                let _ = tx.send(WorkerCmd::Presence(presence));
            }
        }
    }

    pub fn stop(&self) {
        let handle = {
            let mut inner = self.inner.lock().unwrap();
            inner.enabled = false;
            if let Some(tx) = inner.tx.take() {
                let _ = tx.send(WorkerCmd::Shutdown);
            }
            inner.handle.take()
        };
        if let Some(h) = handle {
            let _ = h.join();
        }
    }
}

impl Drop for DiscordRpcManager {
    fn drop(&mut self) {
        self.stop();
    }
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn publish_status(
    slot: &Arc<Mutex<DiscordStatusSnapshot>>,
    emitter: &EventEmitter,
    snap: DiscordStatusSnapshot,
) {
    {
        let mut guard = slot.lock().unwrap();
        *guard = snap.clone();
    }
    if let Ok(val) = serde_json::to_value(&snap) {
        emitter.emit("discord_rpc_status", val);
    }
}

fn disconnect_clean(pipe_opt: &mut Option<DiscordPipe>, pid: u32, nonce: &mut u64) {
    if let Some(mut pipe) = pipe_opt.take() {
        *nonce += 1;
        let _ = pipe.send_frame(OP_FRAME, &build_clear_activity_payload(pid, *nonce));
        let _ = pipe.send_frame(OP_CLOSE, &json!({}));
    }
}

fn try_connect_and_handshake(
    client_id: &str,
) -> Result<(DiscordPipe, Option<String>), (DiscordStatusKind, String)> {
    let Some(mut pipe) = DiscordPipe::connect_any() else {
        return Err((
            DiscordStatusKind::DiscordNotRunning,
            "Discord desktop client pipe (discord-ipc-0..9) not found.".to_string(),
        ));
    };

    if let Err(e) = pipe.send_frame(OP_HANDSHAKE, &build_handshake_payload(client_id)) {
        return Err((DiscordStatusKind::Error, e.message));
    }

    let (op, resp) = match pipe.recv_frame_timeout(Duration::from_secs(3)) {
        Ok(r) => r,
        Err(e) => return Err((DiscordStatusKind::Error, e.message)),
    };

    if op == OP_CLOSE {
        let msg = resp
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Discord closed IPC connection (verify Application Client ID).")
            .to_string();
        let kind = if msg.to_ascii_lowercase().contains("client_id")
            || msg.to_ascii_lowercase().contains("invalid")
        {
            DiscordStatusKind::InvalidClientId
        } else {
            DiscordStatusKind::Error
        };
        return Err((kind, msg));
    }

    if resp.get("evt").and_then(|v| v.as_str()) == Some("ERROR") {
        let msg = resp
            .pointer("/data/message")
            .and_then(|v| v.as_str())
            .unwrap_or("Discord rejected Rich Presence handshake.")
            .to_string();
        return Err((DiscordStatusKind::InvalidClientId, msg));
    }

    let username = resp
        .pointer("/data/user/global_name")
        .or_else(|| resp.pointer("/data/user/username"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    Ok((pipe, username))
}

fn run_discord_worker(
    rx: Receiver<WorkerCmd>,
    status_slot: Arc<Mutex<DiscordStatusSnapshot>>,
    emitter: EventEmitter,
    mut client_id: String,
    mut using_default: bool,
    mut presence: DiscordPresenceUpdate,
) {
    let pid = std::process::id();
    let mut nonce: u64 = 1;
    let mut session_start = unix_now_secs();
    let mut pipe: Option<DiscordPipe> = None;
    let mut username: Option<String> = None;
    let mut next_reconnect_at = Instant::now();

    loop {
        if pipe.is_none() && Instant::now() >= next_reconnect_at {
            publish_status(
                &status_slot,
                &emitter,
                DiscordStatusSnapshot {
                    state: DiscordStatusKind::Connecting,
                    label: DiscordStatusKind::Connecting.label().to_string(),
                    enabled: true,
                    client_id: client_id.clone(),
                    using_default_client_id: using_default,
                    pipe_index: None,
                    username: None,
                    activity_details: None,
                    activity_state: None,
                    last_error: None,
                },
            );

            match try_connect_and_handshake(&client_id) {
                Ok((mut connected, user)) => {
                    nonce += 1;
                    let payload = build_set_activity_payload(pid, &presence, session_start, nonce);
                    let _ = connected.send_frame(OP_FRAME, &payload);
                    let (details, state_s) = presence.details_and_state();
                    let pipe_idx = connected.pipe_index;
                    username = user.clone();
                    pipe = Some(connected);
                    publish_status(
                        &status_slot,
                        &emitter,
                        DiscordStatusSnapshot {
                            state: DiscordStatusKind::Connected,
                            label: DiscordStatusKind::Connected.label().to_string(),
                            enabled: true,
                            client_id: client_id.clone(),
                            using_default_client_id: using_default,
                            pipe_index: Some(pipe_idx),
                            username: user,
                            activity_details: Some(details),
                            activity_state: Some(state_s),
                            last_error: None,
                        },
                    );
                }
                Err((kind, err_msg)) => {
                    next_reconnect_at = Instant::now() + Duration::from_secs(15);
                    publish_status(
                        &status_slot,
                        &emitter,
                        DiscordStatusSnapshot {
                            state: kind,
                            label: kind.label().to_string(),
                            enabled: true,
                            client_id: client_id.clone(),
                            using_default_client_id: using_default,
                            pipe_index: None,
                            username: None,
                            activity_details: None,
                            activity_state: None,
                            last_error: Some(err_msg),
                        },
                    );
                }
            }
        }

        // Wait cleanly on channel without spinning CPU
        let wait_dur = if pipe.is_some() {
            Duration::from_secs(5)
        } else {
            next_reconnect_at
                .saturating_duration_since(Instant::now())
                .clamp(Duration::from_millis(250), Duration::from_secs(15))
        };

        match rx.recv_timeout(wait_dur) {
            Ok(WorkerCmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                disconnect_clean(&mut pipe, pid, &mut nonce);
                return;
            }
            Ok(WorkerCmd::Reconfigure {
                client_id: new_id,
                using_default: new_def,
            }) => {
                if new_id != client_id {
                    disconnect_clean(&mut pipe, pid, &mut nonce);
                    client_id = new_id;
                    using_default = new_def;
                    next_reconnect_at = Instant::now();
                }
            }
            Ok(WorkerCmd::Presence(next)) => {
                let mode_switched = next.game_running != presence.game_running;
                presence = next;
                if mode_switched {
                    session_start = unix_now_secs();
                }
                if let Some(ref mut p) = pipe {
                    nonce += 1;
                    let payload = build_set_activity_payload(pid, &presence, session_start, nonce);
                    if p.send_frame(OP_FRAME, &payload).is_err() {
                        pipe = None;
                        next_reconnect_at = Instant::now() + Duration::from_secs(5);
                    } else {
                        let (details, state_s) = presence.details_and_state();
                        publish_status(
                            &status_slot,
                            &emitter,
                            DiscordStatusSnapshot {
                                state: DiscordStatusKind::Connected,
                                label: DiscordStatusKind::Connected.label().to_string(),
                                enabled: true,
                                client_id: client_id.clone(),
                                using_default_client_id: using_default,
                                pipe_index: Some(p.pipe_index),
                                username: username.clone(),
                                activity_details: Some(details),
                                activity_state: Some(state_s),
                                last_error: None,
                            },
                        );
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                // Drain any pending frames (e.g. PING -> PONG) or detect Discord exit cleanly
                if let Some(ref mut p) = pipe {
                    match p.peek_available() {
                        Ok(avail) if avail >= 8 => {
                            if let Ok((op, val)) = p.recv_frame_timeout(Duration::from_millis(500)) {
                                if op == OP_PING {
                                    let _ = p.send_frame(OP_PONG, &val);
                                } else if op == OP_CLOSE {
                                    pipe = None;
                                    next_reconnect_at = Instant::now() + Duration::from_secs(10);
                                }
                            }
                        }
                        Ok(_) => {}
                        Err(_) => {
                            pipe = None;
                            next_reconnect_at = Instant::now() + Duration::from_secs(10);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discord_ipc_frame_roundtrip_and_client_id_validation() {
        let payload = build_handshake_payload("123456789012345678");
        let encoded = encode_ipc_frame(OP_HANDSHAKE, &payload).unwrap();
        let (op, decoded, consumed) = decode_ipc_frame(&encoded).unwrap();
        assert_eq!(op, OP_HANDSHAKE);
        assert_eq!(consumed, encoded.len());
        assert_eq!(decoded["v"], 1);
        assert_eq!(decoded["client_id"], "123456789012345678");

        // Oversized header rejected cleanly
        let mut bad = Vec::new();
        bad.extend_from_slice(&OP_FRAME.to_le_bytes());
        bad.extend_from_slice(&((MAX_IPC_FRAME_BYTES as u32) + 1).to_le_bytes());
        assert!(decode_ipc_frame(&bad).is_err());

        // Client ID validation
        let (def, is_def) = validate_client_id("  ").unwrap();
        assert!(is_def);
        assert_eq!(def, DEFAULT_DISCORD_CLIENT_ID);
        assert!(validate_client_id("123456789012345678").is_ok());
        assert!(validate_client_id("not-a-snowflake").is_err());
        assert!(validate_client_id("12345").is_err());
    }

    #[test]
    fn discord_presence_payload_switches_between_launcher_and_gameplay() {
        let browsing = DiscordPresenceUpdate {
            game_running: false,
            console_label: "Series X".to_string(),
            runner_name: "Hustler".to_string(),
            active_view_label: "Graphics Studio".to_string(),
        };
        let p1 = build_set_activity_payload(4242, &browsing, 1_700_000_000, 1);
        assert_eq!(p1["cmd"], "SET_ACTIVITY");
        assert_eq!(p1["args"]["pid"], 4242);
        assert_eq!(p1["args"]["activity"]["details"], "In Hustler Native Launcher");
        assert_eq!(p1["args"]["activity"]["state"], "Graphics Studio · Series X");

        let playing = DiscordPresenceUpdate {
            game_running: true,
            ..browsing
        };
        let p2 = build_set_activity_payload(4242, &playing, 1_700_000_120, 2);
        assert_eq!(p2["args"]["activity"]["details"], "Playing Grand Theft Auto VI");
        assert_eq!(p2["args"]["activity"]["state"], "Series X · Hustler");

        let cleared = build_clear_activity_payload(4242, 3);
        assert!(cleared["args"]["activity"].is_null());
    }

    #[cfg(windows)]
    #[test]
    fn win32_named_pipe_handshake_activity_and_close_roundtrip() {
        use std::sync::atomic::{AtomicU64, Ordering};
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::Storage::FileSystem::{FILE_FLAGS_AND_ATTRIBUTES, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile};
        use windows::Win32::System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT,
        };
        use windows_core::PCWSTR;

        static NONCE: AtomicU64 = AtomicU64::new(1);
        let id = NONCE.fetch_add(1, Ordering::Relaxed);
        let pipe_name = format!(r"\\.\pipe\gta6hust-test-discord-ipc-{}-{id}", std::process::id());
        let pipe_name_srv = pipe_name.clone();
        let (ready_tx, ready_rx) = crossbeam_channel::bounded::<()>(1);

        let srv = std::thread::spawn(move || {
            let wide: Vec<u16> = pipe_name_srv.encode_utf16().chain(std::iter::once(0)).collect();
            let h = unsafe {
                CreateNamedPipeW(
                    PCWSTR(wide.as_ptr()),
                    PIPE_ACCESS_DUPLEX,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    1,
                    4096,
                    4096,
                    0,
                    None,
                )
            };
            assert!(!h.is_invalid());
            let _ = ready_tx.send(());
            let _ = unsafe { ConnectNamedPipe(h, None) };

            // 1. Read HANDSHAKE
            let mut buf = [0u8; 4096];
            let mut read = 0u32;
            unsafe { ReadFile(h, Some(&mut buf), Some(&mut read), None).unwrap() };
            let (op, val, _) = decode_ipc_frame(&buf[..read as usize]).unwrap();
            assert_eq!(op, OP_HANDSHAKE);
            assert_eq!(val["v"], 1);

            // 2. Send READY
            let ready_frame = encode_ipc_frame(
                OP_FRAME,
                &json!({ "evt": "READY", "data": { "user": { "global_name": "Lucia" } } }),
            )
            .unwrap();
            let mut written = 0u32;
            unsafe { WriteFile(h, Some(&ready_frame), Some(&mut written), None).unwrap() };

            // 3. Read SET_ACTIVITY
            let mut read2 = 0u32;
            unsafe { ReadFile(h, Some(&mut buf), Some(&mut read2), None).unwrap() };
            let (op2, val2, _) = decode_ipc_frame(&buf[..read2 as usize]).unwrap();
            assert_eq!(op2, OP_FRAME);
            assert_eq!(val2["cmd"], "SET_ACTIVITY");

            // 4. Read CLOSE
            let mut read3 = 0u32;
            unsafe { ReadFile(h, Some(&mut buf), Some(&mut read3), None).unwrap() };
            let (op3, _, _) = decode_ipc_frame(&buf[..read3 as usize]).unwrap();
            assert_eq!(op3, OP_CLOSE);

            unsafe {
                let _ = CloseHandle(h);
            }
        });

        ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let mut client = DiscordPipe::open_exact(&pipe_name, 0).expect("connect mock pipe");
        client
            .send_frame(OP_HANDSHAKE, &build_handshake_payload("123456789012345678"))
            .unwrap();
        let (op, resp) = client.recv_frame_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(op, OP_FRAME);
        assert_eq!(resp["data"]["user"]["global_name"], "Lucia");

        let act = build_set_activity_payload(100, &DiscordPresenceUpdate::default(), 1000, 1);
        client.send_frame(OP_FRAME, &act).unwrap();
        client.send_frame(OP_CLOSE, &json!({})).unwrap();
        drop(client);
        let _ = FILE_FLAGS_AND_ATTRIBUTES(0);
        srv.join().unwrap();
    }
}
