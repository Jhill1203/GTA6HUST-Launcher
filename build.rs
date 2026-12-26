fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");

    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        if std::path::Path::new("assets/icon.ico").exists() {
            res.set_icon("assets/icon.ico");
        }
        res.set("ProductName", "Grand Theft Auto VI — Hustler Launcher");
        res.set(
            "FileDescription",
            "Grand Theft Auto VI Native PC Launcher, Config Studio & Mod Manager",
        );
        res.set("OriginalFilename", "GTA6HUST-Launcher.exe");
        res.set("LegalCopyright", "GTA6HUST Launcher");
        if let Err(err) = res.compile() {
            println!("cargo:warning=winresource compile skipped: {err}");
        }
    }
}
