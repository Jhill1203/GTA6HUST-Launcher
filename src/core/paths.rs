use crate::ipc::protocol::{ApiError, ApiResult};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

pub const TITLE_ID: &str = "7952987A";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ConsoleTier {
    #[serde(rename = "x")]
    SeriesX,
    #[serde(rename = "s")]
    SeriesS,
}

impl ConsoleTier {
    pub fn as_str(self) -> &'static str {
        match self {
            ConsoleTier::SeriesX => "x",
            ConsoleTier::SeriesS => "s",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "x" | "series-x" | "series_x" | "seriesx" => Some(ConsoleTier::SeriesX),
            "s" | "series-s" | "series_s" | "seriess" => Some(ConsoleTier::SeriesS),
            _ => None,
        }
    }

    pub fn data_folder_name(self) -> &'static str {
        match self {
            ConsoleTier::SeriesX => "data",
            ConsoleTier::SeriesS => "data-series-s",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            ConsoleTier::SeriesX => "Series X",
            ConsoleTier::SeriesS => "Series S",
        }
    }

    pub fn other(self) -> Self {
        match self {
            ConsoleTier::SeriesX => ConsoleTier::SeriesS,
            ConsoleTier::SeriesS => ConsoleTier::SeriesX,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LauncherPaths {
    root: PathBuf,
    keep: PathBuf,
    dev_ui_dir: Option<PathBuf>,
}

impl LauncherPaths {
    pub fn new(root: PathBuf, dev_ui_dir: Option<PathBuf>) -> Self {
        let root = normalize_path(&root);
        let keep = if root.join(".larp-root").exists() {
            resolve_larp_keep_dir().unwrap_or_else(|| root.clone())
        } else {
            root.clone()
        };
        Self {
            root,
            keep,
            dev_ui_dir,
        }
    }

    /// Resolve default GTA6HUST root when `--root` is not passed:
    /// 1. Executable's parent directory if it contains `PLAY.cmd` or `bin/`.
    /// 2. Walk up ancestors from executable (handles running from `launcher/target/{debug,release}`).
    /// 3. Walk up ancestors from current working directory.
    /// 4. Fallback to executable's parent directory.
    pub fn resolve_default_root() -> PathBuf {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()));

        if let Some(ref dir) = exe_dir {
            if let Some(found) = find_port_root_upwards(dir) {
                return found;
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            if let Some(found) = find_port_root_upwards(&cwd) {
                return found;
            }
        }
        exe_dir.unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn resolve_dev_ui_dir(root: &Path) -> Option<PathBuf> {
        let candidates = [
            root.join("launcher").join("ui"),
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui"),
        ];
        candidates.into_iter().find(|p| p.is_dir())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn keep(&self) -> &Path {
        &self.keep
    }

    pub fn dev_ui_dir(&self) -> Option<&Path> {
        self.dev_ui_dir.as_deref()
    }

    pub fn is_larp_root_mode(&self) -> bool {
        self.root.join(".larp-root").exists()
    }

    // ---- Root config & scripts ----
    pub fn play_cmd(&self) -> PathBuf {
        self.root.join("PLAY.cmd")
    }
    pub fn game_dir_txt(&self) -> PathBuf {
        self.root.join("game-dir.txt")
    }
    pub fn console_txt(&self) -> PathBuf {
        self.keep.join("console.txt")
    }
    pub fn rays_txt(&self) -> PathBuf {
        self.keep.join("rays.txt")
    }
    pub fn dlss_preset_txt(&self) -> PathBuf {
        self.keep.join("dlss-preset.txt")
    }
    pub fn rr_preset_txt(&self) -> PathBuf {
        self.keep.join("rr-preset.txt")
    }
    pub fn bindings_ini(&self) -> PathBuf {
        self.root.join("bindings.ini")
    }
    pub fn mods_ini(&self) -> PathBuf {
        self.root.join("mods.ini")
    }

    // ---- Per-console data directories ----
    pub fn data_dir(&self, tier: ConsoleTier) -> PathBuf {
        self.keep.join(tier.data_folder_name())
    }
    pub fn title_dir(&self, tier: ConsoleTier) -> PathBuf {
        self.data_dir(tier).join(TITLE_ID)
    }
    pub fn settings_ini(&self, tier: ConsoleTier) -> PathBuf {
        self.title_dir(tier).join("settings.ini")
    }
    pub fn saves_dir(&self, tier: ConsoleTier) -> PathBuf {
        self.title_dir(tier).join("saves")
    }
    pub fn playing_lock(&self, tier: ConsoleTier) -> PathBuf {
        self.title_dir(tier).join("playing")
    }
    pub fn lost_with_txt(&self, tier: ConsoleTier) -> PathBuf {
        self.title_dir(tier).join("lost-with.txt")
    }
    pub fn crashes_log(&self, tier: ConsoleTier) -> PathBuf {
        self.title_dir(tier).join("crashes.log")
    }

    // ---- Shared cache, logs & legacy backups ----
    pub fn cache_dir(&self) -> PathBuf {
        self.keep.join("cache")
    }
    pub fn logs_dir(&self) -> PathBuf {
        self.keep.join("logs")
    }
    pub fn play_log(&self) -> PathBuf {
        self.logs_dir().join("play.log")
    }
    pub fn play_before_log(&self) -> PathBuf {
        self.logs_dir().join("play-before.log")
    }
    pub fn legacy_backups_dir(&self) -> PathBuf {
        self.root.join("backups")
    }
    pub fn legacy_truekeys_before_w4(&self) -> PathBuf {
        self.legacy_backups_dir().join("truekeys.ini.before-w4.bak")
    }

    // ---- bin/ binaries, graphics runtimes & mod dirs ----
    pub fn bin_dir(&self) -> PathBuf {
        self.root.join("bin")
    }
    pub fn bin_larp_exe(&self) -> PathBuf {
        #[cfg(not(windows))]
        {
            let native = self.bin_dir().join("larp");
            if native.is_file() {
                return native;
            }
        }
        self.bin_dir().join("larp.exe")
    }
    pub fn bin_hustler_exe(&self) -> PathBuf {
        #[cfg(not(windows))]
        {
            let native = self.bin_dir().join("hustler");
            if native.is_file() {
                return native;
            }
        }
        self.bin_dir().join("hustler.exe")
    }
    pub fn bin_hustler_game_dll(&self) -> PathBuf {
        self.bin_dir().join("hustler_game.dll")
    }
    pub fn bin_shadermaker_exe(&self) -> PathBuf {
        #[cfg(not(windows))]
        {
            let native = self.bin_dir().join("shadermaker");
            if native.is_file() {
                return native;
            }
        }
        self.bin_dir().join("shadermaker.exe")
    }
    pub fn wineprefix_dir(&self) -> PathBuf {
        self.launcher_data_dir().join("wineprefix")
    }
    pub fn bin_render_pack(&self) -> PathBuf {
        self.bin_dir().join("render.pack")
    }
    pub fn bin_render_pack_txt(&self) -> PathBuf {
        self.bin_dir().join("render.pack.txt")
    }
    pub fn bin_render_pack_log(&self) -> PathBuf {
        self.bin_dir().join("render.pack.log")
    }
    pub fn bin_made_txt(&self) -> PathBuf {
        self.bin_dir().join("made.txt")
    }
    pub fn bin_d3d12_dir(&self) -> PathBuf {
        self.bin_dir().join("D3D12")
    }
    pub fn bin_dlss_dir(&self) -> PathBuf {
        self.bin_dir().join("dlss")
    }
    pub fn bin_streamline_dir(&self) -> PathBuf {
        self.bin_dir().join("streamline")
    }
    pub fn bin_mods_dir(&self) -> PathBuf {
        self.bin_dir().join("mods")
    }
    pub fn bin_plugins_dir(&self) -> PathBuf {
        self.bin_dir().join("plugins")
    }
    pub fn bin_scripts_dir(&self) -> PathBuf {
        self.bin_dir().join("scripts")
    }
    pub fn bin_packages_dir(&self) -> PathBuf {
        self.bin_dir().join("packages")
    }
    pub fn bin_vise_ini(&self) -> PathBuf {
        self.bin_dir().join("vise.ini")
    }
    pub fn bin_vise_log(&self) -> PathBuf {
        self.bin_dir().join("vise.log")
    }
    pub fn bin_vise_manifest(&self) -> PathBuf {
        self.bin_dir().join(".vise-install-manifest.json")
    }
    pub fn bin_vise_mods_manifest(&self) -> PathBuf {
        self.bin_dir().join(".vise-mods-manifest.json")
    }
    pub fn bin_vise_bundle(&self) -> PathBuf {
        self.bin_dir().join("vise-bundle.json")
    }
    pub fn bin_vicehook_ini(&self) -> PathBuf {
        self.bin_dir().join("ViceHook.ini")
    }
    pub fn bin_xinput_dll(&self) -> PathBuf {
        self.bin_dir().join("xinput1_4.dll")
    }
    pub fn bin_xinput_dll_off(&self) -> PathBuf {
        self.bin_dir().join("xinput1_4.dll.off")
    }
    pub fn bin_truekeys_ini(&self) -> PathBuf {
        self.bin_dir().join("truekeys.ini")
    }
    pub fn bin_truekeys_status(&self) -> PathBuf {
        self.bin_dir().join("truekeys-status.txt")
    }
    pub fn bin_truekeys_names(&self) -> PathBuf {
        self.bin_dir().join("truekeys-names-1.txt")
    }

    // ---- .launcher/ portable state on same NTFS volume ----
    pub fn launcher_data_dir(&self) -> PathBuf {
        self.root.join(".launcher")
    }
    pub fn mods_registry_json(&self) -> PathBuf {
        self.launcher_data_dir().join("mods-registry.json")
    }
    pub fn mod_updates_cache_json(&self) -> PathBuf {
        self.launcher_data_dir().join("mod-updates-cache.json")
    }
    pub fn launcher_prefs_json(&self) -> PathBuf {
        self.launcher_data_dir().join("launcher-prefs.json")
    }
    pub fn baselines_dir(&self) -> PathBuf {
        self.launcher_data_dir().join("baselines")
    }
    pub fn backups_dir(&self) -> PathBuf {
        self.launcher_data_dir().join("backups")
    }
    pub fn default_save_backups_dir(&self) -> PathBuf {
        self.launcher_data_dir().join("save-backups")
    }
    pub fn snapshots_dir(&self) -> PathBuf {
        self.launcher_data_dir().join("snapshots")
    }
    pub fn staging_dir(&self) -> PathBuf {
        self.launcher_data_dir().join("staging")
    }
    pub fn disabled_staging_dir(&self) -> PathBuf {
        self.launcher_data_dir().join("disabled-staging")
    }
    pub fn crash_recovery_json(&self) -> PathBuf {
        self.launcher_data_dir().join("crash-recovery.json")
    }
    pub fn safe_bindings_ini(&self) -> PathBuf {
        self.launcher_data_dir().join("safe-bindings.ini")
    }
    pub fn runners_json(&self) -> PathBuf {
        self.launcher_data_dir().join("runners.json")
    }
    pub fn downloaded_runners_dir(&self) -> PathBuf {
        self.launcher_data_dir().join("runners")
    }
    pub fn downloads_cache_dir(&self) -> PathBuf {
        self.launcher_data_dir().join("downloads")
    }
    pub fn portwatch_cache_json(&self) -> PathBuf {
        self.launcher_data_dir().join("portwatch-cache.json")
    }
    pub fn themes_dir(&self) -> PathBuf {
        self.launcher_data_dir().join("themes")
    }
    pub fn updates_dir(&self) -> PathBuf {
        self.launcher_data_dir().join("updates")
    }

    /// Read-only official GTA VI artwork located inside `<game-dir>` (#29).
    /// Returns `None` if `game-dir.txt` is missing or the requested artwork does not exist.
    pub fn game_art_file(&self, route_name: &str) -> Option<PathBuf> {
        let filename = match route_name {
            "splash.png" => "xbs_splash.png",
            "logo.png" => "xbs_logo_480.png",
            "logo-small.png" => "xbs_logo_150.png",
            _ => return None,
        };
        let path = self.read_game_dir()?.join(filename);
        if path.is_file() { Some(path) } else { None }
    }

    // ---- %TEMP% NGX crash markers ----
    pub fn ngx_dlssnr_marker(&self) -> PathBuf {
        std::env::temp_dir().join("hustler_dlssnr_ngxf18.marker")
    }
    pub fn ngx_framewarp_marker(&self) -> PathBuf {
        std::env::temp_dir().join("hustler_framewarp_ngxf15.marker")
    }

    // ---- Read-only metadata readers ----
    pub fn read_game_dir(&self) -> Option<PathBuf> {
        let raw = std::fs::read_to_string(self.game_dir_txt()).ok()?;
        let line = raw.lines().next()?.trim().trim_matches('"');
        if line.is_empty() {
            None
        } else {
            Some(PathBuf::from(line.trim_end_matches(['\\', '/'])))
        }
    }

    pub fn read_console_tier(&self) -> ConsoleTier {
        std::fs::read_to_string(self.console_txt())
            .ok()
            .and_then(|s| ConsoleTier::from_str_opt(&s))
            .unwrap_or(ConsoleTier::SeriesX)
    }

    /// Dynamically parse `set "RELEASE=<n>"` from `PLAY.cmd` so port updates stay in sync.
    pub fn parse_play_cmd_release(&self) -> Option<u32> {
        let text = std::fs::read_to_string(self.play_cmd()).ok()?;
        for line in text.lines() {
            let trimmed = line.trim();
            let lower = trimmed.to_ascii_lowercase();
            if let Some(rest) = lower.strip_prefix("set ") {
                let rest = rest.trim().trim_matches('"');
                if let Some(val) = rest.strip_prefix("release=") {
                    if let Ok(num) = val.trim().trim_matches('"').parse::<u32>() {
                        return Some(num);
                    }
                }
            }
        }
        None
    }

    /// Hard invariant (#21.5): launcher MUST NEVER write, move, edit, or delete
    /// any file inside `<game-dir>` (`game-dir.txt`).
    pub fn assert_not_inside_game_dir(&self, target: &Path) -> ApiResult<()> {
        if let Some(game_dir) = self.read_game_dir() {
            let game_norm = canonical_or_normalized(&game_dir);
            let target_norm = canonical_or_normalized(target);
            if path_starts_with_ci(&target_norm, &game_norm) {
                return Err(ApiError::external_game_files(format!(
                    "Refusing mutation inside read-only game directory: {}",
                    target.display()
                )));
            }
        }
        Ok(())
    }

    /// Hard sandbox invariant: mutating operations must target paths under
    /// `root` or `keep` (never arbitrary external paths or `source/`/`backups/`).
    pub fn assert_writable_launcher_target(&self, target: &Path) -> ApiResult<()> {
        self.assert_not_inside_game_dir(target)?;

        let target_norm = canonical_or_normalized(target);
        let root_norm = canonical_or_normalized(&self.root);
        let keep_norm = canonical_or_normalized(&self.keep);

        if !path_starts_with_ci(&target_norm, &root_norm)
            && !path_starts_with_ci(&target_norm, &keep_norm)
        {
            return Err(ApiError::validation(format!(
                "Refusing write outside launcher root: {}",
                target.display()
            )));
        }

        // Explicitly protect zero-touch paths inside root.
        let protected = [
            self.play_cmd(),
            self.root.join("source"),
            self.legacy_backups_dir(),
            self.bin_dir().join(".backup"),
            self.bin_plugins_dir().join(".backup"),
            self.bin_vise_manifest(),
            self.bin_dir().join("profiles"),
        ];
        for p in &protected {
            let p_norm = canonical_or_normalized(p);
            if path_starts_with_ci(&target_norm, &p_norm) {
                return Err(ApiError::validation(format!(
                    "Refusing write to protected read-only path: {}",
                    target.display()
                )));
            }
        }
        Ok(())
    }

    /// Relative path from `root` using forward slashes for manifests & UI display.
    pub fn rel_to_root(&self, path: &Path) -> String {
        let p = canonical_or_normalized(path);
        let r = canonical_or_normalized(&self.root);
        strip_prefix_ci(&p, &r)
            .unwrap_or(p)
            .to_string_lossy()
            .replace('\\', "/")
    }
}

fn resolve_larp_keep_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA").map(|v| PathBuf::from(v).join("Hustler"))
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            let p = PathBuf::from(xdg);
            if !p.as_os_str().is_empty() {
                return Some(p.join("gta6hust"));
            }
        }
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share/gta6hust"))
    }
}

fn find_port_root_upwards(start: &Path) -> Option<PathBuf> {
    for ancestor in start.ancestors() {
        if ancestor.join("PLAY.cmd").is_file()
            || ancestor.join("PLAY.sh").is_file()
            || ancestor.join("bin").join("larp.exe").is_file()
            || ancestor.join("bin").join("larp").is_file()
        {
            return Some(ancestor.to_path_buf());
        }
    }
    None
}

pub fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub fn canonical_or_normalized(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return strip_verbatim_prefix(canon);
    }
    // Walk up until an existing ancestor can be canonicalized, then re-append tail.
    let norm = normalize_path(path);
    let mut tail = Vec::new();
    let mut cur = norm.as_path();
    while !cur.exists() {
        if let Some(name) = cur.file_name() {
            tail.push(name.to_os_string());
        } else {
            break;
        }
        match cur.parent() {
            Some(parent) => cur = parent,
            None => break,
        }
    }
    let mut base = std::fs::canonicalize(cur)
        .map(strip_verbatim_prefix)
        .unwrap_or_else(|_| cur.to_path_buf());
    for seg in tail.into_iter().rev() {
        base.push(seg);
    }
    normalize_path(&base)
}

fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{stripped}"))
    } else if let Some(stripped) = s.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path
    }
}

pub fn path_starts_with_ci(path: &Path, prefix: &Path) -> bool {
    let mut p_it = path.components();
    for pre in prefix.components() {
        match p_it.next() {
            Some(c)
                if c.as_os_str()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&pre.as_os_str().to_string_lossy()) => {}
            _ => return false,
        }
    }
    true
}

fn strip_prefix_ci(path: &Path, prefix: &Path) -> Option<PathBuf> {
    let mut p_it = path.components();
    for pre in prefix.components() {
        match p_it.next() {
            Some(c)
                if c.as_os_str()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&pre.as_os_str().to_string_lossy()) => {}
            _ => return None,
        }
    }
    Some(p_it.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn parse_release_and_guard_game_dir() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let game = tmp.path().join("GTA6Game");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(game.join("pack")).unwrap();
        std::fs::write(root.join("PLAY.cmd"), "@echo off\r\nset \"RELEASE=6\"\r\n").unwrap();
        std::fs::write(
            root.join("game-dir.txt"),
            format!("{}\r\n", game.display()),
        )
        .unwrap();

        let paths = LauncherPaths::new(root.clone(), None);
        assert_eq!(paths.parse_play_cmd_release(), Some(6));
        assert_eq!(paths.read_game_dir(), Some(game.clone()));

        // Must reject writes inside game dir
        assert!(paths
            .assert_not_inside_game_dir(&game.join("pack").join("wardrobe000").join("a.rpf"))
            .is_err());
        // Must reject protected paths inside root
        assert!(paths.assert_writable_launcher_target(&paths.play_cmd()).is_err());
        assert!(paths
            .assert_writable_launcher_target(&root.join("backups").join("old.bak"))
            .is_err());
        assert!(paths
            .assert_writable_launcher_target(&paths.bin_vise_manifest())
            .is_err());
        // Must allow legitimate config files inside root
        assert!(paths
            .assert_writable_launcher_target(&paths.settings_ini(ConsoleTier::SeriesX))
            .is_ok());
    }
}
