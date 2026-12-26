use serde::Serialize;
use serde_json::{Value, json};

/// Pseudo virtual keys matching `source/crates/hustler-input/src/mnk.rs:108-109`.
pub const VK_WHEEL_UP: u16 = 0x0E;
pub const VK_WHEEL_DOWN: u16 = 0x0F;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct KeyDef {
    /// Win32 VK code (or pseudo-VK `0x0E`/`0x0F` for mouse wheel).
    pub vk: u16,
    /// Decimal Win32 VK for `ViceHook.ini` / `DrivingOverhaul.ini` (`None` for wheel & synthetic F13..F23).
    pub vk_decimal: Option<u16>,
    /// WebView2 `KeyboardEvent.code` (or `"Mouse1"`..`"Mouse5"`, `"WheelUp"`, `"WheelDown"`).
    pub dom_code: &'static str,
    /// Human-readable UI label.
    pub display_label: &'static str,
    /// TrueKeys `bin/truekeys.ini` canonical key name.
    pub truekeys_name: &'static str,
    /// Hustler `bindings.ini` canonical key name (`mnk.rs:703`).
    pub hustler_name: &'static str,
    /// Kerosene `settings.ini` canonical key name (uses spaces: `"Page Up"`, `"Num 9"`, `"Scroll Lock"`).
    pub kerosene_name: Option<&'static str>,
    /// True for TrueKeys synthetic native plumbing keys `F13..F23` (never physical capture targets).
    pub is_synthetic_truekeys: bool,
    /// True for real Win32 `GetAsyncKeyState` VKs (valid for `vk_only` mode).
    pub is_real_vk: bool,
    /// True for Shift/Ctrl/Alt keys.
    pub is_modifier: bool,
}

macro_rules! alpha_key {
    ($ch:literal, $vk:expr, $dom:literal, $kero:expr) => {
        KeyDef {
            vk: $vk,
            vk_decimal: Some($vk),
            dom_code: $dom,
            display_label: $ch,
            truekeys_name: $ch,
            hustler_name: $ch,
            kerosene_name: $kero,
            is_synthetic_truekeys: false,
            is_real_vk: true,
            is_modifier: false,
        }
    };
}

macro_rules! digit_key {
    ($ch:literal, $vk:expr, $dom:literal) => {
        KeyDef {
            vk: $vk,
            vk_decimal: Some($vk),
            dom_code: $dom,
            display_label: $ch,
            truekeys_name: $ch,
            hustler_name: $ch,
            kerosene_name: Some($ch),
            is_synthetic_truekeys: false,
            is_real_vk: true,
            is_modifier: false,
        }
    };
}

macro_rules! fn_key {
    ($name:literal, $vk:expr, $kero:expr, $synth:expr) => {
        KeyDef {
            vk: $vk,
            vk_decimal: if $synth { None } else { Some($vk) },
            dom_code: $name,
            display_label: $name,
            truekeys_name: $name,
            hustler_name: $name,
            kerosene_name: $kero,
            is_synthetic_truekeys: $synth,
            is_real_vk: !$synth,
            is_modifier: false,
        }
    };
}

macro_rules! numpad_digit {
    ($tk:literal, $kero:expr, $disp:literal, $dom:literal, $vk:expr) => {
        KeyDef {
            vk: $vk,
            vk_decimal: Some($vk),
            dom_code: $dom,
            display_label: $disp,
            truekeys_name: $tk,
            hustler_name: $tk,
            kerosene_name: $kero,
            is_synthetic_truekeys: false,
            is_real_vk: true,
            is_modifier: false,
        }
    };
}

pub const KEY_TABLE: &[KeyDef] = &[
    // Mouse buttons & wheel
    KeyDef { vk: 0x01, vk_decimal: Some(1), dom_code: "Mouse1", display_label: "Mouse 1 (LMB)", truekeys_name: "Mouse1", hustler_name: "Mouse1", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x02, vk_decimal: Some(2), dom_code: "Mouse2", display_label: "Mouse 2 (RMB)", truekeys_name: "Mouse2", hustler_name: "Mouse2", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x04, vk_decimal: Some(4), dom_code: "Mouse3", display_label: "Mouse 3 (MMB)", truekeys_name: "Mouse3", hustler_name: "Mouse3", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x05, vk_decimal: Some(5), dom_code: "Mouse4", display_label: "Mouse 4 (Back)", truekeys_name: "Mouse4", hustler_name: "Mouse4", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x06, vk_decimal: Some(6), dom_code: "Mouse5", display_label: "Mouse 5 (Forward)", truekeys_name: "Mouse5", hustler_name: "Mouse5", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: VK_WHEEL_UP, vk_decimal: None, dom_code: "WheelUp", display_label: "Wheel Up", truekeys_name: "WheelUp", hustler_name: "WheelUp", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: false, is_modifier: false },
    KeyDef { vk: VK_WHEEL_DOWN, vk_decimal: None, dom_code: "WheelDown", display_label: "Wheel Down", truekeys_name: "WheelDown", hustler_name: "WheelDown", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: false, is_modifier: false },

    // Core control / navigation keys
    KeyDef { vk: 0x08, vk_decimal: Some(8), dom_code: "Backspace", display_label: "Backspace", truekeys_name: "Backspace", hustler_name: "Backspace", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x09, vk_decimal: Some(9), dom_code: "Tab", display_label: "Tab", truekeys_name: "Tab", hustler_name: "Tab", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x0D, vk_decimal: Some(13), dom_code: "Enter", display_label: "Enter", truekeys_name: "Enter", hustler_name: "Enter", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x13, vk_decimal: Some(19), dom_code: "Pause", display_label: "Pause", truekeys_name: "Pause", hustler_name: "0x13", kerosene_name: Some("Pause"), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x14, vk_decimal: Some(20), dom_code: "CapsLock", display_label: "Caps Lock", truekeys_name: "CapsLock", hustler_name: "CapsLock", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x1B, vk_decimal: Some(27), dom_code: "Escape", display_label: "Esc", truekeys_name: "Esc", hustler_name: "Esc", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x20, vk_decimal: Some(32), dom_code: "Space", display_label: "Space", truekeys_name: "Space", hustler_name: "Space", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x21, vk_decimal: Some(33), dom_code: "PageUp", display_label: "Page Up", truekeys_name: "PageUp", hustler_name: "PageUp", kerosene_name: Some("Page Up"), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x22, vk_decimal: Some(34), dom_code: "PageDown", display_label: "Page Down", truekeys_name: "PageDown", hustler_name: "PageDown", kerosene_name: Some("Page Down"), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x23, vk_decimal: Some(35), dom_code: "End", display_label: "End", truekeys_name: "End", hustler_name: "End", kerosene_name: Some("End"), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x24, vk_decimal: Some(36), dom_code: "Home", display_label: "Home", truekeys_name: "Home", hustler_name: "Home", kerosene_name: Some("Home"), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x25, vk_decimal: Some(37), dom_code: "ArrowLeft", display_label: "Left Arrow", truekeys_name: "Left", hustler_name: "Left", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x26, vk_decimal: Some(38), dom_code: "ArrowUp", display_label: "Up Arrow", truekeys_name: "Up", hustler_name: "Up", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x27, vk_decimal: Some(39), dom_code: "ArrowRight", display_label: "Right Arrow", truekeys_name: "Right", hustler_name: "Right", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x28, vk_decimal: Some(40), dom_code: "ArrowDown", display_label: "Down Arrow", truekeys_name: "Down", hustler_name: "Down", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x2C, vk_decimal: Some(44), dom_code: "PrintScreen", display_label: "Print Screen", truekeys_name: "PrintScreen", hustler_name: "0x2C", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x2D, vk_decimal: Some(45), dom_code: "Insert", display_label: "Insert", truekeys_name: "Insert", hustler_name: "Insert", kerosene_name: Some("Insert"), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x2E, vk_decimal: Some(46), dom_code: "Delete", display_label: "Delete", truekeys_name: "Delete", hustler_name: "Delete", kerosene_name: Some("Delete"), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x91, vk_decimal: Some(145), dom_code: "ScrollLock", display_label: "Scroll Lock", truekeys_name: "ScrollLock", hustler_name: "0x91", kerosene_name: Some("Scroll Lock"), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },

    // Sided & generic modifiers
    KeyDef { vk: 0xA0, vk_decimal: Some(160), dom_code: "ShiftLeft", display_label: "Left Shift", truekeys_name: "LShift", hustler_name: "LShift", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: true },
    KeyDef { vk: 0xA1, vk_decimal: Some(161), dom_code: "ShiftRight", display_label: "Right Shift", truekeys_name: "RShift", hustler_name: "RShift", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: true },
    KeyDef { vk: 0x10, vk_decimal: Some(16), dom_code: "Shift", display_label: "Shift (Any)", truekeys_name: "LShift", hustler_name: "Shift", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: true },
    KeyDef { vk: 0xA2, vk_decimal: Some(162), dom_code: "ControlLeft", display_label: "Left Ctrl", truekeys_name: "LCtrl", hustler_name: "LCtrl", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: true },
    KeyDef { vk: 0xA3, vk_decimal: Some(163), dom_code: "ControlRight", display_label: "Right Ctrl", truekeys_name: "RCtrl", hustler_name: "RCtrl", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: true },
    KeyDef { vk: 0x11, vk_decimal: Some(17), dom_code: "Control", display_label: "Ctrl (Any)", truekeys_name: "LCtrl", hustler_name: "Ctrl", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: true },
    KeyDef { vk: 0xA4, vk_decimal: Some(164), dom_code: "AltLeft", display_label: "Left Alt", truekeys_name: "LAlt", hustler_name: "LAlt", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: true },
    KeyDef { vk: 0xA5, vk_decimal: Some(165), dom_code: "AltRight", display_label: "Right Alt", truekeys_name: "RAlt", hustler_name: "RAlt", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: true },
    KeyDef { vk: 0x12, vk_decimal: Some(18), dom_code: "Alt", display_label: "Alt (Any)", truekeys_name: "LAlt", hustler_name: "Alt", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: true },

    // Digits 0-9
    digit_key!("0", 0x30, "Digit0"),
    digit_key!("1", 0x31, "Digit1"),
    digit_key!("2", 0x32, "Digit2"),
    digit_key!("3", 0x33, "Digit3"),
    digit_key!("4", 0x34, "Digit4"),
    digit_key!("5", 0x35, "Digit5"),
    digit_key!("6", 0x36, "Digit6"),
    digit_key!("7", 0x37, "Digit7"),
    digit_key!("8", 0x38, "Digit8"),
    digit_key!("9", 0x39, "Digit9"),

    // Letters A-Z (Kerosene allows B-Z excluding W/A/S/D per Kerosene/settings.ini:4)
    alpha_key!("A", 0x41, "KeyA", None),
    alpha_key!("B", 0x42, "KeyB", Some("B")),
    alpha_key!("C", 0x43, "KeyC", Some("C")),
    alpha_key!("D", 0x44, "KeyD", None),
    alpha_key!("E", 0x45, "KeyE", Some("E")),
    alpha_key!("F", 0x46, "KeyF", Some("F")),
    alpha_key!("G", 0x47, "KeyG", Some("G")),
    alpha_key!("H", 0x48, "KeyH", Some("H")),
    alpha_key!("I", 0x49, "KeyI", Some("I")),
    alpha_key!("J", 0x4A, "KeyJ", Some("J")),
    alpha_key!("K", 0x4B, "KeyK", Some("K")),
    alpha_key!("L", 0x4C, "KeyL", Some("L")),
    alpha_key!("M", 0x4D, "KeyM", Some("M")),
    alpha_key!("N", 0x4E, "KeyN", Some("N")),
    alpha_key!("O", 0x4F, "KeyO", Some("O")),
    alpha_key!("P", 0x50, "KeyP", Some("P")),
    alpha_key!("Q", 0x51, "KeyQ", Some("Q")),
    alpha_key!("R", 0x52, "KeyR", Some("R")),
    alpha_key!("S", 0x53, "KeyS", None),
    alpha_key!("T", 0x54, "KeyT", Some("T")),
    alpha_key!("U", 0x55, "KeyU", Some("U")),
    alpha_key!("V", 0x56, "KeyV", Some("V")),
    alpha_key!("W", 0x57, "KeyW", None),
    alpha_key!("X", 0x58, "KeyX", Some("X")),
    alpha_key!("Y", 0x59, "KeyY", Some("Y")),
    alpha_key!("Z", 0x5A, "KeyZ", Some("Z")),

    // Numpad
    numpad_digit!("Num0", None, "Numpad 0", "Numpad0", 0x60),
    numpad_digit!("Num1", None, "Numpad 1", "Numpad1", 0x61),
    numpad_digit!("Num2", None, "Numpad 2", "Numpad2", 0x62),
    numpad_digit!("Num3", None, "Numpad 3", "Numpad3", 0x63),
    numpad_digit!("Num4", None, "Numpad 4", "Numpad4", 0x64),
    numpad_digit!("Num5", None, "Numpad 5", "Numpad5", 0x65),
    numpad_digit!("Num6", None, "Numpad 6", "Numpad6", 0x66),
    numpad_digit!("Num7", None, "Numpad 7", "Numpad7", 0x67),
    numpad_digit!("Num8", None, "Numpad 8", "Numpad8", 0x68),
    numpad_digit!("Num9", Some("Num 9"), "Numpad 9", "Numpad9", 0x69),
    KeyDef { vk: 0x6A, vk_decimal: Some(106), dom_code: "NumpadMultiply", display_label: "Numpad *", truekeys_name: "NumMultiply", hustler_name: "0x6A", kerosene_name: Some("Num *"), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x6B, vk_decimal: Some(107), dom_code: "NumpadAdd", display_label: "Numpad +", truekeys_name: "NumAdd", hustler_name: "0x6B", kerosene_name: Some("Num +"), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x6D, vk_decimal: Some(109), dom_code: "NumpadSubtract", display_label: "Numpad -", truekeys_name: "NumSubtract", hustler_name: "0x6D", kerosene_name: Some("Num -"), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x6E, vk_decimal: Some(110), dom_code: "NumpadDecimal", display_label: "Numpad .", truekeys_name: "NumDecimal", hustler_name: "0x6E", kerosene_name: Some("Num ."), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0x6F, vk_decimal: Some(111), dom_code: "NumpadDivide", display_label: "Numpad /", truekeys_name: "NumDivide", hustler_name: "0x6F", kerosene_name: Some("Num /"), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },

    // Function keys F1-F12 (real) & F13-F23 (TrueKeys synthetic plumbing)
    fn_key!("F1", 0x70, Some("F1"), false),
    fn_key!("F2", 0x71, Some("F2"), false),
    fn_key!("F3", 0x72, Some("F3"), false),
    fn_key!("F4", 0x73, Some("F4"), false),
    fn_key!("F5", 0x74, Some("F5"), false),
    fn_key!("F6", 0x75, Some("F6"), false),
    fn_key!("F7", 0x76, Some("F7"), false),
    fn_key!("F8", 0x77, Some("F8"), false),
    fn_key!("F9", 0x78, Some("F9"), false),
    fn_key!("F10", 0x79, Some("F10"), false),
    fn_key!("F11", 0x7A, Some("F11"), false),
    fn_key!("F12", 0x7B, Some("F12"), false),
    fn_key!("F13", 0x7C, None, true),
    fn_key!("F14", 0x7D, None, true),
    fn_key!("F15", 0x7E, None, true),
    fn_key!("F16", 0x7F, None, true),
    fn_key!("F17", 0x80, None, true),
    fn_key!("F18", 0x81, None, true),
    fn_key!("F19", 0x82, None, true),
    fn_key!("F20", 0x83, None, true),
    fn_key!("F21", 0x84, None, true),
    fn_key!("F22", 0x85, None, true),
    fn_key!("F23", 0x86, None, true),

    // OEM Punctuation
    KeyDef { vk: 0xBA, vk_decimal: Some(186), dom_code: "Semicolon", display_label: ";", truekeys_name: "Semicolon", hustler_name: "Semicolon", kerosene_name: Some(";"), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0xBB, vk_decimal: Some(187), dom_code: "Equal", display_label: "=", truekeys_name: "Equals", hustler_name: "Equals", kerosene_name: Some("="), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0xBC, vk_decimal: Some(188), dom_code: "Comma", display_label: ",", truekeys_name: "Comma", hustler_name: "Comma", kerosene_name: Some(","), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0xBD, vk_decimal: Some(189), dom_code: "Minus", display_label: "-", truekeys_name: "Minus", hustler_name: "Minus", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0xBE, vk_decimal: Some(190), dom_code: "Period", display_label: ".", truekeys_name: "Period", hustler_name: "Period", kerosene_name: Some("."), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0xBF, vk_decimal: Some(191), dom_code: "Slash", display_label: "/", truekeys_name: "Slash", hustler_name: "Slash", kerosene_name: Some("/"), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0xC0, vk_decimal: Some(192), dom_code: "Backquote", display_label: "`", truekeys_name: "Grave", hustler_name: "Grave", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0xDB, vk_decimal: Some(219), dom_code: "BracketLeft", display_label: "[", truekeys_name: "LBracket", hustler_name: "LBracket", kerosene_name: Some("["), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0xDC, vk_decimal: Some(220), dom_code: "Backslash", display_label: "\\", truekeys_name: "Backslash", hustler_name: "Backslash", kerosene_name: None, is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0xDD, vk_decimal: Some(221), dom_code: "BracketRight", display_label: "]", truekeys_name: "RBracket", hustler_name: "RBracket", kerosene_name: Some("]"), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
    KeyDef { vk: 0xDE, vk_decimal: Some(222), dom_code: "Quote", display_label: "'", truekeys_name: "Quote", hustler_name: "Quote", kerosene_name: Some("'"), is_synthetic_truekeys: false, is_real_vk: true, is_modifier: false },
];

/// DrivingOverhaul gamepad button indices (verified from `DrivingOverhaul.asi` strings).
pub const DRIVING_OVERHAUL_PAD_BUTTONS: &[(u8, &str)] = &[
    (0, "Off"),
    (1, "Pad A"),
    (2, "Pad B"),
    (3, "Pad X"),
    (4, "Pad Y"),
    (5, "Pad LB"),
    (6, "Pad RB"),
    (7, "Pad Up"),
    (8, "Pad Down"),
    (9, "Pad Left"),
    (10, "Pad Right"),
];

/// Kerosene 2-button pad combo tokens (`Kerosene/settings.ini:14`).
pub const KEROSENE_PAD_BUTTONS: &[&str] = &[
    "A", "B", "X", "Y", "LB", "RB", "LT", "RT", "LS", "RS", "View", "Menu", "Up", "Down", "Left",
    "Right",
];

/// TrueKeys `pad:<X>` targets (`bin/truekeys.ini:21-22`).
pub const TRUEKEYS_PAD_INPUTS: &[&str] = &[
    "A", "B", "X", "Y", "LB", "RB", "LS", "RS", "UP", "DOWN", "LEFT", "RIGHT", "MENU", "VIEW",
    "LT", "RT", "LS_UP", "LS_DOWN", "LS_LEFT", "LS_RIGHT", "RS_UP", "RS_DOWN", "RS_LEFT",
    "RS_RIGHT",
];

pub fn lookup_by_vk(vk: u16) -> Option<&'static KeyDef> {
    KEY_TABLE.iter().find(|k| k.vk == vk)
}

pub fn lookup_by_dom_code(code: &str) -> Option<&'static KeyDef> {
    let trimmed = code.trim();
    KEY_TABLE
        .iter()
        .find(|k| k.dom_code.eq_ignore_ascii_case(trimmed))
}

/// Resolves any key representation across all 4 dialects:
/// - TrueKeys (`LShift`, `Mouse1`, `WheelUp`, `PageUp`, `Num8`, `Comma`)
/// - Hustler (`Shift`, `Ctrl`, `Alt`, `LMB`, `RMB`, `Return`, `PgUp`, `0x91`, `0xA0`)
/// - Kerosene (`Page Up`, `Page Down`, `Num 9`, `Num *`, `Scroll Lock`, `;`, `[`, `=`)
/// - Decimal VK integers (`145`, `36`, `35`, `113`, `116`, `45`)
pub fn lookup_by_any_name(raw: &str) -> Option<&'static KeyDef> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }

    // Hex VK: 0x..
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        if let Ok(vk) = u16::from_str_radix(hex, 16) {
            return lookup_by_vk(vk);
        }
    }

    // Multi-digit decimal VK (avoid confusing single digit key '0'..'9'!)
    if s.len() >= 2 && s.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(vk) = s.parse::<u16>() {
            return lookup_by_vk(vk);
        }
    }

    // Direct match across canonical names
    if let Some(found) = KEY_TABLE.iter().find(|k| {
        k.truekeys_name.eq_ignore_ascii_case(s)
            || k.hustler_name.eq_ignore_ascii_case(s)
            || k.dom_code.eq_ignore_ascii_case(s)
            || k.display_label.eq_ignore_ascii_case(s)
            || k.kerosene_name
                .is_some_and(|kn| kn.eq_ignore_ascii_case(s))
    }) {
        return Some(found);
    }

    // Common aliases from `mnk.rs:627-700` & user conventions
    let upper = s.to_ascii_uppercase();
    let vk: u16 = match upper.as_str() {
        "LMB" | "LEFTMOUSE" | "MOUSE_LEFT" => 0x01,
        "RMB" | "RIGHTMOUSE" | "MOUSE_RIGHT" => 0x02,
        "MMB" | "MIDDLEMOUSE" => 0x04,
        "XBUTTON1" | "MOUSE_BACK" => 0x05,
        "XBUTTON2" | "MOUSE_FORWARD" => 0x06,
        "BACK" => 0x08,
        "RETURN" => 0x0D,
        "LEFT_SHIFT" | "LEFTSHIFT" => 0xA0,
        "RIGHT_SHIFT" | "RIGHTSHIFT" => 0xA1,
        "CONTROL" => 0x11,
        "LCONTROL" | "LEFT_CTRL" | "LEFTCTRL" => 0xA2,
        "RCONTROL" | "RIGHT_CTRL" | "RIGHTCTRL" => 0xA3,
        "MENU" => 0x12,
        "LMENU" | "LEFT_ALT" | "LEFTALT" => 0xA4,
        "RMENU" | "RIGHT_ALT" | "RIGHTALT" => 0xA5,
        "CAPS" => 0x14,
        "ESCAPE" => 0x1B,
        "SPACEBAR" => 0x20,
        "PGUP" | "PAGE_UP" => 0x21,
        "PGDN" | "PAGE_DOWN" => 0x22,
        "ARROW_LEFT" => 0x25,
        "ARROW_UP" => 0x26,
        "ARROW_RIGHT" => 0x27,
        "ARROW_DOWN" => 0x28,
        "INS" => 0x2D,
        "DEL" => 0x2E,
        "SCROLL_LOCK" | "SCRLK" => 0x91,
        "PRTSC" | "PRINT_SCREEN" | "SNAPSHOT" => 0x2C,
        "NUMPAD0" | "NUM 0" => 0x60,
        "NUMPAD1" | "NUM 1" => 0x61,
        "NUMPAD2" | "NUM 2" => 0x62,
        "NUMPAD3" | "NUM 3" => 0x63,
        "NUMPAD4" | "NUM 4" => 0x64,
        "NUMPAD5" | "NUM 5" => 0x65,
        "NUMPAD6" | "NUM 6" => 0x66,
        "NUMPAD7" | "NUM 7" => 0x67,
        "NUMPAD8" | "NUM 8" => 0x68,
        "NUMPAD9" | "NUM 9" => 0x69,
        "PLUS" => 0xBB,
        "DOT" => 0xBE,
        "TILDE" => 0xC0,
        "APOSTROPHE" => 0xDE,
        _ => return None,
    };
    lookup_by_vk(vk)
}

/// Resolves a numeric VK (as stored in `ViceHook.ini` / `DrivingOverhaul.ini`) to a display label.
pub fn vk_decimal_label(vk: u16) -> String {
    if vk == 0 {
        return "Disabled (0)".to_string();
    }
    if let Some(def) = lookup_by_vk(vk) {
        format!("{} ({})", def.display_label, vk)
    } else {
        format!("VK {vk} (0x{vk:02X})")
    }
}

/// Validates and canonicalizes a Kerosene standalone hotkey (`auto`, `none`, or valid `kerosene_name`).
pub fn canonicalize_kerosene_hotkey(raw: &str, allow_none: bool) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("auto") {
        return Ok("auto".to_string());
    }
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return if allow_none {
            Ok("none".to_string())
        } else {
            Err("menu_key cannot be set to `none`".to_string())
        };
    }
    let def = lookup_by_any_name(trimmed)
        .ok_or_else(|| format!("Unrecognized Kerosene key `{trimmed}`"))?;
    let kname = def.kerosene_name.ok_or_else(|| {
        format!(
            "Key `{}` is not accepted as a Kerosene standalone hotkey (W/A/S/D, modifiers, mouse, and F13+ are excluded)",
            def.display_label
        )
    })?;
    Ok(kname.to_string())
}

/// Validates and canonicalizes a Kerosene chord for `keybind.N`: `[Ctrl+][Alt+][Shift+]<key>` or `none`.
pub fn canonicalize_kerosene_chord(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Ok("none".to_string());
    }
    let parts: Vec<&str> = trimmed.split('+').map(|p| p.trim()).collect();
    if parts.is_empty() {
        return Ok("none".to_string());
    }
    let mut has_ctrl = false;
    let mut has_alt = false;
    let mut has_shift = false;
    let main_part = *parts.last().unwrap();
    for &m in &parts[..parts.len() - 1] {
        match m.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "lctrl" | "rctrl" => has_ctrl = true,
            "alt" | "lalt" | "ralt" => has_alt = true,
            "shift" | "lshift" | "rshift" => has_shift = true,
            _ => return Err(format!("Unsupported Kerosene chord modifier `{m}`")),
        }
    }
    let def = lookup_by_any_name(main_part)
        .ok_or_else(|| format!("Unknown Kerosene chord key `{main_part}`"))?;
    let key_str = def
        .kerosene_name
        .unwrap_or(def.truekeys_name);
    let mut out = String::new();
    if has_ctrl {
        out.push_str("Ctrl+");
    }
    if has_alt {
        out.push_str("Alt+");
    }
    if has_shift {
        out.push_str("Shift+");
    }
    out.push_str(key_str);
    Ok(out)
}

/// Validates and canonicalizes a Kerosene 2-button pad combo (`auto`, `none`, or `<Btn1>+<Btn2>`).
pub fn canonicalize_kerosene_pad_combo(raw: &str, allow_auto: bool) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("auto") {
        return if allow_auto {
            Ok("auto".to_string())
        } else {
            Err("Only `menu_pad` supports `auto`".to_string())
        };
    }
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Ok("none".to_string());
    }
    let parts: Vec<&str> = trimmed.split('+').map(|p| p.trim()).collect();
    if parts.len() != 2 {
        return Err(format!(
            "Kerosene pad combo `{trimmed}` must be two buttons joined by `+` (e.g. `RB+Left`), `none`, or `auto`"
        ));
    }
    let find_btn = |token: &str| -> Result<&'static str, String> {
        KEROSENE_PAD_BUTTONS
            .iter()
            .copied()
            .find(|b| b.eq_ignore_ascii_case(token))
            .ok_or_else(|| format!("Unknown Kerosene pad button `{token}`"))
    };
    let a = find_btn(parts[0])?;
    let b = find_btn(parts[1])?;
    if a == b {
        return Err(format!("Kerosene pad combo cannot repeat `{a}` twice"));
    }
    Ok(format!("{a}+{b}"))
}

/// True for Hustler program-reserved keys (`F5..F10`, `source/crates/hustler-input/src/keys.rs:32`).
pub const fn is_hustler_program_key(vk: u16) -> bool {
    matches!(vk, 0x74..=0x79)
}

/// True for TrueKeys synthetic plumbing keys (`F13..F23`).
pub const fn is_truekeys_synthetic_vk(vk: u16) -> bool {
    matches!(vk, 0x7C..=0x86)
}

pub fn key_table_json() -> Value {
    json!({
        "keys": KEY_TABLE,
        "driving_overhaul_pad_buttons": DRIVING_OVERHAUL_PAD_BUTTONS
            .iter()
            .map(|(id, label)| json!({ "id": id, "label": label }))
            .collect::<Vec<_>>(),
        "kerosene_pad_buttons": KEROSENE_PAD_BUTTONS,
        "truekeys_pad_inputs": TRUEKEYS_PAD_INPUTS,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_dialect_lookup_and_formatting() {
        let scrl = lookup_by_any_name("145").unwrap();
        assert_eq!(scrl.vk, 0x91);
        assert_eq!(scrl.vk_decimal, Some(145));
        assert_eq!(scrl.truekeys_name, "ScrollLock");
        assert_eq!(scrl.hustler_name, "0x91");
        assert_eq!(scrl.kerosene_name, Some("Scroll Lock"));

        let pgup = lookup_by_any_name("Page Up").unwrap();
        assert_eq!(pgup.vk, 0x21);
        assert_eq!(pgup.truekeys_name, "PageUp");
        assert_eq!(pgup.hustler_name, "PageUp");
        assert_eq!(pgup.kerosene_name, Some("Page Up"));
        assert_eq!(pgup.vk_decimal, Some(33));

        let num9 = lookup_by_any_name("Num 9").unwrap();
        assert_eq!(num9.truekeys_name, "Num9");
        assert_eq!(num9.kerosene_name, Some("Num 9"));
        assert_eq!(num9.vk_decimal, Some(105));

        let lshift = lookup_by_dom_code("ShiftLeft").unwrap();
        assert_eq!(lshift.truekeys_name, "LShift");
        assert_eq!(lshift.hustler_name, "LShift");
        assert_eq!(lshift.vk_decimal, Some(160));
        assert!(lshift.is_modifier);

        let wheel = lookup_by_any_name("WheelUp").unwrap();
        assert!(!wheel.is_real_vk);
        assert_eq!(wheel.vk_decimal, None);

        let f14 = lookup_by_any_name("F14").unwrap();
        assert!(f14.is_synthetic_truekeys);
        assert_eq!(f14.vk_decimal, None);
    }

    #[test]
    fn kerosene_canonicalizers_enforce_constraints() {
        assert_eq!(canonicalize_kerosene_hotkey("PageUp", true).unwrap(), "Page Up");
        assert_eq!(canonicalize_kerosene_hotkey("ScrollLock", true).unwrap(), "Scroll Lock");
        assert_eq!(canonicalize_kerosene_hotkey("Num9", true).unwrap(), "Num 9");
        assert!(canonicalize_kerosene_hotkey("none", false).is_err());
        assert!(canonicalize_kerosene_hotkey("W", true).is_err());
        assert_eq!(canonicalize_kerosene_chord("shift+ctrl+PageUp").unwrap(), "Ctrl+Shift+Page Up");
        assert_eq!(canonicalize_kerosene_pad_combo("rb+left", false).unwrap(), "RB+Left");
        assert!(canonicalize_kerosene_pad_combo("RB+RB", false).is_err());
    }
}
