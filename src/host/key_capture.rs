use crate::ipc::protocol::EventEmitter;
#[cfg(windows)]
use serde_json::json;
#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::sync::Mutex;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
#[cfg(windows)]
use windows::Win32::UI::Input::XboxController::{
    XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_BACK, XINPUT_GAMEPAD_DPAD_DOWN,
    XINPUT_GAMEPAD_DPAD_LEFT, XINPUT_GAMEPAD_DPAD_RIGHT, XINPUT_GAMEPAD_DPAD_UP,
    XINPUT_GAMEPAD_LEFT_SHOULDER, XINPUT_GAMEPAD_LEFT_THUMB, XINPUT_GAMEPAD_RIGHT_SHOULDER,
    XINPUT_GAMEPAD_RIGHT_THUMB, XINPUT_GAMEPAD_START, XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y,
    XINPUT_STATE, XInputGetState,
};
#[cfg(windows)]
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIDEV_REMOVE,
    RegisterRawInputDevices,
};
#[cfg(windows)]
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, WM_APPCOMMAND, WM_INPUT, WM_SYSKEYDOWN,
};

#[cfg(windows)]
const SUBCLASS_ID: usize = 0x6761_0001;
#[cfg(windows)]
const APPCOMMAND_BROWSER_BACKWARD: u16 = 1;
#[cfg(windows)]
const APPCOMMAND_BROWSER_FORWARD: u16 = 2;

#[cfg(windows)]
const HID_USAGE_PAGE_GENERIC: u16 = 0x01;
#[cfg(windows)]
const HID_USAGE_GENERIC_KEYBOARD: u16 = 0x06;
#[cfg(windows)]
const RI_KEY_BREAK: u16 = 0x0001;
#[cfg(windows)]
const RI_KEY_E0: u16 = 0x0002;

#[cfg(windows)]
struct CaptureState {
    emitter: EventEmitter,
    mode: Mutex<Option<String>>,
    active: AtomicBool,
}

/// Zero-Global-Hook HWND-only capture subclass (#21.2).
/// NEVER installs `WH_KEYBOARD_LL` or `WH_MOUSE_LL`.
/// - On Windows: swallows `WM_APPCOMMAND` Mouse4/Mouse5 and forwards foreground `WM_INPUT`
///   for sided modifiers, `F10`, and `PrintScreen`.
/// - On Linux: clean non-Win32 stub; `egui::Event::Key` and `PointerButton::Extra1`/`Extra2`
///   drive native key capture directly inside `KeyCaptureModal`.
#[cfg(windows)]
pub struct HwndKeyCapture {
    hwnd: HWND,
    state_ptr: *mut CaptureState,
}

#[cfg(not(windows))]
pub struct HwndKeyCapture;

#[cfg(not(windows))]
impl HwndKeyCapture {
    pub fn install(_hwnd_raw: isize, _emitter: EventEmitter) -> Option<Self> {
        None
    }

    pub fn set_active(&self, _active: bool, _mode: Option<String>) {}
}

#[cfg(windows)]
impl HwndKeyCapture {
    pub fn install(hwnd_raw: isize, emitter: EventEmitter) -> Option<Self> {
        if hwnd_raw == 0 {
            return None;
        }
        let hwnd = HWND(hwnd_raw as *mut c_void);
        let state = Box::new(CaptureState {
            emitter,
            mode: Mutex::new(None),
            active: AtomicBool::new(false),
        });
        let state_ptr = Box::into_raw(state);
        let ok = unsafe {
            SetWindowSubclass(
                hwnd,
                Some(capture_subclass_proc),
                SUBCLASS_ID,
                state_ptr as usize,
            )
            .as_bool()
        };
        if ok {
            Some(Self { hwnd, state_ptr })
        } else {
            unsafe {
                drop(Box::from_raw(state_ptr));
            }
            None
        }
    }

    pub fn set_active(&self, active: bool, mode: Option<String>) {
        unsafe {
            let state = &*self.state_ptr;
            *state.mode.lock().unwrap() = mode;
            let prev = state.active.swap(active, Ordering::SeqCst);
            if active != prev {
                self.set_foreground_raw_keyboard(active);
            }
        }
    }

    fn set_foreground_raw_keyboard(&self, enable: bool) {
        let device = if enable {
            RAWINPUTDEVICE {
                usUsagePage: HID_USAGE_PAGE_GENERIC,
                usUsage: HID_USAGE_GENERIC_KEYBOARD,
                dwFlags: windows::Win32::UI::Input::RAWINPUTDEVICE_FLAGS(0),
                hwndTarget: self.hwnd,
            }
        } else {
            RAWINPUTDEVICE {
                usUsagePage: HID_USAGE_PAGE_GENERIC,
                usUsage: HID_USAGE_GENERIC_KEYBOARD,
                dwFlags: RIDEV_REMOVE,
                hwndTarget: HWND::default(),
            }
        };
        unsafe {
            let _ = RegisterRawInputDevices(
                &[device],
                std::mem::size_of::<RAWINPUTDEVICE>() as u32,
            );
        }
    }
}

#[cfg(windows)]
impl Drop for HwndKeyCapture {
    fn drop(&mut self) {
        self.set_active(false, None);
        unsafe {
            let _ = RemoveWindowSubclass(self.hwnd, Some(capture_subclass_proc), SUBCLASS_ID);
            if !self.state_ptr.is_null() {
                drop(Box::from_raw(self.state_ptr));
                self.state_ptr = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(windows)]
unsafe extern "system" fn capture_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid_subclass: usize,
    ref_data: usize,
) -> LRESULT {
    if ref_data == 0 {
        return unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    }
    let state = unsafe { &*(ref_data as *const CaptureState) };

    match msg {
        WM_APPCOMMAND => {
            let cmd = (((lparam.0 as usize) >> 16) & 0x0FFF) as u16;
            if cmd == APPCOMMAND_BROWSER_BACKWARD || cmd == APPCOMMAND_BROWSER_FORWARD {
                if state.active.load(Ordering::Relaxed) {
                    let vk = if cmd == APPCOMMAND_BROWSER_BACKWARD {
                        0x05u16 // Mouse4
                    } else {
                        0x06u16 // Mouse5
                    };
                    let mode = state.mode.lock().unwrap().clone();
                    state.emitter.emit(
                        "key_captured",
                        json!({
                            "vk": vk,
                            "scan_code": 0,
                            "extended": false,
                            "source": "wm_appcommand",
                            "mode": mode,
                        }),
                    );
                }
                return LRESULT(1);
            }
        }
        WM_SYSKEYDOWN => {
            if state.active.load(Ordering::Relaxed) {
                let raw_vk = (wparam.0 & 0xFFFF) as u16;
                let scan_code = (((lparam.0 as u32) >> 16) & 0xFF) as u16;
                let extended = (((lparam.0 as u32) >> 24) & 1) != 0;
                if raw_vk == 0x12 || raw_vk == 0x79 {
                    let vk = if raw_vk == 0x12 {
                        if extended { 0xA5 } else { 0xA4 }
                    } else {
                        raw_vk
                    };
                    let mode = state.mode.lock().unwrap().clone();
                    state.emitter.emit(
                        "key_captured",
                        json!({
                            "vk": vk,
                            "scan_code": scan_code,
                            "extended": extended,
                            "source": "wm_syskeydown",
                            "mode": mode,
                        }),
                    );
                    return LRESULT(0);
                }
            }
        }
        WM_INPUT => {
            if state.active.load(Ordering::Relaxed) && unsafe { GetForegroundWindow() == hwnd } {
                handle_foreground_raw_input(lparam, state);
            }
        }
        // WM_SIZE (0x0005) with SIZE_MINIMIZED (1): softly trim resident working set
        // immediately on minimize even while winit pauses frame repaints.
        0x0005 => {
            if wparam.0 == 1 {
                crate::host::window::trim_working_set_soft();
            }
        }
        _ => {}
    }

    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

#[cfg(windows)]
fn handle_foreground_raw_input(lparam: LPARAM, state: &CaptureState) {
    let mut size: u32 = 0;
    let hraw = HRAWINPUT(lparam.0 as *mut c_void);
    let header_sz = std::mem::size_of::<RAWINPUTHEADER>() as u32;
    let res = unsafe { GetRawInputData(hraw, RID_INPUT, None, &mut size, header_sz) };
    if res != 0 || size == 0 || size > 1024 {
        return;
    }
    let mut buf = vec![0u8; size as usize];
    let got = unsafe {
        GetRawInputData(
            hraw,
            RID_INPUT,
            Some(buf.as_mut_ptr().cast()),
            &mut size,
            header_sz,
        )
    };
    if got == u32::MAX || (got as usize) < std::mem::size_of::<RAWINPUT>() {
        return;
    }
    let raw = unsafe { &*(buf.as_ptr() as *const RAWINPUT) };
    if raw.header.dwType != 1 {
        return;
    }
    let kb = unsafe { raw.data.keyboard };
    if (kb.Flags & RI_KEY_BREAK) != 0 {
        return;
    }
    let extended = (kb.Flags & RI_KEY_E0) != 0;
    let raw_vk = kb.VKey;

    // Resolve sided modifiers + special keys (`LShift`/`RShift`, `LCtrl`/`RCtrl`, `LAlt`/`RAlt`,
    // `PrintScreen`, `F10`, `ScrollLock`, `CapsLock`, `Numpad*`) that egui::Event::Key does not
    // distinguish by left/right side.
    let resolved_vk = match raw_vk {
        0x10 => {
            // VK_SHIFT: scan code 0x36 = RShift, 0x2A = LShift
            if kb.MakeCode == 0x36 { 0xA1 } else { 0xA0 }
        }
        0x11 => {
            if extended { 0xA3 } else { 0xA2 }
        }
        0x12 => {
            if extended { 0xA5 } else { 0xA4 }
        }
        0x2C => 0x2C, // VK_SNAPSHOT (PrintScreen)
        0x79 => 0x79, // VK_F10
        0x91 => 0x91, // VK_SCROLL (ScrollLock)
        0x14 => 0x14, // VK_CAPITAL (CapsLock)
        0x60..=0x6F => raw_vk, // Numpad 0-9, *, +, -, ., /
        _ => return,
    };

    let mode = state.mode.lock().unwrap().clone();
    state.emitter.emit(
        "key_captured",
        json!({
            "vk": resolved_vk,
            "scan_code": kb.MakeCode,
            "extended": extended,
            "source": "wm_input",
            "mode": mode,
        }),
    );
}

/// On-demand gamepad button poll (Windows: Win32 XInput; Linux: safe non-blocking stub).
/// Call ONLY while Key Capture modal is open in `pad_single` or `pad_combo` mode
/// (ZERO idle polling!). Returns currently pressed canonical button names.
#[cfg(windows)]
pub fn poll_xinput_buttons() -> Vec<&'static str> {
    let mut pressed = Vec::new();
    for user_index in 0..4u32 {
        let mut state = XINPUT_STATE::default();
        let rc = unsafe { XInputGetState(user_index, &mut state) };
        if rc != 0 {
            continue;
        }
        let b = state.Gamepad.wButtons.0;
        let checks: &[(u16, &'static str)] = &[
            (XINPUT_GAMEPAD_A.0, "A"),
            (XINPUT_GAMEPAD_B.0, "B"),
            (XINPUT_GAMEPAD_X.0, "X"),
            (XINPUT_GAMEPAD_Y.0, "Y"),
            (XINPUT_GAMEPAD_LEFT_SHOULDER.0, "LB"),
            (XINPUT_GAMEPAD_RIGHT_SHOULDER.0, "RB"),
            (XINPUT_GAMEPAD_DPAD_UP.0, "Up"),
            (XINPUT_GAMEPAD_DPAD_DOWN.0, "Down"),
            (XINPUT_GAMEPAD_DPAD_LEFT.0, "Left"),
            (XINPUT_GAMEPAD_DPAD_RIGHT.0, "Right"),
            (XINPUT_GAMEPAD_START.0, "Start"),
            (XINPUT_GAMEPAD_BACK.0, "Back"),
            (XINPUT_GAMEPAD_LEFT_THUMB.0, "LS"),
            (XINPUT_GAMEPAD_RIGHT_THUMB.0, "RS"),
        ];
        for &(mask, name) in checks {
            if (b & mask) != 0 && !pressed.contains(&name) {
                pressed.push(name);
            }
        }
        if state.Gamepad.bLeftTrigger > 120 && !pressed.contains(&"LT") {
            pressed.push("LT");
        }
        if state.Gamepad.bRightTrigger > 120 && !pressed.contains(&"RT") {
            pressed.push("RT");
        }
        if !pressed.is_empty() {
            break;
        }
    }
    pressed
}

#[cfg(not(windows))]
pub fn poll_xinput_buttons() -> Vec<&'static str> {
    Vec::new()
}

/// Maps `egui::Key` to a Win32 Virtual-Key code for the native Key Capture modal.
pub fn egui_key_to_vk(key: egui::Key) -> Option<u16> {
    use egui::Key::*;
    Some(match key {
        A => 0x41,
        B => 0x42,
        C => 0x43,
        D => 0x44,
        E => 0x45,
        F => 0x46,
        G => 0x47,
        H => 0x48,
        I => 0x49,
        J => 0x4A,
        K => 0x4B,
        L => 0x4C,
        M => 0x4D,
        N => 0x4E,
        O => 0x4F,
        P => 0x50,
        Q => 0x51,
        R => 0x52,
        S => 0x53,
        T => 0x54,
        U => 0x55,
        V => 0x56,
        W => 0x57,
        X => 0x58,
        Y => 0x59,
        Z => 0x5A,
        Num0 => 0x30,
        Num1 => 0x31,
        Num2 => 0x32,
        Num3 => 0x33,
        Num4 => 0x34,
        Num5 => 0x35,
        Num6 => 0x36,
        Num7 => 0x37,
        Num8 => 0x38,
        Num9 => 0x39,
        F1 => 0x70,
        F2 => 0x71,
        F3 => 0x72,
        F4 => 0x73,
        F5 => 0x74,
        F6 => 0x75,
        F7 => 0x76,
        F8 => 0x77,
        F9 => 0x78,
        F10 => 0x79,
        F11 => 0x7A,
        F12 => 0x7B,
        Space => 0x20,
        Enter => 0x0D,
        Backspace => 0x08,
        Tab => 0x09,
        Escape => 0x1B,
        Delete => 0x2E,
        Insert => 0x2D,
        Home => 0x24,
        End => 0x23,
        PageUp => 0x21,
        PageDown => 0x22,
        ArrowUp => 0x26,
        ArrowDown => 0x28,
        ArrowLeft => 0x25,
        ArrowRight => 0x27,
        Comma => 0xBC,
        Period => 0xBE,
        Slash => 0xBF,
        Backslash => 0xDC,
        Semicolon => 0xBA,
        Quote => 0xDE,
        OpenBracket => 0xDB,
        CloseBracket => 0xDD,
        Minus => 0xBD,
        Equals | Plus => 0xBB,
        Backtick => 0xC0,
        _ => return None,
    })
}
