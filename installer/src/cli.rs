use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Install,
    Uninstall,
    Help,
    Version,
}

#[derive(Debug, Clone)]
pub struct CliArgs {
    pub mode: Mode,
    pub silent: bool,
    pub install_dir: Option<PathBuf>,
    pub payload_path: Option<PathBuf>,
    pub create_desktop_shortcut: bool,
    pub create_start_menu_shortcut: bool,
    pub launch_after_install: bool,
    /// Optional isolated overrides for %TEMP% integration testing (never touch host Desktop/Start Menu/HKCU ARP).
    pub desktop_dir_override: Option<PathBuf>,
    pub start_menu_dir_override: Option<PathBuf>,
    pub registry_subkey_override: Option<String>,
    pub skip_registry: bool,
    pub no_self_delete: bool,
    /// Optional visual QA screenshot hooks (`welcome|license|options|complete|uninstall`).
    pub screenshot_step: Option<String>,
    pub screenshot_out: Option<PathBuf>,
}

impl Default for CliArgs {
    fn default() -> Self {
        Self {
            mode: Mode::Install,
            silent: false,
            install_dir: None,
            payload_path: None,
            create_desktop_shortcut: true,
            create_start_menu_shortcut: true,
            launch_after_install: false,
            desktop_dir_override: None,
            start_menu_dir_override: None,
            registry_subkey_override: None,
            skip_registry: false,
            no_self_delete: false,
            screenshot_step: None,
            screenshot_out: None,
        }
    }
}

pub fn invoked_as_uninstaller(exe_path: Option<&Path>) -> bool {
    exe_path
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .map(|stem| stem.eq_ignore_ascii_case("uninstall"))
        .unwrap_or(false)
}

pub fn parse_args<I, S>(args: I, exe_path: Option<&Path>) -> Result<CliArgs, String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut cfg = CliArgs::default();
    if invoked_as_uninstaller(exe_path) {
        cfg.mode = Mode::Uninstall;
    }

    let raw: Vec<String> = args.into_iter().map(Into::into).collect();
    let mut i = 0usize;
    let mut explicit_install = false;

    while i < raw.len() {
        let arg = raw[i].as_str();
        match arg {
            "-h" | "--help" | "/?" => {
                cfg.mode = Mode::Help;
                return Ok(cfg);
            }
            "-V" | "--version" => {
                cfg.mode = Mode::Version;
                return Ok(cfg);
            }
            "--silent" | "/S" | "/s" | "-q" | "--quiet" => {
                cfg.silent = true;
            }
            "--uninstall" | "/U" | "/u" => {
                cfg.mode = Mode::Uninstall;
            }
            "--install" => {
                explicit_install = true;
                cfg.mode = Mode::Install;
            }
            "--install-dir" | "--dir" => {
                i += 1;
                let val = raw
                    .get(i)
                    .ok_or_else(|| format!("{arg} requires a directory path"))?;
                cfg.install_dir = Some(PathBuf::from(val));
            }
            "--payload" => {
                i += 1;
                let val = raw
                    .get(i)
                    .ok_or_else(|| "--payload requires a file path".to_owned())?;
                cfg.payload_path = Some(PathBuf::from(val));
            }
            "--desktop-shortcut" => {
                cfg.create_desktop_shortcut = true;
            }
            "--no-desktop-shortcut" => {
                cfg.create_desktop_shortcut = false;
            }
            "--start-menu-shortcut" => {
                cfg.create_start_menu_shortcut = true;
            }
            "--no-start-menu-shortcut" => {
                cfg.create_start_menu_shortcut = false;
            }
            "--launch" => {
                cfg.launch_after_install = true;
            }
            "--no-launch" => {
                cfg.launch_after_install = false;
            }
            "--desktop-dir" => {
                i += 1;
                let val = raw
                    .get(i)
                    .ok_or_else(|| "--desktop-dir requires a directory path".to_owned())?;
                cfg.desktop_dir_override = Some(PathBuf::from(val));
            }
            "--start-menu-dir" => {
                i += 1;
                let val = raw
                    .get(i)
                    .ok_or_else(|| "--start-menu-dir requires a directory path".to_owned())?;
                cfg.start_menu_dir_override = Some(PathBuf::from(val));
            }
            "--registry-subkey" => {
                i += 1;
                let val = raw
                    .get(i)
                    .ok_or_else(|| "--registry-subkey requires a registry subkey".to_owned())?;
                cfg.registry_subkey_override = Some(val.clone());
            }
            "--no-registry" | "--skip-registry" => {
                cfg.skip_registry = true;
            }
            "--no-self-delete" => {
                cfg.no_self_delete = true;
            }
            "--screenshot-step" => {
                i += 1;
                let val = raw
                    .get(i)
                    .ok_or_else(|| "--screenshot-step requires a step name".to_owned())?;
                cfg.screenshot_step = Some(val.clone());
            }
            "--screenshot-out" => {
                i += 1;
                let val = raw
                    .get(i)
                    .ok_or_else(|| "--screenshot-out requires an output PNG path".to_owned())?;
                cfg.screenshot_out = Some(PathBuf::from(val));
            }
            _ => {
                if let Some(rest) = arg.strip_prefix("--install-dir=") {
                    cfg.install_dir = Some(PathBuf::from(rest));
                } else if let Some(rest) = arg.strip_prefix("/D=").or_else(|| arg.strip_prefix("/d=")) {
                    cfg.install_dir = Some(PathBuf::from(rest));
                } else if let Some(rest) = arg.strip_prefix("--payload=") {
                    cfg.payload_path = Some(PathBuf::from(rest));
                } else if let Some(rest) = arg.strip_prefix("--desktop-dir=") {
                    cfg.desktop_dir_override = Some(PathBuf::from(rest));
                } else if let Some(rest) = arg.strip_prefix("--start-menu-dir=") {
                    cfg.start_menu_dir_override = Some(PathBuf::from(rest));
                } else if let Some(rest) = arg.strip_prefix("--registry-subkey=") {
                    cfg.registry_subkey_override = Some(rest.to_owned());
                } else if let Some(rest) = arg.strip_prefix("--screenshot-step=") {
                    cfg.screenshot_step = Some(rest.to_owned());
                } else if let Some(rest) = arg.strip_prefix("--screenshot-out=") {
                    cfg.screenshot_out = Some(PathBuf::from(rest));
                } else {
                    return Err(format!("Unknown argument: {arg}"));
                }
            }
        }
        i += 1;
    }

    if explicit_install && cfg.mode == Mode::Uninstall {
        cfg.mode = Mode::Install;
    }

    Ok(cfg)
}

pub fn usage_text() -> String {
    format!(
        "GTA6HUST Launcher Setup v{}\n\
         Per-user Windows installer & uninstaller (zero UAC / zero admin required)\n\n\
         USAGE:\n\
           GTA6HUST-Launcher-Setup.exe [OPTIONS]\n\n\
         OPTIONS:\n\
           --silent, /S                 Run unattended without opening the GUI wizard\n\
           --install-dir <PATH>, /D=<P> Target installation directory (default: %LOCALAPPDATA%\\Programs\\GTA6HUST-Launcher)\n\
           --uninstall                  Uninstall an existing GTA6HUST Launcher installation\n\
           --payload <PATH>             Override embedded GTA6HUST-Launcher.exe payload binary\n\
           --no-desktop-shortcut        Skip creating the Desktop shortcut\n\
           --no-start-menu-shortcut     Skip creating the Start Menu shortcuts\n\
           --launch                     Launch GTA6HUST Launcher after silent install\n\
           --skip-registry              Skip HKCU Add/Remove Programs registration\n\
           --desktop-dir <PATH>         Override Desktop folder path (isolated testing)\n\
           --start-menu-dir <PATH>      Override Start Menu Programs folder path (isolated testing)\n\
           --registry-subkey <SUBKEY>   Override HKCU registry subkey (isolated testing)\n\
           --no-self-delete             Do not schedule uninstall.exe self-deletion\n\
           -V, --version                Print setup version\n\
           -h, --help                   Show this help message\n",
        crate::payload::APP_VERSION
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_silent_install_and_overrides() {
        let parsed = parse_args(
            [
                "--silent",
                "--install-dir",
                r"C:\Temp\MyInstall",
                "--no-desktop-shortcut",
                "--skip-registry",
                "--payload=C:\\Temp\\fake.exe",
            ],
            Some(Path::new("GTA6HUST-Launcher-Setup.exe")),
        )
        .expect("parse must succeed");

        assert_eq!(parsed.mode, Mode::Install);
        assert!(parsed.silent);
        assert_eq!(parsed.install_dir, Some(PathBuf::from(r"C:\Temp\MyInstall")));
        assert!(!parsed.create_desktop_shortcut);
        assert!(parsed.create_start_menu_shortcut);
        assert!(parsed.skip_registry);
        assert_eq!(parsed.payload_path, Some(PathBuf::from(r"C:\Temp\fake.exe")));
    }

    #[test]
    fn uninstall_exe_name_defaults_to_uninstall_mode() {
        let parsed = parse_args(
            ["/S", "/D=H:\\GTA6HUST"],
            Some(Path::new(r"H:\GTA6HUST\uninstall.exe")),
        )
        .expect("parse must succeed");

        assert_eq!(parsed.mode, Mode::Uninstall);
        assert!(parsed.silent);
        assert_eq!(parsed.install_dir, Some(PathBuf::from(r"H:\GTA6HUST")));
    }

    #[test]
    fn rejects_unknown_flag() {
        let err = parse_args(["--bogus-flag"], None).expect_err("must reject unknown flag");
        assert!(err.contains("Unknown argument"));
    }
}
