//! Portable mode detection (a `portable.txt` or `settings.toml` next to the binary).

use std::path::{Path, PathBuf};

pub fn data_dir_for(exe: &Path, is_file: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    let dir = exe.parent()?;
    if is_file(&dir.join("portable.txt")) {
        return Some(dir.join("data"));
    }
    None
}

pub fn data_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    data_dir_for(&exe, &|p| p.is_file())
}

pub fn launcher() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

pub fn mark_window(_hwnd: isize, _app_id: &str) {}
