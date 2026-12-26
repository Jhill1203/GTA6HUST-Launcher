use crate::core::config_io::read_text_sanitized;
use crate::core::paths::LauncherPaths;
use crate::services::mods::registry::{FileRole, FileRoot, LoaderKind, ModRecord};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HotkeyEntry {
    /// Sequence of keycap tokens, e.g. `["Ctrl", "Shift", "I"]` or `["F4"]`.
    pub keys: Vec<String>,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredDocRef {
    pub label: String,
    /// Root-relative forward-slash path (e.g. `bin/mods/Homestead/README.md`).
    pub rel_path: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModUsageGuide {
    pub mod_id: String,
    pub display_name: String,
    pub curated: bool,
    pub summary: String,
    pub how_to_open: String,
    pub steps: Vec<String>,
    pub hotkeys: Vec<HotkeyEntry>,
    pub prerequisites: Vec<String>,
    pub tips: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_hint: Option<String>,
    #[serde(default)]
    pub extracted_notes: Vec<String>,
    #[serde(default)]
    pub doc_files: Vec<DiscoveredDocRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuideSection {
    pub id: String,
    pub title: String,
    pub badge: String,
    pub summary: String,
    pub bullets: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickHotkeyRow {
    pub mod_id: String,
    pub mod_name: String,
    pub keys: Vec<String>,
    pub action: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModManagerUsageGuide {
    pub title: String,
    pub subtitle: String,
    pub sections: Vec<GuideSection>,
    pub quick_hotkeys: Vec<QuickHotkeyRow>,
}

fn hk(keys: &[&str], action: &str, context: Option<&str>) -> HotkeyEntry {
    HotkeyEntry {
        keys: keys.iter().map(|s| (*s).to_string()).collect(),
        action: action.to_string(),
        context: context.map(|s| s.to_string()),
    }
}

struct CuratedTemplate {
    summary: &'static str,
    how_to_open: &'static str,
    steps: &'static [&'static str],
    hotkeys: Vec<HotkeyEntry>,
    prerequisites: &'static [&'static str],
    tips: &'static [&'static str],
    config_hint: Option<&'static str>,
}

pub fn has_curated_guide(mod_id: &str) -> bool {
    curated_guide_for_id(mod_id).is_some()
}

fn curated_guide_for_id(mod_id: &str) -> Option<CuratedTemplate> {
    let key = mod_id.to_ascii_lowercase();
    match key.as_str() {
        "vise-core" => Some(CuratedTemplate {
            summary: "Core VISE script extender (`xinput1_4.dll`, `vise_core.dll`, `ViceHook.dll`) powering VISE plugins, Luau scripts, phone apps, and overlay menus.",
            how_to_open: "Starts automatically whenever you launch GTA VI with `bin\\xinput1_4.dll` active.",
            steps: &[
                "Verify VISE status anytime using the 'VISE Core Integrity' button in the Mod Manager toolbar.",
                "Click 'Configure' to edit `bin\\vise.ini` (overlay, tick rate, Luau live-watch, script cap) or `bin\\ViceHook.ini` (plugin reload key).",
                "Keep `frame_gen_compat = safe` in `bin\\vise.ini` whenever DLSS or FSR Frame Generation is enabled.",
            ],
            hotkeys: vec![
                hk(&["ScrollLock"], "Reload ViceHook plugins (`reload_key = 145`)", Some("In-Game")),
                hk(&["Insert"], "Open VISE Overlay Menu (when vise-menu.asi is enabled)", Some("In-Game")),
            ],
            prerequisites: &["Protected core runtime — required by all VISE plugins, Luau scripts, and packages."],
            tips: &[
                "To boot 100% vanilla without VISE, use Launch Hub -> Safe Launch -> Full Vanilla Bypass.",
                "Check `bin\\vise.log` in Diagnostics & Backups for per-plugin load status and hitch metrics.",
            ],
            config_hint: Some("bin/vise.ini & bin/ViceHook.ini (Restart Required)"),
        }),
        "vise-menu" => Some(CuratedTemplate {
            summary: "Built-in VISE D3D11 overlay menu hosting trainer tools and the 'Extensions & Custom Menus' hub used by many Luau scripts and plugins.",
            how_to_open: "Press Insert while in-game to toggle the VISE overlay menu.",
            steps: &[
                "Press Insert after loading into the world (deferred ~2 seconds on startup for clean initialization).",
                "Open 'Extensions & Custom Menus' inside VISE Menu to reach submenus for Karma Control, Mandy's ReLove, AutoIndicators, ImmersiveLights, and VISE MnK.",
                "Press Insert again to close the overlay and return controls to the game.",
            ],
            hotkeys: vec![hk(&["Insert"], "Open / Close VISE Overlay Menu", Some("In-Game"))],
            prerequisites: &["VISE Core (`vise-core`)", "`enable_overlay = true` in `bin\\vise.ini`"],
            tips: &["If Insert does not appear, verify `bin\\vise.ini` has `enable_overlay = true` and `frame_gen_compat = safe`."],
            config_hint: Some("Controlled via bin/vise.ini"),
        }),
        "vise-luau" => Some(CuratedTemplate {
            summary: "VISE Luau script host that executes all active `.luau` scripts in `bin\\scripts\\` and package scripts in `bin\\packages\\`.",
            how_to_open: "Runs automatically in the background as a VISE plugin.",
            steps: &[
                "Drop `.luau` scripts into Mod Manager to stage them into `bin\\scripts\\`.",
                "Keep active top-level `.luau` scripts below the `max_scripts` cap in `bin\\vise.ini` (default 64).",
                "With `enable_luau_watch = true`, editing & saving a Luau script reloads it live in-game.",
            ],
            hotkeys: vec![],
            prerequisites: &["VISE Core (`vise-core`) — protected host plugin."],
            tips: &["Check the Luau Scripts counter tile at the top of Mod Manager to monitor script slot usage."],
            config_hint: Some("bin/vise.ini -> [luau] max_scripts"),
        }),
        "vise-mnk" => Some(CuratedTemplate {
            summary: "Fallback VISE Mouse & Keyboard plugin. Automatically enters Standby when Hustler native KBM or TrueKeys is active.",
            how_to_open: "Automatic standby — optional submenu inside VISE Menu (Insert -> Extensions).",
            steps: &[
                "Leave enabled in standby or disabled when using TrueKeys / Hustler Built-In KBM.",
                "Only create `bin\\plugins\\vise-mnk.ini` with `enabled=1` if you explicitly want VISE MnK to override native KBM.",
            ],
            hotkeys: vec![hk(&["Insert"], "VISE Menu -> Extensions -> VISE MnK", Some("In-Game"))],
            prerequisites: &["VISE Core (`vise-core`)"],
            tips: &["Standby status is completely normal when TrueKeys is active."],
            config_hint: None,
        }),
        "vise-vfs" => Some(CuratedTemplate {
            summary: "VISE Virtual File System plugin enabling loose RAGE file overrides (`bin\\mods\\common\\...`) and zero-RPF Layer 2 streaming overrides (`bin\\mods\\stream\\`).",
            how_to_open: "Automatic once enabled (moves out of `bin\\plugins\\.disabled\\vise-vfs.asi`).",
            steps: &[
                "Toggle ON in Mod Manager whenever you install streaming override mods into `bin\\mods\\stream\\`.",
                "Leave disabled if you have no VFS/stream overrides to keep startup overhead minimal.",
            ],
            hotkeys: vec![],
            prerequisites: &["VISE Core (`vise-core`)"],
            tips: &["Mod Manager automatically warns and offers 1-click enable if you install a `mods/stream/` mod while `vise-vfs` is off."],
            config_hint: None,
        }),
        "vise-textures" => Some(CuratedTemplate {
            summary: "VISE texture override loader for `.dgtex` replacement textures placed in `bin\\mods\\textures\\`.",
            how_to_open: "Automatic — stays cleanly in Standby when `bin\\mods\\textures\\` has 0 `.dgtex` files.",
            steps: &[
                "Install `.dgtex` texture packs via Mod Manager drag-and-drop; they auto-route to `bin\\mods\\textures\\`.",
                "Toggling a texture mod OFF safely quarantines its `.dgtex` files into `.launcher\\disabled-staging\\`.",
            ],
            hotkeys: vec![],
            prerequisites: &["VISE Core (`vise-core`)"],
            tips: &["Standby means zero hooks are installed until you add `.dgtex` files."],
            config_hint: None,
        }),
        "vise-console" => Some(CuratedTemplate {
            summary: "Optional developer debug console window for VISE plugin and Luau troubleshooting.",
            how_to_open: "Toggle ON with the game closed to attach a live console window on next launch.",
            steps: &[
                "Keep disabled for normal gameplay; enable only when diagnosing script or plugin errors.",
            ],
            hotkeys: vec![],
            prerequisites: &["VISE Core (`vise-core`)"],
            tips: &["For everyday log inspection, Diagnostics & Backups -> Live Logs reads `bin\\vise.log` without opening a console window."],
            config_hint: None,
        }),
        "kerosene" => Some(CuratedTemplate {
            summary: "Full-featured GTA VI in-game trainer: player/world/vehicle spawner, teleport & bookmarks, bodyshape, noclip, spooner, themes, and workshop addons.",
            how_to_open: "Press F4 in-game (under larp.exe) or hold RB + D-Pad Left on a controller.",
            steps: &[
                "Wait for the 'Kerosene ready' toast after loading into the game, then press F4 (or RB + Left on gamepad).",
                "Navigate categories with Arrow keys / D-Pad, confirm with Enter / A, and go back with Backspace / B.",
                "Press '=' inside the open menu to add or remove a row from your Favorites list.",
                "Close the game BEFORE editing `bin\\plugins\\Kerosene\\settings.ini` — Kerosene rewrites its settings file on exit.",
            ],
            hotkeys: vec![
                hk(&["F4"], "Open / Close Kerosene Trainer (larp.exe default)", Some("Keyboard")),
                hk(&["RB", "D-Pad Left"], "Open / Close Kerosene Trainer", Some("Controller")),
                hk(&["="], "Add / Remove highlighted option to Favorites", Some("In Menu")),
            ],
            prerequisites: &["VISE Core (`vise-core`)", "Game closed before editing Kerosene/settings.ini"],
            tips: &[
                "All extra shortcut keys (noclip, ghost, waypoint teleport, spooner, auto-drive) can be bound in Configure -> Kerosene Settings.",
                "Use `bin\\plugins\\Kerosene\\update.bat` or click the clickable release update badge here to update Kerosene cleanly.",
            ],
            config_hint: Some("bin/plugins/Kerosene/settings.ini (Game Closed Only — hotkeys checked in Controls Lab)"),
        }),
        "homestead" => Some(CuratedTemplate {
            summary: "Buy, furnish, and manage up to 14 homes and 20 garages (22+ spaces) in single-player free roam, complete with pets, partner living, boat docks, car parking, and chop-shop jobs.",
            how_to_open: "On foot in free roam, press H (or hold LS + RS together for ~1 second on controller), or open the 'H' app on the in-game phone.",
            steps: &[
                "Approach any Homestead For Sale sign in free roam (press F / Y) OR press H anywhere on foot to browse Listings and Garages.",
                "Stand inside any owned home or garage and press H to launch the interactive Furniture & Upgrades Editor.",
                "In the Furniture Editor: click '+ Add furniture', drag to move, hold Shift while dragging to adjust height, Scroll to rotate (Shift+Scroll for 1 deg), Delete to remove, Ctrl+Z / Ctrl+Y to undo/redo.",
                "Park vehicles inside marked bay outlines at owned homes/garages and step out to save them; moor boats beside owned docks.",
                "Always save manually after purchasing a home or garage — Homestead records live alongside your game saves.",
            ],
            hotkeys: vec![
                hk(&["H"], "Open Homestead browser (or Furniture Editor when inside an owned home/garage)", Some("On Foot")),
                hk(&["LS", "RS"], "Hold both sticks ~1s to open Homestead / Editor", Some("Controller")),
                hk(&["F"], "Buy at For Sale sign / use home fridge, bed, wardrobe, Shop Computer", Some("Near Prompt")),
                hk(&["Shift", "Drag"], "Raise / lower furniture onto surfaces", Some("Furniture Editor")),
                hk(&["Scroll"], "Rotate furniture 15 deg (Shift + Scroll for 1 deg)", Some("Furniture Editor")),
                hk(&["Ctrl", "Z"], "Undo / Ctrl+Y Redo furniture placement", Some("Furniture Editor")),
            ],
            prerequisites: &["Hustler Native Loader (`bin\\mods\\homestead.dll`)", "Xbox Series 1.0.2.1 build"],
            tips: &[
                "Change the H hotkey anytime inside Homestead -> Settings -> Interface -> Homestead key.",
                "Open the full built-in `Homestead/README.md` below for boat registration, Wheelman levels, and pet adoption details.",
            ],
            config_hint: Some("Configured in-game via Homestead -> Settings (saved beside your game saves)"),
        }),
        "wardrobe-studio" => Some(CuratedTemplate {
            summary: "Expanded Wardrobe, Salon, Tattoo Parlor, and WorldOutfits bundle allowing full outfit customization, mannequin/vest tweaks, and discoverable outfit pickups across Leonida.",
            how_to_open: "Open the Pause Menu and select the 'Wardrobe Studio' row (opens Wardrobe, Salon, or Tattoo Parlor choice box).",
            steps: &[
                "Open the game Pause Menu and pick 'Wardrobe Studio' to teleport cleanly into the white studio room (configurable in `WardrobeStudio.ini`).",
                "Hold Left Mouse Button to zoom in, press A / D to rotate the character, and use Arrow keys to navigate the clothing grid.",
                "Explore the world to find glowing WorldOutfits pickup spots (`bin\\plugins\\WorldOutfits_places.txt`).",
                "Note: This bundle also tracks external files inside `<game>\\pack\\wardrobe000\\`. Toggling in Mod Manager only pauses `bin\\` DLL/ASI entry points; use `ws-setup` to modify `<game>` files.",
            ],
            hotkeys: vec![
                hk(&["Esc"], "Open Pause Menu -> select 'Wardrobe Studio'", Some("In-Game")),
                hk(&["LMB"], "Hold to zoom camera on clothing item", Some("Wardrobe Page")),
                hk(&["A", "D"], "Rotate character preview", Some("Wardrobe Page")),
            ],
            prerequisites: &["VISE Core (`vise-core`)", "External `<game>\\pack\\wardrobe000\\` installed by ws-setup"],
            tips: &[
                "Click 'Configure' to tune white room brightness, bulletproof vest persistence (`keep_worn`), helmet indoor rules, and TrueKeys arrow key integration.",
            ],
            config_hint: Some("bin/plugins/WardrobeStudio.ini (Restart Required)"),
        }),
        "vice-hustling" => Some(CuratedTemplate {
            summary: "Full underground drug empire suite: TRAP phone app, The Plug contact, kitchens/grow/cook ops, trap houses, street dealing, customer orders, dropoffs, and turf wars.",
            how_to_open: "Open the in-game phone and select the TRAP tile (or call 'The Plug' in Contacts). Press U on foot near The Plug or interact at a kitchen stove.",
            steps: &[
                "Open your iFruit phone -> select the TRAP tile to inspect ORDERS, STASH, SPOTS (kitchens, trap houses, The Plug), LINE, and TURF WARS.",
                "Call 'The Plug' from phone Contacts to find where he is stationed and what stock he has today, then meet him and press U (or LT + Y on controller) to buy.",
                "Visit a kitchen stove to break ounces down, cook, pack, and manage your stash.",
                "Accept incoming customer texts/calls, deliver product, and use LB+A / LB+B on controller (or the TRAP menu) to hand over or cancel orders.",
            ],
            hotkeys: vec![
                hk(&["O"], "Close open Vice Hustling menu", Some("Keyboard")),
                hk(&["I", "K"], "Navigate menu rows Up / Down", Some("Keyboard")),
                hk(&["J", "L"], "Switch menu pages Previous / Next", Some("Keyboard")),
                hk(&["U"], "Confirm row action (or open Plug menu when near him)", Some("Keyboard")),
                hk(&["LT", "Y"], "Open The Plug menu (lock on first)", Some("Controller")),
                hk(&["LB", "A"], "Hand over order / accept text (LB + B cancels or ignores)", Some("Controller")),
            ],
            prerequisites: &["VISE Core (`vise-core`)", "VISE Luau (`vise-luau`)", "`drug-inv.asi` plugin"],
            tips: &[
                "Persistent empire progress is stored in `bin\\scripts\\.data\\drug_*` and is automatically preserved when toggling or uninstalling.",
                "All `CONFIG` keys at the top of `drug_menu.luau` reload live when saved.",
            ],
            config_hint: Some("Edit CONFIG blocks in bin/scripts/drug_*.luau (Live Reload via VISE Luau watch)"),
        }),
        "atm_mod" | "atm-mod" => Some(CuratedTemplate {
            summary: "Better ATMs VISE package replacing the stock ATM flow with a custom interactive banking screen, transaction history, and audio feedback.",
            how_to_open: "Walk within 3 metres of any ATM in free roam and use the standard interact prompt.",
            steps: &[
                "Walk up to any ATM in free roam and trigger the interact prompt to open the custom Better ATMs screen.",
                "Press Ctrl + Page Down anytime to switch between the custom Better ATMs interface and the stock game ATM screen.",
            ],
            hotkeys: vec![hk(
                &["Ctrl", "PageDown"],
                "Toggle between custom Better ATMs screen and stock ATM screen",
                Some("In-Game"),
            )],
            prerequisites: &["VISE Core (`vise-core`)", "VISE Luau (`vise-luau`)"],
            tips: &["Isolated VISE package in `bin\\packages\\atm_mod\\` — toggling cleanly moves the whole package directory."],
            config_hint: None,
        }),
        "bank-heist-mod" => Some(CuratedTemplate {
            summary: "Rob Leonida's 8 bank vaults yourself with security PCs, alarm boxes, vault door drilling, and custom audio/visual feedback.",
            how_to_open: "Visit any of the 8 bank vaults in Leonida on foot in free roam.",
            steps: &[
                "Optional stealth step: locate the bank's alarm box (within 1.6m) or hold E for 4 seconds at the Security PC to cut the vault alarm (avoids an automatic 3-star wanted level).",
                "Walk within 1.5 metres of the vault door and press/hold E to drill open the vault (do not step more than 2m away or drilling cancels).",
                "Step slightly back as the vault door swings open, collect the cash piles inside, and escape 120m+ from the bank.",
            ],
            hotkeys: vec![
                hk(&["E"], "Hold at Security PC (4s) to cut alarm / drill Vault Door", Some("Inside Bank")),
                hk(&["F9"], "Vault mapping menu (only when `mapping_menu = true` in bhm.luau)", Some("Optional Dev")),
            ],
            prerequisites: &["VISE Core (`vise-core`)", "VISE Luau (`vise-luau`)", "`bhm-alarm-guard.asi`"],
            tips: &["Robbery state is preserved in `bin\\scripts\\.data\\bhm.json`."],
            config_hint: Some("Tune drill_seconds, wanted_on_alarm, etc. in CFG inside bin/scripts/bhm.luau"),
        }),
        "driving-overhaul" => Some(CuratedTemplate {
            summary: "Manual/sequential transmission shifting, custom telemetry HUD, hood camera, traction/stability control modes, brake bias, and launch control.",
            how_to_open: "Active automatically whenever you enter a vehicle.",
            steps: &[
                "Use Home / End (or controller RB / LB) to shift gears up and down.",
                "Press F5 to toggle the Driving Overhaul telemetry HUD and F2 for the custom Hood Camera.",
                "Press F9 in-game to toggle Hold First Gear.",
                "With Launch Control enabled in `DrivingOverhaul.ini`, hold LT + RT at a standstill to sit on Launch RPM, then release brake to launch.",
            ],
            hotkeys: vec![
                hk(&["Home"], "Upshift gear (`upshift_key = 36`)", Some("In Vehicle")),
                hk(&["End"], "Downshift gear (`downshift_key = 35`)", Some("In Vehicle")),
                hk(&["F2"], "Toggle Hood Camera (`hood_cam_key = 113`)", Some("In Vehicle")),
                hk(&["F5"], "Toggle Driving HUD (`hud_key = 116`)", Some("In Vehicle")),
                hk(&["F9"], "Toggle Hold First Gear", Some("In Vehicle")),
                hk(&["LT", "RT"], "Hold at standstill for Launch Control (when enabled)", Some("Controller")),
            ],
            prerequisites: &["VISE Core (`vise-core`)"],
            tips: &["All VK codes and controller button indices are editable via Configure -> DrivingOverhaul.ini and cross-checked in Controls Lab."],
            config_hint: Some("bin/plugins/DrivingOverhaul.ini (Restart Required)"),
        }),
        "auto-indicators" => Some(CuratedTemplate {
            summary: "Automatically blinks your car's left or right turn signals ahead of upcoming GPS waypoint junctions, forks, and motorway exits.",
            how_to_open: "Active automatically while driving with a GPS route set; press Ctrl + Shift + I to toggle.",
            steps: &[
                "Set a waypoint on the map and drive — indicators trigger automatically based on `WarnSeconds` before turns and turn off once straightened out.",
                "Press Ctrl + Shift + I anytime to toggle AutoIndicators on or off in-game.",
                "Adjust sensitivity or swap sides live in `AutoIndicators.ini` (applies in ~2 seconds) or VISE Menu (Insert -> Extensions).",
            ],
            hotkeys: vec![
                hk(&["Ctrl", "Shift", "I"], "Toggle AutoIndicators ON / OFF in-game", Some("In Vehicle")),
                hk(&["Insert"], "VISE Menu -> Extensions -> AutoIndicators settings", Some("In-Game")),
            ],
            prerequisites: &["VISE Core (`vise-core`)"],
            tips: &["If `vise.log` reports GPS manager unreadable on a different build, check for an AutoIndicators update."],
            config_hint: Some("bin/plugins/AutoIndicators/AutoIndicators.ini (Hot Reload ~2s)"),
        }),
        "immersive-lights" => Some(CuratedTemplate {
            summary: "Keeps your vehicle's brake lights illuminated while stopped at lights or parked with the engine running.",
            how_to_open: "Passive while driving; press Ctrl + Shift + L to toggle in-game.",
            steps: &[
                "Come to a stop in any vehicle — brake lights remain lit realistically until you accelerate again.",
                "Press Ctrl + Shift + L to toggle the effect on/off live, or adjust in VISE Menu (Insert -> Extensions).",
            ],
            hotkeys: vec![
                hk(&["Ctrl", "Shift", "L"], "Toggle ImmersiveLights ON / OFF in-game", Some("In Vehicle")),
            ],
            prerequisites: &["VISE Core (`vise-core`)"],
            tips: &["Changes saved to `ImmersiveLights.ini` hot-reload in ~2 seconds."],
            config_hint: Some("bin/plugins/ImmersiveLights/ImmersiveLights.ini (Hot Reload ~2s)"),
        }),
        "truekeys" => Some(CuratedTemplate {
            summary: "Direct RAGE keyboard & mouse input engine with Scaleform PC button prompt icons and an analog trigger pressure meter for slow driving, gym, and safe-cracking.",
            how_to_open: "Active automatically on launch (`bin\\mods\\truekeys.dll`); edit all bindings visually in Controls Lab.",
            steps: &[
                "Hold Right Mouse Button (`aim_key = Mouse2`) on foot to switch into the `[aim]` key layer.",
                "Tap or hold Left Alt (`pressure_key = LAlt`) and move the mouse Up/Down to dial analog trigger pressure (0–100%) for slow driving, revving, gym lifting, and safe drills.",
                "At a safe drill (or while holding both mouse buttons with the pressure meter open), move the mouse vertically for LT and horizontally for RT.",
                "Edit `bin\\truekeys.ini` in the launcher's Controls Lab — saved edits hot-reload within 1 second (status shown in `bin\\truekeys-status.txt`).",
            ],
            hotkeys: vec![
                hk(&["LAlt"], "Open / adjust analog Trigger Pressure Meter (mouse Up/Down)", Some("In-Game")),
                hk(&["RMB"], "Switch to [aim] bindings layer while held on foot", Some("On Foot")),
            ],
            prerequisites: &["Hustler Native Loader (`bin\\mods\\truekeys.dll`)", "`bindings.ini` set to `Enabled = 0` (handled automatically)"],
            tips: &[
                "If you disable TrueKeys, use the Dead KBM Protection prompt to re-enable Hustler Built-In KBM (`bindings.ini`) so keyboard & mouse keep working!",
                "Connecting a controller automatically hands input back to the controller (`auto` mode).",
            ],
            config_hint: Some("bin/truekeys.ini — use Controls Lab for full 2-tier visual binding editor (Hot Reload ~1s)"),
        }),
        "mandys-relove" => Some(CuratedTemplate {
            summary: "Swaps Lucia with Mandy (including custom animations, bodyshape mirroring, clothing, hairstyles, names, and map letter) with live reset controls in VISE Menu.",
            how_to_open: "Active automatically on launch; open VISE Menu (Insert) -> Extensions -> 'Mandy's RL' for live actions.",
            steps: &[
                "Configure character swap options, animations, and cutscene bodyshape in Configure -> `protagonist-swap.ini` (hot-reloads live).",
                "In-game, press Insert -> Extensions & Custom Menus -> 'Mandy's RL' to trigger 'Reset Hair', 'Reset Outfit', or toggle Names / Map Letter / Training Shows / Mandy's Animations.",
            ],
            hotkeys: vec![hk(
                &["Insert"],
                "VISE Menu -> Extensions -> Mandy's RL (Reset Hair / Reset Outfit / Toggles)",
                Some("In-Game"),
            )],
            prerequisites: &["VISE Core (`vise-core`)", "VISE Luau (`vise-luau`)", "VISE Menu (`vise-menu`)"],
            tips: &["`cutscene_bodyshape = on` mirrors `Kerosene\\bodyshape.ini` onto cutscene clones automatically."],
            config_hint: Some("bin/plugins/protagonist-swap.ini (Hot Reload)"),
        }),
        "phone-kit" => Some(CuratedTemplate {
            summary: "In-game WebView2 iFruit Phone App runtime that renders HTML/JS mod apps directly onto the character's handset screen (required by Leonida Estates and other web phone apps).",
            how_to_open: "Open the in-game iFruit phone — installed PhoneKit apps appear as tiles on the phone home screen.",
            steps: &[
                "Open your in-game phone and select any PhoneKit app tile (the `phone-kit-host` helper starts automatically with the first app).",
                "Navigate web phone apps using D-Pad / Arrow keys, A / Enter to select, and B / Backspace to go back or close.",
            ],
            hotkeys: vec![
                hk(&["D-Pad / Arrows"], "Navigate inside open PhoneKit web app", Some("Phone Open")),
                hk(&["Enter / A"], "Select item in PhoneKit app", Some("Phone Open")),
                hk(&["Backspace / B"], "Back / Close PhoneKit app", Some("Phone Open")),
            ],
            prerequisites: &["VISE Core (`vise-core`)", "VISE Luau (`vise-luau`)"],
            tips: &["Keep PhoneKit enabled whenever Leonida Estates or other PhoneKit apps are installed."],
            config_hint: None,
        }),
        "leonida-estates" => Some(CuratedTemplate {
            summary: "Buyable warehouses across Leonida with cannabis grow pots, lamps, fans, tables, vehicle trunk support (`leonida-coffre.asi`), and an interactive PhoneKit real-estate app.",
            how_to_open: "Open the Leonida Estates tile on your iFruit phone (via PhoneKit), or walk up to a warehouse door on the map.",
            steps: &[
                "Open the Leonida Estates app on your in-game phone to view warehouses, set GPS destinations, or visit the grow equipment shop.",
                "Walk up to an unowned warehouse door and purchase it via the on-screen prompt (debited from BuckMe and saved with your game save).",
                "Enter your owned warehouse to place and manage grow pots, lamps, fans, and tables.",
                "Optional door relocation: press Ctrl + Alt + 1 (port) or Ctrl + Alt + 2 (industrial) to move an offered warehouse door to your current position.",
            ],
            hotkeys: vec![
                hk(&["Ctrl", "Alt", "1"], "Set port warehouse door to your position (if offered)", Some("On Foot")),
                hk(&["Ctrl", "Alt", "2"], "Set industrial warehouse door to your position (if offered)", Some("On Foot")),
            ],
            prerequisites: &["VISE Core (`vise-core`)", "VISE Luau (`vise-luau`)", "PhoneKit (`phone-kit`)"],
            tips: &["Language & moved-door preferences live in `bin\\scripts\\.data\\leonida_estates.json`; ownership is tied to your story save."],
            config_hint: None,
        }),
        "native-quit" => Some(CuratedTemplate {
            summary: "Adds a native 'Quit Game' entry directly into the GTA VI Pause Menu with optional 'Save and Quit' autosave support.",
            how_to_open: "Open the Pause Menu (Esc / Menu button) and select 'Quit Game'.",
            steps: &[
                "Press Esc (or Menu on controller) to open the Pause Menu and scroll to 'Quit Game'.",
                "Choose 'Save and quit' (triggers autosave then exits cleanly) or 'Quit without saving'.",
                "Click 'Configure' to skip confirmation, toggle Save Before Quit, pin a language, or disable NativeQuit's own startup update toast.",
            ],
            hotkeys: vec![hk(&["Esc"], "Open Pause Menu -> Quit Game", Some("In-Game"))],
            prerequisites: &["VISE Core (`vise-core`)"],
            tips: &["Supports automatic language matching (`language = auto`) or manual override in `NativeQuit.ini`."],
            config_hint: Some("bin/plugins/NativeQuit.ini (Restart Required)"),
        }),
        "nofilter" => Some(CuratedTemplate {
            summary: "Removes the game's dark screen vignette and warm yellow/green colour tint (plus optional film grain, lens effects, and heat haze) via VISE timecycle overrides.",
            how_to_open: "Active automatically on launch; press F12 to compare with stock game filters anytime.",
            steps: &[
                "Press F12 in-game to toggle between No Filter and stock GTA VI post-processing filters for instant A/B comparison.",
                "Click 'Configure' in Mod Manager to toggle individual filters (`true` = off, `false` = stock, or `0.0..1.0` partial strength) or rebind `compare_key` — saves hot-reload immediately!",
            ],
            hotkeys: vec![hk(&["F12"], "Toggle A/B comparison against stock game filters", Some("In-Game"))],
            prerequisites: &["VISE Core (`vise-core`)", "VISE Luau (`vise-luau`)"],
            tips: &["Hot-reloadable even while playing when Live Reload Opt-In is enabled in the Config Editor."],
            config_hint: Some("bin/scripts/nofilter.luau inline SETTINGS (Hot Reload)"),
        }),
        "love-lock" => Some(CuratedTemplate {
            summary: "Inspect, set, or lock Jason & Lucia's relationship tier (1 to 4) with a crisp on-screen HUD overlay.",
            how_to_open: "Press Ctrl + J in-game to open/close the Love Lock panel (or Ctrl + Shift + J to quick-toggle the lock).",
            steps: &[
                "Press Ctrl + J in free roam to open the Love Lock panel showing your current and selected relationship tier (1–4).",
                "Use Left / Right arrows to choose tier 1–4 (Down jumps to 1, Up jumps to 4).",
                "Press Enter to apply the selected tier once and leave it unlocked, OR press Shift + Enter to lock and hold that tier.",
                "Press Backspace to unlock while keeping the current level, or Esc / Ctrl + J to close the panel.",
            ],
            hotkeys: vec![
                hk(&["Ctrl", "J"], "Open / Close Love Lock overlay", Some("In-Game")),
                hk(&["Ctrl", "Shift", "J"], "Quick-toggle relationship tier lock ON / OFF", Some("In-Game")),
                hk(&["Left", "Right"], "Pick relationship tier 1–4 (Down = 1, Up = 4)", Some("Panel Open")),
                hk(&["Enter"], "Apply selected tier once (unlocked)", Some("Panel Open")),
                hk(&["Shift", "Enter"], "Apply AND lock/hold selected tier", Some("Panel Open")),
                hk(&["Backspace"], "Unlock while keeping current tier", Some("Panel Open")),
            ],
            prerequisites: &["VISE Core (`vise-core`)", "VISE Luau (`vise-luau`)", "`enable_overlay = true` in `vise.ini`"],
            tips: &["Pauses automatically during story missions or scripted relationship locks so story progression stays safe."],
            config_hint: None,
        }),
        "karma-control" => Some(CuratedTemplate {
            summary: "Fine-tune karma gain/loss multipliers (Normal, Halted, Psycho, Inverted), view/adjust karma score, and clear Irredeemable warnings in-game.",
            how_to_open: "Press Insert -> Extensions & Custom Menus -> 'Karma' (or edit `bin\\plugins\\karma.ini` live).",
            steps: &[
                "Open VISE Menu (Insert) -> Extensions -> 'Karma' to raise/lower the active character's karma score (-100 to +10).",
                "Clear Irredeemable warnings back to 0 if the game stopped accepting karma updates.",
                "Switch Game Karma mode (Normal x1/x1, Halted x0/x0, Psycho, Inverted) — edits write to `karma.ini` and take effect immediately.",
            ],
            hotkeys: vec![hk(
                &["Insert"],
                "VISE Menu -> Extensions -> Karma page",
                Some("In-Game"),
            )],
            prerequisites: &["VISE Core (`vise-core`)", "VISE Luau (`vise-luau`)", "VISE Menu (`vise-menu`)"],
            tips: &["Click 'Configure' to set custom decimal multipliers or per-event overrides in `karma.ini` (hot-reloads on save)."],
            config_hint: Some("bin/plugins/karma.ini (Hot Reload)"),
        }),
        "helpme" => Some(CuratedTemplate {
            summary: "Adds a working '911' emergency dispatch app (Police, Fire, Ambulance with voiced operator) and a 'Tow Truck' contact to your in-game phone.",
            how_to_open: "Open your iFruit phone -> select the '911' app tile, or call 'Tow Truck' from Contacts.",
            steps: &[
                "Open your in-game phone and launch the 911 app — an operator answers and lets you request Police, Fire, or Ambulance.",
                "Regional emergency units drive to your location with lights and sirens; medics treat injured peds and firefighters extinguish nearby fires.",
                "To clear a wrecked or stranded vehicle, open Contacts and call 'Tow Truck' to summon a hook tow truck.",
            ],
            hotkeys: vec![],
            prerequisites: &["VISE Core (`vise-core`)", "VISE Luau (`vise-luau`)"],
            tips: &["Emergency units take longer to arrive when you are far out of town."],
            config_hint: None,
        }),
        "motels" => Some(CuratedTemplate {
            summary: "Rent rooms, sleep, and use wardrobes at Starlet, Capri, Gellhorn, and Big Day motels across Leonida, with optional room restoration and tidying.",
            how_to_open: "Visit any marked motel icon on the map and interact at the motel room door prompt.",
            steps: &[
                "Look for motel icons on the world map (Starlet, Capri, Gellhorn, Big Day) and walk up to the room door.",
                "Use the 'Rent Room' prompt to pay and unlock the room for the configured stay duration (default 24 game hours).",
                "Inside your rented room, approach the bed to sleep or the wardrobe to change outfits.",
            ],
            hotkeys: vec![],
            prerequisites: &["Hustler Native Loader (`bin\\mods\\Motels.dll`)"],
            tips: &["Click 'Configure' to change room prices (0 = free), stay hours (0 = never locks), map icons, or Starlet/Gellhorn cleanup — hot-reloads immediately!"],
            config_hint: Some("bin/mods/Motels.ini (Hot Reload)"),
        }),
        "rvcamp" => Some(CuratedTemplate {
            summary: "Sleeping Around — RV Camper lets you sleep in the bed and access your wardrobe inside camper RVs (such as the Trotter).",
            how_to_open: "Enter a supported camper / Trotter RV in free roam and use the interior bed or wardrobe prompts.",
            steps: &[
                "Find or spawn a camper RV (e.g. Trotter), step inside the cabin, and face the bed or wardrobe area.",
                "Use the on-screen interact prompts to sleep or change outfits on the road.",
            ],
            hotkeys: vec![],
            prerequisites: &["Hustler Native Loader (`bin\\mods\\rvcamp.dll`)"],
            tips: &["Click 'Configure' to toggle `trotter_scene` camera angle (1 = foot of bed, 2 = elevated center) — hot-reloads in ~2s."],
            config_hint: Some("bin/mods/rvcamp.ini (Hot Reload ~2s)"),
        }),
        "vice-dealerships" => Some(CuratedTemplate {
            summary: "Adds interactive vehicle dealerships, showroom stands, and dealership map icons across Leonida where you can browse and purchase cars.",
            how_to_open: "Visit any dealership blip on the world map and walk up to a showroom stand or menu spot.",
            steps: &[
                "Open the map to find Vice Dealerships icons (`DEALER_BLIP` entries in `ViceDealerships_stands.ini`).",
                "Walk up to a showroom vehicle stand (`STAND`) or catalog spot (`MENU_SPOT`) and use the on-screen prompt to open the Dealership Catalog and buy vehicles.",
            ],
            hotkeys: vec![],
            prerequisites: &["VISE Core (`vise-core`)"],
            tips: &["Showroom locations, prices, and spawn headings are defined in `bin\\mods\\ViceDealerships_stands.ini`."],
            config_hint: Some("bin/mods/ViceDealerships_stands.ini"),
        }),
        "tallaloko-resort-membership" => Some(CuratedTemplate {
            summary: "Purchase a $100,000 lifetime membership at the Tallaloko Lakeside Resort entrance so security guards and guard dogs welcome you instead of escalating.",
            how_to_open: "Visit the 'TALLALOKO LAKESIDE RESORT / MEMBERS ONLY' entrance sign on foot and interact.",
            steps: &[
                "Drive or walk to the Tallaloko Lakeside Resort entrance sign (marked on the pause map) with at least $100,000.",
                "Use the interaction prompt at the sign to purchase lifetime membership (shared by Jason and Lucia and stored directly inside your story save).",
                "Avoid firing weapons or assaulting witnesses inside the resort — doing so suspends privileges until you leave and re-enter.",
            ],
            hotkeys: vec![],
            prerequisites: &["VISE Core (`vise-core`)", "VISE Luau (`vise-luau`)"],
            tips: &["Membership reverts cleanly with your save slot just like your bank balance."],
            config_hint: None,
        }),
        "gunecho" => Some(CuratedTemplate {
            summary: "Dynamic acoustic firearm sound overhaul adding wall-raycast echoes, indoor/outdoor reverb, punchy shot layers, bullet whizz-bys, impacts, and ricochets.",
            how_to_open: "Passive — works automatically on every player and nearby NPC gunshot.",
            steps: &[
                "Fire any firearm indoors, down urban alleys, or in open countryside to hear environment-matched echoes and reverb.",
                "Click 'Configure' to tune loudness (`volume`), `shot_boost`, `echo`, `reverb`, `npc` shots, `whizz`, `ricochets`, or `sync` offset — saves apply live within ~2 seconds!",
            ],
            hotkeys: vec![],
            prerequisites: &["VISE Core (`vise-core`)"],
            tips: &["If you ever hear a slight double-bang on a gun, nudge `sync` (ms) in `GunEcho.ini` while playing."],
            config_hint: Some("bin/plugins/GunEcho.ini (Hot Reload ~2s)"),
        }),
        "trunk-outfits" => Some(CuratedTemplate {
            summary: "Extended Trunk Outfits increases how many saved outfits, hats, masks, and glasses you can store inside your vehicle's trunk (stock limit is 5 outfits / 3 accessories).",
            how_to_open: "Passive — open any owned vehicle trunk in free roam to store and swap more outfits.",
            steps: &[
                "Click 'Configure' to edit `trunk_outfits` (5–200, default 10) and `trunk_accessories` (3–30, default 10) in `bin\\plugins\\trunk_outfits.txt`.",
                "Restart the game for new slot limits to take effect. Lowering the cap never deletes outfits from your save — they simply stay hidden until raised again.",
            ],
            hotkeys: vec![],
            prerequisites: &["VISE Core (`vise-core`)"],
            tips: &["Patches the game's shared wardrobe script automatically ~5 seconds after loading a save."],
            config_hint: Some("bin/plugins/trunk_outfits.txt (Restart Required)"),
        }),
        "increased-stash-bag" => Some(CuratedTemplate {
            summary: "Multiplies your character's stash bag carrying capacity (Compact 2x, Spacious 3x, Heavy Haul 5x, Vault 10x, or Max 0).",
            how_to_open: "Passive — automatically expands stash bag capacity when the game loads.",
            steps: &[
                "Click 'Configure' to pick your preferred `Multiplier` (`1` vanilla, `2`, `3`, `5`, `10` Vault, or `0` Max) in `IncreasedStashBag.ini`.",
                "Restart the game after changing the multiplier.",
            ],
            hotkeys: vec![],
            prerequisites: &["VISE Core (`vise-core`)"],
            tips: &["Current default in your install is `Multiplier = 10` (Vault)."],
            config_hint: Some("bin/plugins/IncreasedStashBag.ini (Restart Required)"),
        }),
        "more-photos" => Some(CuratedTemplate {
            summary: "Expands the in-game phone camera Gallery storage limit so you can keep far more photos without running out of slots.",
            how_to_open: "Passive — open the phone Camera and Gallery normally.",
            steps: &[
                "Take photos with the in-game phone Camera as usual; MorePhotos manages gallery storage automatically and writes a backup beside your saves.",
            ],
            hotkeys: vec![],
            prerequisites: &["VISE Core (`vise-core`)"],
            tips: &["Keep disk space available before saving if MorePhotos logs a capture warning."],
            config_hint: None,
        }),
        "vi-copblips" => Some(CuratedTemplate {
            summary: "Displays nearby police units on your minimap/radar (within 200 metres, up to 40 blips).",
            how_to_open: "Passive — nearby officers and patrol cars appear automatically on your radar.",
            steps: &[
                "No hotkeys required — toggle ON/OFF cleanly from Mod Manager whenever you want radar cop blips.",
            ],
            hotkeys: vec![],
            prerequisites: &["VISE Core (`vise-core`)"],
            tips: &["Runs directly on the VISE script tick with minimal performance impact."],
            config_hint: None,
        }),
        "they-started-it" => Some(CuratedTemplate {
            summary: "Realistic self-defense response: when an NPC attacks you unprovoked in front of police, nearby officers intervene and go after your attacker instead of ignoring them.",
            how_to_open: "Passive — active automatically during free roam.",
            steps: &[
                "If an NPC initiates a fight with you while an officer is within sight, police react to the aggressor instead of blaming you first.",
            ],
            hotkeys: vec![],
            prerequisites: &["VISE Core (`vise-core`)"],
            tips: &["No configuration required."],
            config_hint: None,
        }),
        "real-gun-names" | "realgunnames" => Some(CuratedTemplate {
            summary: "Replaces fictional GTA VI firearm names, manufacturers, and descriptions with real-world equivalents (e.g., Duke 1922 -> Colt M1911A1, Klose K17 -> Glock 17).",
            how_to_open: "Passive — real firearm names appear automatically in weapon wheels, shops, and HUD labels.",
            steps: &[
                "Active automatically via VISE text label overrides (`VISE::_SET_TEXT_LABEL`).",
                "Toggle OFF anytime in Mod Manager to revert immediately to stock fictional firearm names.",
            ],
            hotkeys: vec![],
            prerequisites: &["VISE Core (`vise-core`)", "VISE Luau (`vise-luau`)"],
            tips: &["Zero save-file modifications — purely live label overrides."],
            config_hint: None,
        }),
        "district-logos" => Some(CuratedTemplate {
            summary: "Restores the stylized district logo banner every time you cross into a different Leonida district (not only the first visit).",
            how_to_open: "Passive — drive or walk across any district boundary to see its district logo.",
            steps: &[
                "Active automatically via Hustler native loader (`bin\\mods\\district-logos.dll`).",
            ],
            hotkeys: vec![],
            prerequisites: &["Hustler Native Loader (`bin\\mods\\district-logos.dll`)"],
            tips: &["Check `bin\\mods\\district-logos.log` to confirm patch status."],
            config_hint: None,
        }),
        "persistent-makeup" => Some(CuratedTemplate {
            summary: "Keeps Lucia's applied makeup intact so it no longer wears off over time or washes off in water.",
            how_to_open: "Passive — toggle ON in Mod Manager (currently disabled in `bin\\plugins\\.disabled\\`).",
            steps: &[
                "Toggle ON with the game closed, then visit a mirror or salon in-game to apply makeup — it will persist across sessions.",
            ],
            hotkeys: vec![],
            prerequisites: &["VISE Core (`vise-core`)"],
            tips: &["Safe to toggle ON or OFF anytime between sessions."],
            config_hint: None,
        }),
        "mandy-voice" => Some(CuratedTemplate {
            summary: "Companion native archive redirector & signature patcher for custom voice/RPF assets placed in `bin\\mods\\rpf\\`.",
            how_to_open: "Passive native helper configured via `bin\\mods\\mandy-voice.ini`.",
            steps: &[
                "Click 'Configure' to review `enabled`, `redirect`, `hook_files`, and `kernel_hook` in `mandy-voice.ini`.",
                "Note: `hook_files`, `kernel_hook`, and `probe` require a game restart; other flags hot-reload live.",
            ],
            hotkeys: vec![],
            prerequisites: &["Hustler Native Loader (`bin\\mods\\mandy-voice.asi`)"],
            tips: &["Standby status is normal when `redirect = off` and `hook_files = 0`."],
            config_hint: Some("bin/mods/mandy-voice.ini (Partial Hot Reload)"),
        }),
        "achievements" => Some(CuratedTemplate {
            summary: "Meritline Achievements overlay bringing custom single-player achievement popups and tracking to GTA VI PC.",
            how_to_open: "Toggle ON with the game closed (`bin\\mods\\Achievements.dll`).",
            steps: &[
                "Enable Achievements in Mod Manager and launch the game — achievement unlock notifications appear automatically as you play.",
                "Use 'Check Updates' in Mod Manager to check `iamdopamine/Meritline` releases on GitHub.",
            ],
            hotkeys: vec![],
            prerequisites: &["Hustler Native Loader (`bin\\mods\\Achievements.dll`)"],
            tips: &["Currently disabled in `bin\\mods\\.disabled\\Achievements.dll`; toggle ON anytime when the game is closed."],
            config_hint: None,
        }),
        _ => None,
    }
}

/// Builds a complete, structured "How to Use" guide for any mod (combining curated instructions
/// with live auto-extracted notes, detected hotkeys, and discovered README/doc files on disk!).
pub fn build_mod_usage_guide(mod_rec: &ModRecord, paths: &LauncherPaths) -> ModUsageGuide {
    let (doc_files, mut extracted_notes, extracted_hotkeys) =
        extract_disk_docs_and_notes(mod_rec, paths);

    if let Some(tpl) = curated_guide_for_id(&mod_rec.id) {
        let mut hotkeys = tpl.hotkeys;
        // Append any extra non-duplicate hotkeys discovered dynamically from user-edited configs/scripts
        for eh in extracted_hotkeys {
            let exists = hotkeys.iter().any(|h| {
                h.keys
                    .iter()
                    .map(|k| k.to_ascii_lowercase())
                    .collect::<Vec<_>>()
                    == eh
                        .keys
                        .iter()
                        .map(|k| k.to_ascii_lowercase())
                        .collect::<Vec<_>>()
            });
            if !exists && hotkeys.len() < 8 {
                hotkeys.push(eh);
            }
        }
        return ModUsageGuide {
            mod_id: mod_rec.id.clone(),
            display_name: mod_rec.display_name.clone(),
            curated: true,
            summary: tpl.summary.to_string(),
            how_to_open: tpl.how_to_open.to_string(),
            steps: tpl.steps.iter().map(|s| (*s).to_string()).collect(),
            hotkeys,
            prerequisites: tpl.prerequisites.iter().map(|s| (*s).to_string()).collect(),
            tips: tpl.tips.iter().map(|s| (*s).to_string()).collect(),
            config_hint: tpl.config_hint.map(|s| s.to_string()),
            extracted_notes,
            doc_files,
        };
    }

    // Fallback dynamic guide for any newly installed or third-party mod!
    let (how_to_open, default_steps, default_prereqs) = match mod_rec.loader_kind {
        LoaderKind::HustlerNative => (
            "Loaded automatically by Hustler's native mod loader from `bin\\mods\\` on game startup.".to_string(),
            vec![
                "Ensure the mod toggle switch is ON before launching GTA VI (do not use 'No Native Mods' safe launch).".to_string(),
                "Check any extracted README/config notes below for in-game hotkeys or menus.".to_string(),
                "Verify load confirmation in Diagnostics & Backups -> `logs\\play.log`.".to_string(),
            ],
            vec!["Hustler Native Loader (`bin\\mods\\`)".to_string()],
        ),
        LoaderKind::VisePlugin => (
            "Loaded automatically by VISE / ViceHook from `bin\\plugins\\` when `xinput1_4.dll` is active.".to_string(),
            vec![
                "Ensure both VISE Core and this plugin are toggled ON before launching GTA VI.".to_string(),
                "Check VISE Menu (Insert -> Extensions & Custom Menus) or the extracted notes below for controls.".to_string(),
                "If this mod ships an `.ini` file, click 'Configure' on the mod card to tune its options.".to_string(),
            ],
            vec!["VISE Core (`vise-core`)".to_string()],
        ),
        LoaderKind::ViseLuau => (
            "Executed automatically by `vise-luau.asi` from `bin\\scripts\\` (supports live reload when edited).".to_string(),
            vec![
                "Ensure VISE Core, VISE Luau, and this script are enabled, and stay below `max_scripts` in `bin\\vise.ini`.".to_string(),
                "Review the auto-extracted header comments below for in-game hotkeys, phone apps, or VISE Menu pages.".to_string(),
                "Inspect `bin\\vise.log` if the script logs startup status or errors.".to_string(),
            ],
            vec!["VISE Core (`vise-core`)".to_string(), "VISE Luau (`vise-luau`)".to_string()],
        ),
        LoaderKind::VisePackage => (
            "Loaded as an isolated VISE package from `bin\\packages\\<id>\\` (manifest `vise.mod.json`).".to_string(),
            vec![
                "Ensure VISE Core and VISE Luau are enabled alongside this package.".to_string(),
                "Check any extracted script comments or bundled README files below for controls and in-game triggers.".to_string(),
            ],
            vec!["VISE Core (`vise-core`)".to_string(), "VISE Luau (`vise-luau`)".to_string()],
        ),
        LoaderKind::ViseVfs => (
            "Mounted automatically by `vise-vfs.asi` from `bin\\mods\\stream\\` (Layer 2 streaming override).".to_string(),
            vec![
                "Make sure `VISE Virtual File System (vise-vfs.asi)` is toggled ON in Mod Manager.".to_string(),
                "Launch the game normally; overridden world/vehicle/model assets stream in automatically.".to_string(),
            ],
            vec!["VISE Core (`vise-core`)".to_string(), "VISE VFS (`vise-vfs`)".to_string()],
        ),
        LoaderKind::ViseTexture => (
            "Applied automatically by `vise-textures.asi` from `bin\\mods\\textures\\*.dgtex`.".to_string(),
            vec![
                "Ensure `VISE Texture Loader (vise-textures.asi)` is toggled ON in Mod Manager.".to_string(),
                "Launch the game — `.dgtex` texture replacements apply automatically in-game.".to_string(),
            ],
            vec!["VISE Core (`vise-core`)".to_string(), "VISE Textures (`vise-textures`)".to_string()],
        ),
        LoaderKind::MultiLayerBundle | LoaderKind::ConfigOnly => (
            "Multi-layer mod bundle spanning binaries, scripts, assets, or configs under `bin\\`.".to_string(),
            vec![
                "Ensure all required loaders shown in the Prerequisites pills are toggled ON.".to_string(),
                "Inspect the File Manifest tab and any auto-extracted README/INI notes below for usage instructions.".to_string(),
            ],
            mod_rec.dependencies.clone(),
        ),
    };

    let summary = mod_rec
        .description
        .clone()
        .or_else(|| extracted_notes.first().cloned())
        .unwrap_or_else(|| format!("Installed mod `{}`.", mod_rec.display_name));

    let config_hint = mod_rec.config_files.first().map(|c| {
        format!(
            "{} ({})",
            c.path,
            if c.hot_reload {
                "Hot Reload"
            } else {
                "Restart Required"
            }
        )
    });

    if extracted_notes.len() > 8 {
        extracted_notes.truncate(8);
    }

    ModUsageGuide {
        mod_id: mod_rec.id.clone(),
        display_name: mod_rec.display_name.clone(),
        curated: false,
        summary,
        how_to_open,
        steps: default_steps,
        hotkeys: extracted_hotkeys,
        prerequisites: default_prereqs,
        tips: vec![
            "You can bind a custom GitHub repo or JSON update feed for this mod via 'Set Update Source'.".to_string(),
            "Click 'Reveal' on any file in the File Manifest tab to inspect its exact folder on disk.".to_string(),
        ],
        config_hint,
        extracted_notes,
        doc_files,
    }
}

/// Builds the top-level general "How to Use Mods" guide + dynamic All-Mods Hotkey Cheatsheet
/// computed live from the user's installed mods!
pub fn build_general_usage_guide(
    mods: &[ModRecord],
    paths: &LauncherPaths,
) -> ModManagerUsageGuide {
    let sections = vec![
        GuideSection {
            id: "install".to_string(),
            title: "1. Installing New Mods Safely".to_string(),
            badge: "Drag & Drop".to_string(),
            summary: "Drop any `.vmod`, `.zip`, `.7z`, `.dll`, `.asi`, `.luau`, `.dgtex`, or unpacked folder anywhere onto the Mod Manager window — or click '+ Install Mod'.".to_string(),
            bullets: vec![
                "Every drop opens a read-only Staged Preview first — zero files are written until you review destinations and click 'Install'.".to_string(),
                "PE64 `.asi` / `.dll` binaries are automatically inspected to distinguish VISE plugins (`bin\\plugins\\`) from Hustler native mods (`bin\\mods\\`).".to_string(),
                "Collisions are caught before writing and every install creates an atomic rollback snapshot in `.launcher\\snapshots\\` so you can revert in 1 click.".to_string(),
            ],
        },
        GuideSection {
            id: "layers".to_string(),
            title: "2. Understanding the 6 Mod Layers".to_string(),
            badge: "Architecture".to_string(),
            summary: "GTA6HUST runs two complementary mod loaders side by side — Mod Manager indexes all 6 layers automatically:".to_string(),
            bullets: vec![
                "Hustler Native (`bin\\mods\\*.dll|*.asi`): Loaded directly by `larp.exe` (e.g., TrueKeys, Homestead, Motels, RVCamp).".to_string(),
                "VISE / ViceHook Plugins (`bin\\plugins\\*.asi`): Hosted by VISE Core (`xinput1_4.dll` + `vise_core.dll`) (e.g., Kerosene, WardrobeStudio, DrivingOverhaul, AutoIndicators).".to_string(),
                "VISE Luau Scripts (`bin\\scripts\\*.luau`): Hot-reloadable scripts hosted by `vise-luau.asi` (watch the 64-script `max_scripts` gauge in the top strip).".to_string(),
                "VISE Packages (`bin\\packages\\<id>\\`): Self-contained bundles with `vise.mod.json` (e.g., Better ATMs).".to_string(),
                "VFS Streaming (`bin\\mods\\stream\\`) & Textures (`bin\\mods\\textures\\*.dgtex`): Require `vise-vfs.asi` or `vise-textures.asi` enabled.".to_string(),
            ],
        },
        GuideSection {
            id: "toggle".to_string(),
            title: "3. Enabling, Disabling & Uninstalling Without Losing Data".to_string(),
            badge: "Non-Destructive".to_string(),
            summary: "Use the toggle switch on any mod card while the game is closed to pause or resume mods cleanly.".to_string(),
            bullets: vec![
                "Toggling OFF moves entry points to `.disabled\\` (or `.launcher\\disabled-staging\\` for stream/texture overrides) while preserving your configs and `scripts\\.data\\` save files.".to_string(),
                "Read-Only `<game>` Protection: The launcher NEVER writes or deletes files inside `game-dir.txt` (e.g. Wardrobe Studio's `<game>\\pack\\wardrobe000\\`).".to_string(),
                "Dead KBM Protection: Disabling TrueKeys prompts to re-enable Hustler Built-In KBM (`bindings.ini`) so your keyboard & mouse keep working.".to_string(),
                "Uninstall verifies SHA-256 hashes and keeps user-edited `.ini` & `.data\\` files unless you explicitly opt in to delete them.".to_string(),
            ],
        },
        GuideSection {
            id: "configure".to_string(),
            title: "4. Configuring Mods & In-Game Hotkeys".to_string(),
            badge: "Config Studio".to_string(),
            summary: "Click 'Configure' on any mod card with config files for structured editing, raw view, and live diff previews.".to_string(),
            bullets: vec![
                "Hot Reload configs (e.g. Motels, GunEcho, AutoIndicators, ImmersiveLights, Karma, No Filter) can be edited even while playing if you toggle 'Live-Reload Opt-In'.".to_string(),
                "Restart Required configs (e.g. `vise.ini`, `DrivingOverhaul.ini`, `WardrobeStudio.ini`) and Game Closed Only configs (`Kerosene\\settings.ini`) stay safely locked while GTA VI runs.".to_string(),
                "Open Controls Lab -> Mod Hotkeys to inspect cross-mod keybinding conflicts alongside TrueKeys and Hustler reserved keys.".to_string(),
            ],
        },
        GuideSection {
            id: "updates".to_string(),
            title: "5. Toggleable Online Mod Update Checker (Privacy-First)".to_string(),
            badge: "ON / OFF".to_string(),
            summary: "Control whether the Mod Manager checks GitHub, Forgejo, or custom JSON feeds for mod updates with the toolbar Online Updates switch.".to_string(),
            bullets: vec![
                "When Online Updates is OFF: ZERO outbound network requests are ever made by the Mod Manager (100% offline).".to_string(),
                "When ON: Click 'Check Updates' anytime to query verified upstream repos (VISE, Kerosene, NativeQuit, Homestead, Wardrobe Studio, Meritline) plus any custom sources you assign.".to_string(),
                "Expand any mod card and click 'Set Update Source' to point it at any GitHub `owner/repo`, Forgejo repo, or HTTPS JSON manifest URL.".to_string(),
            ],
        },
    ];

    let mut quick_hotkeys: Vec<QuickHotkeyRow> = Vec::new();
    for m in mods {
        let g = build_mod_usage_guide(m, paths);
        if let Some(first_hk) = g.hotkeys.first() {
            quick_hotkeys.push(QuickHotkeyRow {
                mod_id: m.id.clone(),
                mod_name: m.display_name.clone(),
                keys: first_hk.keys.clone(),
                action: first_hk.action.clone(),
                enabled: m.enabled,
            });
        }
    }
    quick_hotkeys.sort_by(|a, b| {
        b.enabled
            .cmp(&a.enabled)
            .then_with(|| a.mod_name.to_ascii_lowercase().cmp(&b.mod_name.to_ascii_lowercase()))
    });

    ModManagerUsageGuide {
        title: "How to Use GTA6HUST Mod Manager".to_string(),
        subtitle: "Step-by-step workflow for installing, configuring, updating, and activating your mods in-game.".to_string(),
        sections,
        quick_hotkeys,
    }
}

/// Dynamically scans a mod's owned/adjacent README files, Luau header comments, and INI comment
/// headers so newly installed third-party mods automatically get useful usage notes & doc links.
fn extract_disk_docs_and_notes(
    mod_rec: &ModRecord,
    paths: &LauncherPaths,
) -> (Vec<DiscoveredDocRef>, Vec<String>, Vec<HotkeyEntry>) {
    let mut doc_files: Vec<DiscoveredDocRef> = Vec::new();
    let mut seen_docs: HashSet<String> = HashSet::new();
    let mut notes: Vec<String> = Vec::new();
    let mut hotkeys: Vec<HotkeyEntry> = Vec::new();
    let mut seen_hk: HashSet<String> = HashSet::new();

    // 1. Discover README / USAGE / HOWTO files owned by this mod
    for f in &mod_rec.owned_files {
        if f.root != FileRoot::Bin {
            continue;
        }
        let low = f.rel_path.to_ascii_lowercase();
        let file_name = Path::new(&f.rel_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&f.rel_path);
        let name_low = file_name.to_ascii_lowercase();
        let is_doc = (name_low.starts_with("readme")
            || name_low.starts_with("usage")
            || name_low.starts_with("howto")
            || name_low.starts_with("guide")
            || name_low.ends_with(".md"))
            && !name_low.contains("license")
            && !name_low.contains("credits")
            && !name_low.contains("third-party")
            && !name_low.contains("ofl");

        if is_doc {
            let disp = format!("bin/{}", f.rel_path);
            if seen_docs.insert(low.clone()) {
                if let Some(abs) = f.resolve_current_path(&mod_rec.id, paths) {
                    let sz = std::fs::metadata(&abs).map(|m| m.len()).unwrap_or(0);
                    doc_files.push(DiscoveredDocRef {
                        label: file_name.to_string(),
                        rel_path: disp,
                        size_bytes: sz,
                    });
                    extract_readme_excerpt(&abs, &mut notes, &mut hotkeys, &mut seen_hk);
                }
            }
        }
    }

    // 2. Extract top comment lines from up to 2 primary `.luau` scripts owned by this mod
    let mut scripts_checked = 0usize;
    for f in &mod_rec.owned_files {
        if scripts_checked >= 2 {
            break;
        }
        if f.root == FileRoot::Bin
            && (f.role == FileRole::Script || f.rel_path.to_ascii_lowercase().ends_with(".luau"))
            && !f.rel_path.to_ascii_lowercase().contains("/lib/")
        {
            if let Some(abs) = f.resolve_current_path(&mod_rec.id, paths) {
                scripts_checked += 1;
                extract_comment_header(&abs, "--", &mut notes, &mut hotkeys, &mut seen_hk);
            }
        }
    }

    // 3. Extract top comment lines from up to 2 config `.ini` / `.txt` files owned by this mod
    for cfg in mod_rec.config_files.iter().take(2) {
        let abs = paths.root().join(cfg.path.replace('/', std::path::MAIN_SEPARATOR_STR));
        if abs.is_file() {
            extract_comment_header(&abs, ";", &mut notes, &mut hotkeys, &mut seen_hk);
            extract_comment_header(&abs, "#", &mut notes, &mut hotkeys, &mut seen_hk);
        }
    }

    notes.truncate(8);
    hotkeys.truncate(6);
    (doc_files, notes, hotkeys)
}

fn extract_readme_excerpt(
    path: &Path,
    notes: &mut Vec<String>,
    hotkeys: &mut Vec<HotkeyEntry>,
    seen_hk: &mut HashSet<String>,
) {
    let Ok(text) = read_text_sanitized(path) else {
        return;
    };
    let mut added = 0usize;
    for line in text.lines().take(70) {
        let t = line.trim();
        if t.is_empty()
            || t.starts_with("```")
            || t.starts_with('|')
            || t.starts_with("![")
            || t.starts_with("---")
        {
            continue;
        }
        let clean = t.trim_start_matches(['#', '*', '-', '>', ' ']).trim();
        if clean.len() < 12 || is_boilerplate_line(clean) {
            continue;
        }
        detect_hotkeys_in_line(clean, hotkeys, seen_hk);
        if added < 4 && !notes.iter().any(|n| n.eq_ignore_ascii_case(clean)) {
            notes.push(truncate_note(clean, 170));
            added += 1;
        }
    }
}

fn extract_comment_header(
    path: &Path,
    prefix: &str,
    notes: &mut Vec<String>,
    hotkeys: &mut Vec<HotkeyEntry>,
    seen_hk: &mut HashSet<String>,
) {
    let Ok(text) = read_text_sanitized(path) else {
        return;
    };
    let mut added = 0usize;
    for line in text.lines().take(35) {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let Some(rest) = t.strip_prefix(prefix) else {
            // Stop once we hit code / section header after leading comments (unless searching `;` vs `#`)
            if !t.starts_with("--") && !t.starts_with(';') && !t.starts_with('#') {
                break;
            }
            continue;
        };
        let clean = rest
            .trim_start_matches(['!', '-', ';', '#', '*', '=', ' '])
            .trim();
        if clean.len() < 12 || is_boilerplate_line(clean) {
            continue;
        }
        detect_hotkeys_in_line(clean, hotkeys, seen_hk);
        if added < 3 && !notes.iter().any(|n| n.eq_ignore_ascii_case(clean)) {
            notes.push(truncate_note(clean, 170));
            added += 1;
        }
    }
}

fn is_boilerplate_line(line: &str) -> bool {
    let low = line.to_ascii_lowercase();
    low.starts_with("strict")
        || low.contains("copyright")
        || low.contains("mit license")
        || low.contains("apache-2.0")
        || low.contains("all rights reserved")
        || low.starts_with("http://")
        || low.starts_with("https://")
}

fn truncate_note(s: &str, max_len: usize) -> String {
    if s.chars().count() <= max_len {
        s.to_string()
    } else {
        let prefix: String = s.chars().take(max_len.saturating_sub(3)).collect();
        format!("{prefix}...")
    }
}

fn detect_hotkeys_in_line(
    line: &str,
    out: &mut Vec<HotkeyEntry>,
    seen: &mut HashSet<String>,
) {
    let patterns = [
        ("Ctrl+Shift+", &["Ctrl", "Shift"][..]),
        ("Ctrl+Alt+", &["Ctrl", "Alt"][..]),
        ("Ctrl+", &["Ctrl"][..]),
        ("Alt+", &["Alt"][..]),
        ("Shift+", &["Shift"][..]),
    ];
    for (pat, mods) in patterns {
        if let Some(idx) = line.find(pat) {
            let after = &line[idx + pat.len()..];
            let key_tok: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == ' ')
                .collect();
            let key_clean = key_tok
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_matches(|c: char| !c.is_ascii_alphanumeric());
            if !key_clean.is_empty() && key_clean.len() <= 10 {
                let mut keys: Vec<String> = mods.iter().map(|m| (*m).to_string()).collect();
                keys.push(key_clean.to_string());
                let sig = keys.join("+").to_ascii_lowercase();
                if seen.insert(sig) {
                    out.push(HotkeyEntry {
                        keys,
                        action: truncate_note(line, 110),
                        context: Some("Auto-Detected".to_string()),
                    });
                }
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::mods::registry::{ModOrigin, ModSource, OwnedFile, ToggleMode};
    use tempfile::TempDir;

    fn dummy_mod(id: &str, name: &str, loader: LoaderKind, files: Vec<OwnedFile>) -> ModRecord {
        ModRecord {
            id: id.to_string(),
            display_name: name.to_string(),
            version: None,
            author: None,
            description: None,
            origin: ModOrigin::Discovered,
            loader_kind: loader,
            enabled: true,
            protected: false,
            has_external_game_files: false,
            entry_points: Vec::new(),
            owned_files: files,
            config_files: Vec::new(),
            log_sources: Vec::new(),
            dependencies: Vec::new(),
            conflicts: Vec::new(),
            installed_at_utc: "2026-12-26T00:00:00Z".to_string(),
            updated_at_utc: "2026-12-26T00:00:00Z".to_string(),
            source: ModSource::default(),
            update_source: None,
            notes: Vec::new(),
        }
    }

    #[test]
    fn curated_guides_cover_all_flagship_mods_and_dynamic_extractor_parses_unknown_mods() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        std::fs::create_dir_all(root.join("bin/scripts")).unwrap();
        std::fs::create_dir_all(root.join("bin/packages/demo_pkg")).unwrap();
        let paths = LauncherPaths::new(root.clone(), None);

        // Curated guides exist for flagship installed mods
        for id in [
            "vise-core",
            "kerosene",
            "homestead",
            "wardrobe-studio",
            "vice-hustling",
            "atm_mod",
            "bank-heist-mod",
            "driving-overhaul",
            "auto-indicators",
            "immersive-lights",
            "truekeys",
            "mandys-relove",
            "phone-kit",
            "leonida-estates",
            "native-quit",
            "nofilter",
            "love-lock",
            "karma-control",
            "helpme",
            "motels",
            "rvcamp",
            "vice-dealerships",
            "gunecho",
            "trunk-outfits",
        ] {
            let rec = dummy_mod(id, id, LoaderKind::VisePlugin, Vec::new());
            let guide = build_mod_usage_guide(&rec, &paths);
            assert!(guide.curated, "Expected curated guide for {id}");
            assert!(!guide.how_to_open.is_empty());
            assert!(!guide.steps.is_empty());
        }

        // Unknown brand-new mod with Luau header & README.md auto-extracts hotkeys + doc ref!
        std::fs::write(
            root.join("bin/scripts/super_drone.luau"),
            "-- Super Drone Camera v1.0\n-- Press Ctrl+Shift+D in free roam to deploy your camera drone.\n-- Use WASD to fly around Leonida.\nlocal x = 1\n",
        )
        .unwrap();
        std::fs::write(
            root.join("bin/packages/demo_pkg/README.md"),
            "# Super Drone\nDeploy a free camera drone anywhere in single-player.\nPress Alt+G to toggle thermal vision.\n",
        )
        .unwrap();

        let custom = dummy_mod(
            "super-drone",
            "Super Drone",
            LoaderKind::ViseLuau,
            vec![
                OwnedFile {
                    rel_path: "scripts/super_drone.luau".to_string(),
                    root: FileRoot::Bin,
                    role: FileRole::Script,
                    sha256_installed: None,
                    size_bytes: 120,
                    toggle_mode: ToggleMode::DotDisabled,
                    preserve_on_uninstall: false,
                    disabled_rel_path: None,
                },
                OwnedFile {
                    rel_path: "packages/demo_pkg/README.md".to_string(),
                    root: FileRoot::Bin,
                    role: FileRole::Asset,
                    sha256_installed: None,
                    size_bytes: 90,
                    toggle_mode: ToggleMode::Stay,
                    preserve_on_uninstall: false,
                    disabled_rel_path: None,
                },
            ],
        );

        let dyn_guide = build_mod_usage_guide(&custom, &paths);
        assert!(!dyn_guide.curated);
        assert_eq!(dyn_guide.doc_files.len(), 1);
        assert_eq!(dyn_guide.doc_files[0].rel_path, "bin/packages/demo_pkg/README.md");
        assert!(
            dyn_guide
                .extracted_notes
                .iter()
                .any(|n| n.contains("Ctrl+Shift+D"))
        );
        assert!(
            dyn_guide
                .hotkeys
                .iter()
                .any(|h| h.keys == vec!["Ctrl", "Shift", "D"])
        );
        assert!(
            dyn_guide
                .hotkeys
                .iter()
                .any(|h| h.keys == vec!["Alt", "G"])
        );
    }
}
