//! POSIX file properties: times, permissions, allocated size, default app via xdg-mime.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::Command;

use rf_core::attrs;

pub const ARCHIVE: u32 = 0x20;
pub const NOT_INDEXED: u32 = 0x2000;
pub const COMPRESSED: u32 = 0x800;
pub const ENCRYPTED: u32 = 0x4000;

#[derive(Debug, Clone, Default)]
pub struct Info {
    pub is_dir: bool,
    pub size: u64,
    pub size_on_disk: Option<u64>,
    pub created_ms: i64,
    pub modified_ms: i64,
    pub accessed_ms: i64,
    pub attrs: u32,
    pub opens_with: Option<String>,
}

fn ms(t: std::io::Result<std::time::SystemTime>) -> i64 {
    t.ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn info(path: &Path) -> std::io::Result<Info> {
    let m = std::fs::metadata(path)?;
    let is_dir = m.is_dir();
    let mut a = 0u32;
    if is_dir {
        a |= attrs::DIRECTORY;
    }
    if path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.')) {
        a |= attrs::HIDDEN;
    }
    if m.mode() & 0o222 == 0 {
        a |= attrs::READONLY;
    }
    Ok(Info {
        is_dir,
        size: if is_dir { 0 } else { m.len() },
        size_on_disk: if is_dir { None } else { Some(m.blocks() * 512) },
        created_ms: ms(m.created()),
        modified_ms: ms(m.modified()),
        accessed_ms: ms(m.accessed()),
        attrs: a,
        opens_with: if is_dir { None } else { opens_with(path) },
    })
}

pub fn size_on_disk(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|m| m.blocks() * 512)
}

pub fn opens_with(path: &Path) -> Option<String> {
    let mime_out = Command::new("xdg-mime").args(["query", "filetype"]).arg(path).output().ok()?;
    if !mime_out.status.success() {
        return None;
    }
    let mime = String::from_utf8_lossy(&mime_out.stdout).trim().to_string();
    if mime.is_empty() {
        return None;
    }
    let app_out = Command::new("xdg-mime").args(["query", "default", &mime]).output().ok()?;
    if !app_out.status.success() {
        return None;
    }
    let desktop = String::from_utf8_lossy(&app_out.stdout).trim().to_string();
    (!desktop.is_empty()).then(|| desktop.trim_end_matches(".desktop").to_string())
}

pub fn zone_blocked(_path: &Path) -> bool {
    false
}

pub fn streams(_path: &Path) -> Vec<(String, u64)> {
    Vec::new()
}

pub fn mark_downloaded(_path: &Path, _from: &str) -> std::io::Result<()> {
    Ok(())
}

pub fn unblock(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

pub fn set_flags(path: &Path, readonly: Option<bool>, _hidden: Option<bool>) -> std::io::Result<()> {
    if let Some(ro) = readonly {
        let mut perm = std::fs::metadata(path)?.permissions();
        let mode = perm.mode();
        let new_mode = if ro { mode & !0o222 } else { mode | 0o200 };
        perm.set_mode(new_mode);
        std::fs::set_permissions(path, perm)?;
    }
    Ok(())
}

pub fn set_attrs(path: &Path, set: u32, clear: u32) -> std::io::Result<()> {
    let readonly = if set & attrs::READONLY != 0 {
        Some(true)
    } else if clear & attrs::READONLY != 0 {
        Some(false)
    } else {
        None
    };
    set_flags(path, readonly, None)
}

pub fn set_attrs_tree(dir: &Path, set: u32, clear: u32, cancel: &dyn Fn() -> bool) -> std::io::Result<usize> {
    let mut count = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if cancel() {
            break;
        }
        let _ = set_attrs(&d, set, clear);
        count += 1;
        if let Ok(rd) = std::fs::read_dir(&d) {
            for e in rd.flatten() {
                if cancel() {
                    break;
                }
                let p = e.path();
                if p.is_dir() && !p.is_symlink() {
                    stack.push(p);
                } else {
                    let _ = set_attrs(&p, set, clear);
                    count += 1;
                }
            }
        }
    }
    Ok(count)
}

pub fn set_compressed(_path: &Path, _on: bool) -> std::io::Result<()> {
    Ok(())
}

pub fn set_encrypted(_path: &Path, _on: bool) -> std::io::Result<()> {
    Ok(())
}

pub fn volume_caps(_path: &Path) -> (bool, bool) {
    (false, false)
}

pub fn share_of(_dir: &Path) -> Option<String> {
    None
}
