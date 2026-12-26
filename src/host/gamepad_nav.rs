use std::time::{Duration, Instant};

const STICK_DEADZONE: i16 = 9_500;
const SCROLL_DEADZONE: i16 = 7_500;
const INITIAL_REPEAT_DELAY: Duration = Duration::from_millis(380);
const REPEAT_INTERVAL: Duration = Duration::from_millis(115);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GamepadSnapshot {
    pub slot: u32,
    pub dpad_up: bool,
    pub dpad_down: bool,
    pub dpad_left: bool,
    pub dpad_right: bool,
    pub a: bool,
    pub b: bool,
    pub x: bool,
    pub y: bool,
    pub lb: bool,
    pub rb: bool,
    pub start: bool,
    pub back: bool,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
}

impl GamepadSnapshot {
    pub fn nav_up(&self) -> bool {
        self.dpad_up || self.ly > STICK_DEADZONE
    }
    pub fn nav_down(&self) -> bool {
        self.dpad_down || self.ly < -STICK_DEADZONE
    }
    pub fn nav_left(&self) -> bool {
        self.dpad_left || self.lx < -STICK_DEADZONE
    }
    pub fn nav_right(&self) -> bool {
        self.dpad_right || self.lx > STICK_DEADZONE
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GamepadNavAction {
    PrevRoute,
    NextRoute,
    MoveFocus(egui::FocusDirection),
    ScrollY(f32),
    Activate,
    Back,
    QuickLaunch,
}

#[cfg(windows)]
pub fn poll_nav_gamepad() -> Option<GamepadSnapshot> {
    use windows::Win32::UI::Input::XboxController::{
        XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_BACK, XINPUT_GAMEPAD_DPAD_DOWN,
        XINPUT_GAMEPAD_DPAD_LEFT, XINPUT_GAMEPAD_DPAD_RIGHT, XINPUT_GAMEPAD_DPAD_UP,
        XINPUT_GAMEPAD_LEFT_SHOULDER, XINPUT_GAMEPAD_RIGHT_SHOULDER, XINPUT_GAMEPAD_START,
        XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y, XINPUT_STATE, XInputGetState,
    };

    for slot in 0..4u32 {
        let mut state = XINPUT_STATE::default();
        let rc = unsafe { XInputGetState(slot, &mut state) };
        if rc != 0 {
            continue;
        }
        let b = state.Gamepad.wButtons.0;
        return Some(GamepadSnapshot {
            slot,
            dpad_up: (b & XINPUT_GAMEPAD_DPAD_UP.0) != 0,
            dpad_down: (b & XINPUT_GAMEPAD_DPAD_DOWN.0) != 0,
            dpad_left: (b & XINPUT_GAMEPAD_DPAD_LEFT.0) != 0,
            dpad_right: (b & XINPUT_GAMEPAD_DPAD_RIGHT.0) != 0,
            a: (b & XINPUT_GAMEPAD_A.0) != 0,
            b: (b & XINPUT_GAMEPAD_B.0) != 0,
            x: (b & XINPUT_GAMEPAD_X.0) != 0,
            y: (b & XINPUT_GAMEPAD_Y.0) != 0,
            lb: (b & XINPUT_GAMEPAD_LEFT_SHOULDER.0) != 0,
            rb: (b & XINPUT_GAMEPAD_RIGHT_SHOULDER.0) != 0,
            start: (b & XINPUT_GAMEPAD_START.0) != 0,
            back: (b & XINPUT_GAMEPAD_BACK.0) != 0,
            lx: state.Gamepad.sThumbLX,
            ly: state.Gamepad.sThumbLY,
            rx: state.Gamepad.sThumbRX,
            ry: state.Gamepad.sThumbRY,
        });
    }
    None
}

#[cfg(not(windows))]
pub fn poll_nav_gamepad() -> Option<GamepadSnapshot> {
    None
}

#[cfg(windows)]
fn is_hwnd_foreground(hwnd_raw: isize) -> bool {
    use std::ffi::c_void;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    if hwnd_raw == 0 {
        return true;
    }
    unsafe { GetForegroundWindow() == HWND(hwnd_raw as *mut c_void) }
}

#[cfg(not(windows))]
fn is_hwnd_foreground(_hwnd_raw: isize) -> bool {
    true
}

#[derive(Debug, Default)]
struct HoldRepeater {
    held: bool,
    next_fire: Option<Instant>,
}

impl HoldRepeater {
    fn reset(&mut self) {
        self.held = false;
        self.next_fire = None;
    }

    fn update(&mut self, down: bool, now: Instant) -> bool {
        if !down {
            self.reset();
            return false;
        }
        if !self.held {
            self.held = true;
            self.next_fire = Some(now + INITIAL_REPEAT_DELAY);
            return true;
        }
        if let Some(deadline) = self.next_fire {
            if now >= deadline {
                self.next_fire = Some(now + REPEAT_INTERVAL);
                return true;
            }
        }
        false
    }
}

/// Foreground-only Win32 XInput UI navigator.
/// Guarantees **0.0% idle CPU when OFF** (zero polls, zero timers) and auto-pauses
/// whenever the window is unfocused, `KeyCaptureModal` is open, or the game is running.
pub struct GamepadNavigator {
    prev: GamepadSnapshot,
    has_prev: bool,
    connected_slot: Option<u32>,
    last_poll: Option<Instant>,
    rep_up: HoldRepeater,
    rep_down: HoldRepeater,
    rep_left: HoldRepeater,
    rep_right: HoldRepeater,
}

impl Default for GamepadNavigator {
    fn default() -> Self {
        Self {
            prev: GamepadSnapshot::default(),
            has_prev: false,
            connected_slot: None,
            last_poll: None,
            rep_up: HoldRepeater::default(),
            rep_down: HoldRepeater::default(),
            rep_left: HoldRepeater::default(),
            rep_right: HoldRepeater::default(),
        }
    }
}

impl GamepadNavigator {
    pub fn connected_slot(&self) -> Option<u32> {
        self.connected_slot
    }

    fn reset_held_state(&mut self) {
        self.has_prev = false;
        self.prev = GamepadSnapshot::default();
        self.rep_up.reset();
        self.rep_down.reset();
        self.rep_left.reset();
        self.rep_right.reset();
    }

    /// Polls XInput strictly when `enabled && !paused && window_focused`.
    /// Schedules adaptive repaint ONLY while enabled and focused.
    pub fn poll_frame(
        &mut self,
        ctx: &egui::Context,
        hwnd_raw: isize,
        enabled: bool,
        paused: bool,
    ) -> Vec<GamepadNavAction> {
        if !enabled {
            self.connected_slot = None;
            self.last_poll = None;
            self.reset_held_state();
            return Vec::new();
        }

        let focused = ctx.input(|i| i.focused) && is_hwnd_foreground(hwnd_raw);
        if !focused || paused {
            self.reset_held_state();
            // Zero repaint timers when unfocused or paused (wakes automatically on WM_SETFOCUS).
            return Vec::new();
        }

        let now = Instant::now();
        let min_interval = if self.connected_slot.is_some() {
            Duration::from_millis(40)
        } else {
            Duration::from_millis(450)
        };

        if let Some(last) = self.last_poll {
            if now.duration_since(last) < min_interval {
                ctx.request_repaint_after(min_interval - now.duration_since(last));
                return Vec::new();
            }
        }
        self.last_poll = Some(now);

        let Some(snap) = poll_nav_gamepad() else {
            self.connected_slot = None;
            self.reset_held_state();
            ctx.request_repaint_after(Duration::from_millis(500));
            return Vec::new();
        };

        self.connected_slot = Some(snap.slot);
        let actions = self.process_snapshot(snap, now);
        ctx.request_repaint_after(Duration::from_millis(45));
        actions
    }

    /// Pure deterministic transition processor (unit-tested without XInput hardware).
    pub fn process_snapshot(
        &mut self,
        snap: GamepadSnapshot,
        now: Instant,
    ) -> Vec<GamepadNavAction> {
        let mut actions = Vec::new();

        if self.rep_up.update(snap.nav_up(), now) {
            actions.push(GamepadNavAction::MoveFocus(egui::FocusDirection::Up));
        }
        if self.rep_down.update(snap.nav_down(), now) {
            actions.push(GamepadNavAction::MoveFocus(egui::FocusDirection::Down));
        }
        if self.rep_left.update(snap.nav_left(), now) {
            actions.push(GamepadNavAction::MoveFocus(egui::FocusDirection::Left));
        }
        if self.rep_right.update(snap.nav_right(), now) {
            actions.push(GamepadNavAction::MoveFocus(egui::FocusDirection::Right));
        }

        // Right stick smooth vertical scrolling
        if snap.ry.abs() > SCROLL_DEADZONE {
            let norm = (snap.ry as f32) / 32767.0;
            actions.push(GamepadNavAction::ScrollY(norm * 26.0));
        }

        // Rising-edge button actions (avoid misfiring on first frame if button already held)
        let prev = if self.has_prev {
            self.prev
        } else {
            snap
        };

        if snap.lb && !prev.lb {
            actions.push(GamepadNavAction::PrevRoute);
        }
        if snap.rb && !prev.rb {
            actions.push(GamepadNavAction::NextRoute);
        }
        if snap.a && !prev.a {
            actions.push(GamepadNavAction::Activate);
        }
        if snap.b && !prev.b {
            actions.push(GamepadNavAction::Back);
        }
        if snap.y && !prev.y {
            actions.push(GamepadNavAction::QuickLaunch);
        }

        self.prev = snap;
        self.has_prev = true;
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamepad_nav_edges_deadzones_and_hold_repeat() {
        let mut nav = GamepadNavigator::default();
        let t0 = Instant::now();

        // Neutral first frame establishes baseline
        let idle = GamepadSnapshot::default();
        assert!(nav.process_snapshot(idle, t0).is_empty());

        // Rising edge A + RB + D-Pad Down
        let pressed = GamepadSnapshot {
            a: true,
            rb: true,
            dpad_down: true,
            ..Default::default()
        };
        let acts = nav.process_snapshot(pressed, t0 + Duration::from_millis(50));
        assert!(acts.contains(&GamepadNavAction::Activate));
        assert!(acts.contains(&GamepadNavAction::NextRoute));
        assert!(acts.contains(&GamepadNavAction::MoveFocus(egui::FocusDirection::Down)));

        // Holding A/RB does NOT re-trigger Activate/NextRoute; D-Pad hasn't hit repeat delay yet
        let acts2 = nav.process_snapshot(pressed, t0 + Duration::from_millis(120));
        assert!(acts2.is_empty());

        // After INITIAL_REPEAT_DELAY (380ms), D-Pad Down repeats while A/RB stay quiet
        let acts3 = nav.process_snapshot(pressed, t0 + Duration::from_millis(450));
        assert_eq!(
            acts3,
            vec![GamepadNavAction::MoveFocus(egui::FocusDirection::Down)]
        );

        // Deadzone ignores tiny stick drift, Right Stick above deadzone scrolls
        let drift = GamepadSnapshot {
            lx: 3000,
            ly: -4000,
            ry: 2000,
            ..Default::default()
        };
        assert!(nav.process_snapshot(drift, t0 + Duration::from_millis(500)).is_empty());

        let scroll = GamepadSnapshot {
            ry: 20_000,
            ..Default::default()
        };
        let scroll_acts = nav.process_snapshot(scroll, t0 + Duration::from_millis(550));
        assert!(matches!(scroll_acts.as_slice(), [GamepadNavAction::ScrollY(v)] if *v > 0.0));
    }
}
