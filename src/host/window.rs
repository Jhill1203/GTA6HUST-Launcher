use crate::core::paths::LauncherPaths;
use crossbeam_channel::Sender;
#[cfg(windows)]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(windows)]
use std::ffi::c_void;
use std::path::Path;
use std::sync::Arc;
#[cfg(windows)]
use windows::Win32::Foundation::{HWND, POINT, RECT};
#[cfg(windows)]
use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
#[cfg(windows)]
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
#[cfg(windows)]
use windows::Win32::UI::HiDpi::GetDpiForSystem;
#[cfg(windows)]
use windows_core::BOOL;

pub const MIN_LOGICAL_WIDTH: f32 = 1280.0;
pub const MIN_LOGICAL_HEIGHT: f32 = 800.0;
pub const DEFAULT_LOGICAL_WIDTH: f32 = 1360.0;
pub const DEFAULT_LOGICAL_HEIGHT: f32 = 860.0;

#[cfg(windows)]
const DWMWA_USE_IMMERSIVE_DARK_MODE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(20);
#[cfg(windows)]
const DWMWA_CAPTION_COLOR: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(35);
#[cfg(windows)]
const DWMWA_TEXT_COLOR: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(36);

pub struct CoverArtLoaded {
    pub splash: Option<egui::ColorImage>,
    pub logo: Option<egui::ColorImage>,
    /// Optional 64x64 runtime window/taskbar icon loaded strictly read-only from the
    /// user's local `game-dir.txt` (`xbs_logo_480.png`); falls back to procedural VI icon.
    pub window_icon: Option<egui::IconData>,
}

/// Extract the Win32 `HWND` from an `eframe::Frame` using `raw-window-handle` (returns `None` on Linux).
#[cfg(windows)]
pub fn extract_hwnd_from_frame(frame: &eframe::Frame) -> Option<isize> {
    let handle = frame.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

#[cfg(not(windows))]
pub fn extract_hwnd_from_frame(_frame: &eframe::Frame) -> Option<isize> {
    None
}

/// Convert an `egui::Color32` into a Win32 `COLORREF` (`0x00BBGGRR`).
pub fn color32_to_colorref(c: egui::Color32) -> u32 {
    ((c.b() as u32) << 16) | ((c.g() as u32) << 8) | (c.r() as u32)
}

/// Apply native Windows 11 DWM titlebar tinting (`DWMWA_USE_IMMERSIVE_DARK_MODE`,
/// `DWMWA_CAPTION_COLOR`, `DWMWA_TEXT_COLOR`) matching the active theme palette.
#[cfg(windows)]
pub fn apply_theme_titlebar_hwnd(
    hwnd_raw: isize,
    bg: egui::Color32,
    text: egui::Color32,
    dark_mode: bool,
) {
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    unsafe {
        let dark = BOOL(if dark_mode { 1 } else { 0 });
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const BOOL).cast(),
            std::mem::size_of::<BOOL>() as u32,
        );

        let caption = color32_to_colorref(bg);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            (&caption as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );

        let text_ref = color32_to_colorref(text);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TEXT_COLOR,
            (&text_ref as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[cfg(not(windows))]
pub fn apply_theme_titlebar_hwnd(
    _hwnd_raw: isize,
    _bg: egui::Color32,
    _text: egui::Color32,
    _dark_mode: bool,
) {
}

/// Apply native Windows 11 dark mode and active theme titlebar caption tinting
/// (no-op on Linux where compositor/desktop theme manages native window decorations).
pub fn apply_dark_vice_titlebar_hwnd(hwnd_raw: isize) {
    apply_theme_titlebar_hwnd(
        hwnd_raw,
        crate::native_ui::theme::titlebar_bg(),
        crate::native_ui::theme::titlebar_text(),
        crate::native_ui::theme::is_dark_mode(),
    );
}

/// Clamp default logical window size (`1360x860`) to the primary monitor's DPI-adjusted work area.
#[cfg(windows)]
pub fn clamp_initial_size_for_primary_monitor(desired_w: f32, desired_h: f32) -> [f32; 2] {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            rcMonitor: RECT::default(),
            rcWork: RECT::default(),
            dwFlags: 0,
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            let dpi = GetDpiForSystem().max(96) as f32;
            let scale = (dpi / 96.0).max(0.5);
            let work_w = ((info.rcWork.right - info.rcWork.left) as f32) / scale;
            let work_h = ((info.rcWork.bottom - info.rcWork.top) as f32) / scale;
            let w = desired_w.min((work_w - 32.0).max(960.0));
            let h = desired_h.min((work_h - 48.0).max(640.0));
            return [w, h];
        }
    }
    [desired_w, desired_h]
}

#[cfg(not(windows))]
pub fn clamp_initial_size_for_primary_monitor(desired_w: f32, desired_h: f32) -> [f32; 2] {
    let monitors = crate::services::monitors::enumerate_monitors(0);
    if let Some(primary) = monitors
        .iter()
        .find(|m| m.is_primary)
        .or_else(|| monitors.first())
    {
        if primary.work_width > 0 && primary.work_height > 0 {
            let work_w = primary.work_width as f32;
            let work_h = primary.work_height as f32;
            let w = desired_w.min((work_w - 32.0).max(960.0));
            let h = desired_h.min((work_h - 48.0).max(640.0));
            return [w, h];
        }
    }
    [desired_w, desired_h]
}

/// Extract a PNG frame (preferring 64x64 or 48x48) from our embedded Vista+ multi-size
/// `assets/icon.ico` into an `egui::IconData` for the native window & taskbar icon.
pub fn extract_window_icon_from_ico(ico_bytes: &[u8]) -> Option<egui::IconData> {
    if ico_bytes.len() < 6 {
        return None;
    }
    let count = u16::from_le_bytes([ico_bytes[4], ico_bytes[5]]) as usize;
    if ico_bytes.len() < 6 + count * 16 {
        return None;
    }

    let mut best_slice: Option<(u32, &[u8])> = None;
    for i in 0..count {
        let base = 6 + i * 16;
        let raw_w = ico_bytes[base];
        let dim = if raw_w == 0 { 256u32 } else { raw_w as u32 };
        let size = u32::from_le_bytes([
            ico_bytes[base + 8],
            ico_bytes[base + 9],
            ico_bytes[base + 10],
            ico_bytes[base + 11],
        ]) as usize;
        let offset = u32::from_le_bytes([
            ico_bytes[base + 12],
            ico_bytes[base + 13],
            ico_bytes[base + 14],
            ico_bytes[base + 15],
        ]) as usize;

        if offset + size <= ico_bytes.len() && size >= 8 {
            let slice = &ico_bytes[offset..offset + size];
            // PNG signature check
            if &slice[..4] == b"\x89PNG" {
                let score = match dim {
                    64 => 100,
                    48 => 90,
                    256 => 80,
                    32 => 70,
                    _ => 50,
                };
                if best_slice.map(|(s, _)| score > s).unwrap_or(true) {
                    best_slice = Some((score, slice));
                }
            }
        }
    }

    let (_, png_bytes) = best_slice?;
    let dyn_img = image::load_from_memory_with_format(png_bytes, image::ImageFormat::Png).ok()?;
    let rgba = dyn_img.to_rgba8();
    let (width, height) = rgba.dimensions();
    Some(egui::IconData {
        rgba: rgba.into_raw(),
        width,
        height,
    })
}

/// Register native OS typography (Windows: `Segoe UI` + `Cascadia Mono`/`Consolas`;
/// Linux: `Inter`/`Noto Sans`/`Ubuntu`/`DejaVu Sans` + `JetBrains Mono`/`DejaVu Sans Mono`)
/// with `egui`'s default fallback preserved for glyphs.
#[cfg(windows)]
pub fn register_windows_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    let fonts_dir = std::env::var_os("SystemRoot")
        .map(|s| std::path::PathBuf::from(s).join("Fonts"))
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows\Fonts"));

    let load_font = |names: &[&str]| -> Option<Vec<u8>> {
        for name in names {
            let p = fonts_dir.join(name);
            if let Ok(bytes) = std::fs::read(&p) {
                return Some(bytes);
            }
        }
        None
    };

    if let Some(regular) = load_font(&["segoeui.ttf", "SegUIVar.ttf"]) {
        fonts.font_data.insert(
            "win_segoe_ui".to_owned(),
            Arc::new(egui::FontData::from_owned(regular)),
        );
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "win_segoe_ui".to_owned());
    }

    if let Some(semibold) = load_font(&["seguisb.ttf", "segoeuib.ttf", "segoeui.ttf"]) {
        fonts.font_data.insert(
            "win_segoe_semibold".to_owned(),
            Arc::new(egui::FontData::from_owned(semibold)),
        );
        let mut semibold_chain = vec!["win_segoe_semibold".to_owned()];
        if let Some(prop) = fonts.families.get(&egui::FontFamily::Proportional) {
            for f in prop {
                if f != "win_segoe_semibold" {
                    semibold_chain.push(f.clone());
                }
            }
        }
        fonts
            .families
            .insert(egui::FontFamily::Name("semibold".into()), semibold_chain);
    } else {
        let fallback = fonts
            .families
            .get(&egui::FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        fonts
            .families
            .insert(egui::FontFamily::Name("semibold".into()), fallback);
    }

    if let Some(mono) = load_font(&["CascadiaMono.ttf", "consola.ttf"]) {
        fonts.font_data.insert(
            "win_mono".to_owned(),
            Arc::new(egui::FontData::from_owned(mono)),
        );
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "win_mono".to_owned());
    }

    ctx.set_fonts(fonts);
}

#[cfg(not(windows))]
pub fn register_windows_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    let mut search_roots = vec![
        std::path::PathBuf::from("/usr/share/fonts"),
        std::path::PathBuf::from("/usr/local/share/fonts"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        search_roots.push(std::path::PathBuf::from(home).join(".local/share/fonts"));
    }

    let load_linux_font = |rel_candidates: &[&str]| -> Option<Vec<u8>> {
        for root in &search_roots {
            for rel in rel_candidates {
                let p = root.join(rel);
                if let Ok(bytes) = std::fs::read(&p) {
                    return Some(bytes);
                }
            }
        }
        None
    };

    if let Some(regular) = load_linux_font(&[
        "truetype/inter/Inter-Regular.ttf",
        "inter/Inter-Regular.ttf",
        "truetype/noto/NotoSans-Regular.ttf",
        "noto/NotoSans-Regular.ttf",
        "truetype/ubuntu/Ubuntu-R.ttf",
        "ubuntu/Ubuntu-R.ttf",
        "truetype/liberation/LiberationSans-Regular.ttf",
        "truetype/dejavu/DejaVuSans.ttf",
        "TTF/DejaVuSans.ttf",
    ]) {
        fonts.font_data.insert(
            "linux_sans".to_owned(),
            Arc::new(egui::FontData::from_owned(regular)),
        );
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "linux_sans".to_owned());
    }

    if let Some(semibold) = load_linux_font(&[
        "truetype/inter/Inter-SemiBold.ttf",
        "inter/Inter-SemiBold.ttf",
        "truetype/noto/NotoSans-SemiBold.ttf",
        "truetype/noto/NotoSans-Bold.ttf",
        "noto/NotoSans-Bold.ttf",
        "truetype/ubuntu/Ubuntu-M.ttf",
        "truetype/ubuntu/Ubuntu-B.ttf",
        "truetype/liberation/LiberationSans-Bold.ttf",
        "truetype/dejavu/DejaVuSans-Bold.ttf",
        "TTF/DejaVuSans-Bold.ttf",
    ]) {
        fonts.font_data.insert(
            "linux_semibold".to_owned(),
            Arc::new(egui::FontData::from_owned(semibold)),
        );
        let mut semibold_chain = vec!["linux_semibold".to_owned()];
        if let Some(prop) = fonts.families.get(&egui::FontFamily::Proportional) {
            for f in prop {
                if f != "linux_semibold" {
                    semibold_chain.push(f.clone());
                }
            }
        }
        fonts
            .families
            .insert(egui::FontFamily::Name("semibold".into()), semibold_chain);
    } else {
        let fallback = fonts
            .families
            .get(&egui::FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        fonts
            .families
            .insert(egui::FontFamily::Name("semibold".into()), fallback);
    }

    if let Some(mono) = load_linux_font(&[
        "truetype/jetbrains-mono/JetBrainsMono-Regular.ttf",
        "jetbrains-mono/JetBrainsMono-Regular.ttf",
        "truetype/ubuntu/UbuntuMono-R.ttf",
        "truetype/liberation/LiberationMono-Regular.ttf",
        "truetype/dejavu/DejaVuSansMono.ttf",
        "TTF/DejaVuSansMono.ttf",
    ]) {
        fonts.font_data.insert(
            "linux_mono".to_owned(),
            Arc::new(egui::FontData::from_owned(mono)),
        );
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "linux_mono".to_owned());
    }

    ctx.set_fonts(fonts);
}

/// Asynchronously read & decode official GTA VI cover artwork (`xbs_splash.png`,
/// `xbs_logo_480.png`) strictly read-only from `<game-dir>` without blocking UI startup.
pub fn spawn_cover_art_loader(
    paths: Arc<LauncherPaths>,
    tx: Sender<CoverArtLoaded>,
    egui_ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("gta6-cover-loader".to_string())
        .spawn(move || {
            let splash = paths
                .game_art_file("splash.png")
                .and_then(|p| decode_png_to_color_image(&p, 1920));
            let (logo, window_icon) = match paths.game_art_file("logo.png") {
                Some(p) => (
                    decode_png_to_color_image(&p, 512),
                    decode_png_to_window_icon(&p, 64),
                ),
                None => (None, None),
            };
            let _ = tx.send(CoverArtLoaded {
                splash,
                logo,
                window_icon,
            });
            egui_ctx.request_repaint();
        })
        .ok();
}

fn decode_png_to_window_icon(path: &Path, dim: u32) -> Option<egui::IconData> {
    let bytes = std::fs::read(path).ok()?;
    let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?;
    let resized = img.resize_exact(dim, dim, image::imageops::FilterType::Triangle);
    let rgba = resized.to_rgba8();
    let (width, height) = rgba.dimensions();
    Some(egui::IconData {
        rgba: rgba.into_raw(),
        width,
        height,
    })
}

fn decode_png_to_color_image(path: &Path, max_width: u32) -> Option<egui::ColorImage> {
    let bytes = std::fs::read(path).ok()?;
    let mut img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?;
    if img.width() > max_width {
        let new_h = ((img.height() as f64) * (max_width as f64 / img.width() as f64))
            .round()
            .max(1.0) as u32;
        img = img.resize(max_width, new_h, image::imageops::FilterType::Triangle);
    }
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_ico_decodes_cleanly() {
        let bytes = include_bytes!("../../assets/icon.ico");
        let icon = extract_window_icon_from_ico(bytes).expect("icon.ico must decode");
        assert!(icon.width >= 32 && icon.height >= 32);
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
    }
}
