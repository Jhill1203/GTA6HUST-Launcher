#![cfg_attr(
    all(target_os = "windows", not(debug_assertions), not(test)),
    windows_subsystem = "windows"
)]

mod cli;
mod engine;
mod payload;
mod registry;
mod shortcuts;
mod theme;
mod wizard;

use cli::{CliArgs, Mode};
use std::process::ExitCode;

#[cfg(windows)]
fn attach_parent_console_if_cli() {
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_parent_console_if_cli() {}

fn run_silent_install(args: &CliArgs) -> Result<(), String> {
    let install_dir = args
        .install_dir
        .clone()
        .or_else(|| {
            if args.skip_registry {
                None
            } else {
                engine::detect_existing_install_dir(args.registry_subkey_override.as_deref())
            }
        })
        .unwrap_or_else(shortcuts::default_install_dir);

    let req = engine::InstallRequest {
        install_dir,
        payload_path: args.payload_path.clone(),
        create_desktop_shortcut: args.create_desktop_shortcut,
        create_start_menu_shortcut: args.create_start_menu_shortcut,
        desktop_dir_override: args.desktop_dir_override.clone(),
        start_menu_dir_override: args.start_menu_dir_override.clone(),
        registry_subkey_override: args.registry_subkey_override.clone(),
        skip_registry: args.skip_registry,
    };

    let report = engine::perform_install(&req, |prog| {
        println!("[{:>3}%] {}", (prog.fraction * 100.0).round() as u32, prog.message);
    })?;

    println!(
        "Installed {} v{} -> {} ({} bytes, manifest: {}, sha256: {}, shortcuts: {}, registry: {})",
        payload::APP_DISPLAY_NAME,
        payload::APP_VERSION,
        report.install_dir.display(),
        report.total_bytes,
        report.manifest_file.display(),
        report.launcher_sha256,
        report.shortcuts_created.len(),
        if report.registry_subkey_written.is_some() {
            "registered"
        } else {
            "skipped"
        }
    );

    if args.launch_after_install && !report.is_dev_stub {
        engine::launch_installed_launcher(&report.install_dir)?;
    }

    Ok(())
}

fn run_silent_uninstall(args: &CliArgs) -> Result<(), String> {
    let req = engine::UninstallRequest {
        install_dir: args.install_dir.clone(),
        desktop_dir_override: args.desktop_dir_override.clone(),
        start_menu_dir_override: args.start_menu_dir_override.clone(),
        registry_subkey_override: args.registry_subkey_override.clone(),
        skip_registry: args.skip_registry,
        no_self_delete: args.no_self_delete,
    };

    let report = engine::perform_uninstall(&req, |prog| {
        println!("[{:>3}%] {}", (prog.fraction * 100.0).round() as u32, prog.message);
    })?;

    println!(
        "Uninstalled {} from {} (files removed: {}, shortcuts removed: {}, registry removed: {}, dir removed: {}, self_delete: {})",
        payload::APP_DISPLAY_NAME,
        report.install_dir.display(),
        report.files_removed.len(),
        report.shortcuts_removed.len(),
        report.registry_removed,
        report.install_dir_removed,
        report.self_delete_scheduled
    );
    Ok(())
}

fn main() -> ExitCode {
    let exe_path = std::env::current_exe().ok();
    let args = match cli::parse_args(std::env::args().skip(1), exe_path.as_deref()) {
        Ok(a) => a,
        Err(err) => {
            attach_parent_console_if_cli();
            eprintln!("Error: {err}\n");
            eprintln!("{}", cli::usage_text());
            return ExitCode::from(2);
        }
    };

    match args.mode {
        Mode::Help => {
            attach_parent_console_if_cli();
            print!("{}", cli::usage_text());
            ExitCode::SUCCESS
        }
        Mode::Version => {
            attach_parent_console_if_cli();
            println!(
                "{} Setup v{} (payload_embedded={})",
                payload::APP_DISPLAY_NAME,
                payload::APP_VERSION,
                payload::PAYLOAD_EMBEDDED
            );
            ExitCode::SUCCESS
        }
        Mode::Install if args.silent => {
            attach_parent_console_if_cli();
            match run_silent_install(&args) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("Install failed: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Mode::Uninstall if args.silent => {
            attach_parent_console_if_cli();
            match run_silent_uninstall(&args) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("Uninstall failed: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Mode::Install | Mode::Uninstall => match wizard::run_wizard(args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                attach_parent_console_if_cli();
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        },
    }
}
