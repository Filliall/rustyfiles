//! Linux file action helpers (wallpaper, font installation, file type checks).

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn ext(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

pub fn is_image(p: &Path) -> bool {
    matches!(ext(p).as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp" | "gif" | "tif" | "tiff")
}

pub fn is_font(p: &Path) -> bool {
    matches!(ext(p).as_str(), "ttf" | "otf" | "ttc" | "woff" | "woff2")
}

pub fn is_runnable(p: &Path) -> bool {
    if matches!(ext(p).as_str(), "sh" | "appimage" | "desktop") {
        return true;
    }
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
}

pub fn is_msi(_p: &Path) -> bool {
    false
}

pub fn is_disk_image(p: &Path) -> bool {
    matches!(ext(p).as_str(), "iso" | "img")
}

pub fn has_verb(_p: &Path, _verb: &str) -> bool {
    false
}

pub fn set_wallpaper(path: &Path) -> anyhow::Result<()> {
    let uri = format!("file://{}", path.display());
    if Command::new("plasma-apply-wallpaperimage").arg(path).status().is_ok_and(|s| s.success()) {
        return Ok(());
    }
    let _ = Command::new("gsettings")
        .args(["set", "org.gnome.desktop.background", "picture-uri", &uri])
        .status();
    let _ = Command::new("gsettings")
        .args(["set", "org.gnome.desktop.background", "picture-uri-dark", &uri])
        .status();
    Ok(())
}

pub fn install_font_for_user(path: &Path) -> anyhow::Result<PathBuf> {
    let fonts_dir = dirs::data_local_dir()
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from("/tmp")).join(".local/share"))
        .join("fonts");
    std::fs::create_dir_all(&fonts_dir)?;
    let name = path.file_name().ok_or_else(|| anyhow::anyhow!("missing file name"))?;
    let dst = fonts_dir.join(name);
    std::fs::copy(path, &dst)?;
    let _ = Command::new("fc-cache").arg("-f").arg(&fonts_dir).spawn();
    Ok(dst)
}
