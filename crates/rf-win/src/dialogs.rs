//! Native Linux file/folder dialogs (kdialog / zenity) and XDG autostart entries.

use std::path::{Path, PathBuf};
use std::process::Command;

pub enum Pick<'a> {
    File { filters: &'a [(&'a str, &'a str)] },
    Folder,
    Save { filters: &'a [(&'a str, &'a str)], default_name: &'a str },
}

pub fn pick(_owner: isize, title: &str, kind: Pick<'_>) -> Option<PathBuf> {
    // Prefer kdialog on KDE, zenity elsewhere
    let is_kde = std::env::var("XDG_CURRENT_DESKTOP")
        .map(|s| s.to_ascii_lowercase().contains("kde"))
        .unwrap_or(false);

    if is_kde {
        if let Some(p) = try_kdialog(title, &kind) {
            return Some(p);
        }
        return try_zenity(title, &kind);
    }
    if let Some(p) = try_zenity(title, &kind) {
        return Some(p);
    }
    try_kdialog(title, &kind)
}

fn try_kdialog(title: &str, kind: &Pick<'_>) -> Option<PathBuf> {
    let mut cmd = Command::new("kdialog");
    cmd.args(["--title", title]);
    match kind {
        Pick::Folder => {
            cmd.arg("--getexistingdirectory");
        }
        Pick::File { .. } => {
            cmd.arg("--getopenfilename");
        }
        Pick::Save { default_name, .. } => {
            cmd.arg("--getsavefilename").arg(default_name);
        }
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

fn try_zenity(title: &str, kind: &Pick<'_>) -> Option<PathBuf> {
    let mut cmd = Command::new("zenity");
    cmd.args(["--file-selection", "--title", title]);
    match kind {
        Pick::Folder => {
            cmd.arg("--directory");
        }
        Pick::File { .. } => {}
        Pick::Save { default_name, .. } => {
            cmd.args(["--save", "--confirm-overwrite", "--filename", default_name]);
        }
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

fn autostart_path(name: &str) -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("autostart").join(format!("{name}.desktop")))
}

pub fn starts_with_windows() -> bool {
    starts_with_windows_as("rustyfiles")
}

pub fn starts_with_windows_as(name: &str) -> bool {
    autostart_path(name).is_some_and(|p| p.exists())
}

pub fn set_start_with_windows(exe: &Path, on: bool) -> anyhow::Result<()> {
    set_start_with_windows_as("rustyfiles", exe, &["--background"], on)
}

pub fn set_start_with_windows_as(name: &str, exe: &Path, args: &[&str], on: bool) -> anyhow::Result<()> {
    let Some(path) = autostart_path(name) else {
        return Ok(());
    };
    if on {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut exec = exe.display().to_string();
        for a in args {
            exec.push(' ');
            exec.push_str(a);
        }
        let content = format!(
            "[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\nX-GNOME-Autostart-enabled=true\n"
        );
        std::fs::write(&path, content)?;
    } else if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    Ok(())
}
