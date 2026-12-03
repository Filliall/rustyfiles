//! FreeDesktop.org Trash specification (~/.local/share/Trash/files & info/*.trashinfo).

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecycleItem {
    pub name: String,
    pub original_location: String,
    pub deleted_ms: i64,
    pub size: u64,
    pub parsing_path: String,
    pub is_dir: bool,
}

#[derive(Debug, Default)]
pub struct Restored {
    pub done: usize,
    pub gone: usize,
    pub taken: Vec<(PathBuf, PathBuf)>,
}

fn trash_root() -> PathBuf {
    if let Some(data) = dirs::data_local_dir() {
        return data.join("Trash");
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join(".local/share/Trash")
}

fn ensure_trash_dirs() -> std::io::Result<(PathBuf, PathBuf)> {
    let root = trash_root();
    let files = root.join("files");
    let info = root.join("info");
    std::fs::create_dir_all(&files)?;
    std::fs::create_dir_all(&info)?;
    Ok((files, info))
}

fn url_encode_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~');
        if safe {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn url_decode_path(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(hex) = std::str::from_utf8(&b[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn trash_one(src: &Path) -> anyhow::Result<PathBuf> {
    let (files_dir, info_dir) = ensure_trash_dirs()?;
    let abs = std::fs::canonicalize(src).unwrap_or_else(|_| src.to_path_buf());
    let base_name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "item".into());
    let mut trash_name = base_name.clone();
    let mut n = 2usize;
    while files_dir.join(&trash_name).exists() || info_dir.join(format!("{trash_name}.trashinfo")).exists() {
        trash_name = format!("{base_name}.{n}");
        n += 1;
    }
    let dst = files_dir.join(&trash_name);
    let info_path = info_dir.join(format!("{trash_name}.trashinfo"));
    let now = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S");
    let info_body = format!(
        "[Trash Info]\nPath={}\nDeletionDate={now}\n",
        url_encode_path(&abs.to_string_lossy())
    );
    std::fs::write(&info_path, info_body)?;
    if let Err(e) = std::fs::rename(src, &dst) {
        // Cross-device fallback: copy + remove
        if e.raw_os_error() == Some(libc::EXDEV) {
            copy_recursive(src, &dst)?;
            if src.is_dir() && !src.is_symlink() {
                std::fs::remove_dir_all(src)?;
            } else {
                std::fs::remove_file(src)?;
            }
        } else {
            let _ = std::fs::remove_file(&info_path);
            return Err(e.into());
        }
    }
    Ok(dst)
}

fn copy_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(src)?;
        std::os::unix::fs::symlink(target, dst)?;
    } else if meta.is_dir() {
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
    } else {
        std::fs::copy(src, dst)?;
    }
    Ok(())
}

fn parse_trashinfo(path: &Path) -> (String, i64) {
    let Ok(txt) = std::fs::read_to_string(path) else {
        return (String::new(), 0);
    };
    let mut orig = String::new();
    let mut ms = 0i64;
    for line in txt.lines() {
        if let Some(p) = line.strip_prefix("Path=") {
            orig = url_decode_path(p.trim());
        } else if let Some(d) = line.strip_prefix("DeletionDate=") {
            if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(d.trim(), "%Y-%m-%dT%H:%M:%S") {
                ms = dt.and_utc().timestamp_millis();
            }
        }
    }
    (orig, ms)
}

fn item_size(p: &Path) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
    if !m.is_dir() || m.file_type().is_symlink() {
        return m.len();
    }
    let mut sum = 0u64;
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            if let Ok(em) = e.metadata() {
                if em.is_dir() && !em.file_type().is_symlink() {
                    stack.push(e.path());
                } else {
                    sum += em.len();
                }
            }
        }
    }
    sum
}

pub fn attribute_survey() -> anyhow::Result<(usize, usize, usize, usize, usize)> {
    Ok((0, 0, 0, 0, 0))
}

pub fn list_keys_only() -> anyhow::Result<Vec<String>> {
    Ok(list()?.into_iter().map(|i| i.parsing_path).collect())
}

pub fn list() -> anyhow::Result<Vec<RecycleItem>> {
    let (files_dir, info_dir) = ensure_trash_dirs()?;
    let mut items = Vec::new();
    let Ok(rd) = std::fs::read_dir(&files_dir) else { return Ok(items) };
    for entry in rd.flatten() {
        let path = entry.path();
        let trash_name = entry.file_name().to_string_lossy().into_owned();
        let info_path = info_dir.join(format!("{trash_name}.trashinfo"));
        let (orig_full, deleted_ms) = parse_trashinfo(&info_path);
        let orig_path = Path::new(&orig_full);
        let name = orig_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| trash_name.clone());
        let original_location = orig_path
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let meta = std::fs::symlink_metadata(&path).ok();
        let is_dir = meta.as_ref().is_some_and(|m| m.is_dir() && !m.file_type().is_symlink());
        let size = item_size(&path);
        items.push(RecycleItem {
            name,
            original_location,
            deleted_ms,
            size,
            parsing_path: path.to_string_lossy().into_owned(),
            is_dir,
        });
    }
    Ok(items)
}

pub fn restore(items: &[RecycleItem]) -> anyhow::Result<()> {
    let (_, info_dir) = ensure_trash_dirs()?;
    for item in items {
        let src = Path::new(&item.parsing_path);
        if !src.exists() {
            continue;
        }
        let dst = if !item.original_location.is_empty() {
            PathBuf::from(&item.original_location).join(&item.name)
        } else {
            dirs::home_dir().unwrap_or_else(|| PathBuf::from("/tmp")).join(&item.name)
        };
        if let Some(parent) = dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let final_dst = if dst.exists() {
            let stem = dst.file_stem().and_then(|s| s.to_str()).unwrap_or(&item.name);
            let ext = dst.extension().and_then(|e| e.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
            crate::fileops::unique_name(dst.parent().unwrap_or(Path::new("/")), stem, &ext)
        } else {
            dst
        };
        if std::fs::rename(src, &final_dst).is_err() {
            copy_recursive(src, &final_dst)?;
            if src.is_dir() && !src.is_symlink() {
                let _ = std::fs::remove_dir_all(src);
            } else {
                let _ = std::fs::remove_file(src);
            }
        }
        if let Some(tn) = src.file_name().and_then(|n| n.to_str()) {
            let _ = std::fs::remove_file(info_dir.join(format!("{tn}.trashinfo")));
        }
    }
    Ok(())
}

pub fn restore_moved(pairs: &[(PathBuf, PathBuf)], cancel: &dyn Fn() -> bool) -> Restored {
    let mut out = Restored::default();
    let (_, info_dir) = match ensure_trash_dirs() {
        Ok(v) => v,
        Err(_) => return out,
    };
    for (orig, bin_path) in pairs {
        if cancel() {
            break;
        }
        if std::fs::symlink_metadata(bin_path).is_err() {
            out.gone += 1;
            continue;
        }
        if std::fs::symlink_metadata(orig).is_ok() {
            out.taken.push((orig.clone(), bin_path.clone()));
            continue;
        }
        if let Some(parent) = orig.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::rename(bin_path, orig) {
            Ok(()) => {
                if let Some(tn) = bin_path.file_name().and_then(|n| n.to_str()) {
                    let _ = std::fs::remove_file(info_dir.join(format!("{tn}.trashinfo")));
                }
                out.done += 1;
            }
            Err(_) => out.taken.push((orig.clone(), bin_path.clone())),
        }
    }
    out
}

pub fn cut(items: &[RecycleItem]) -> anyhow::Result<()> {
    let paths: Vec<PathBuf> = items.iter().map(|i| PathBuf::from(&i.parsing_path)).collect();
    crate::clipboard::set_files(0, &paths, crate::fileops::Transfer::Move)
}

pub fn in_bin(path: &Path) -> bool {
    path.starts_with(trash_root())
}

pub fn delete_by_keys(keys: &[String]) -> anyhow::Result<()> {
    let (_, info_dir) = ensure_trash_dirs()?;
    for k in keys {
        let p = Path::new(k);
        if let Ok(m) = std::fs::symlink_metadata(p) {
            if m.is_dir() && !m.file_type().is_symlink() {
                let _ = std::fs::remove_dir_all(p);
            } else {
                let _ = std::fs::remove_file(p);
            }
        }
        if let Some(tn) = p.file_name().and_then(|n| n.to_str()) {
            let _ = std::fs::remove_file(info_dir.join(format!("{tn}.trashinfo")));
        }
    }
    Ok(())
}

pub struct ShellBin;

impl rf_core::recycle_bin::BinBackend for ShellBin {
    fn list_keys(&self) -> anyhow::Result<Vec<String>> {
        list_keys_only()
    }
    fn delete_keys(&self, keys: &[String]) -> anyhow::Result<()> {
        delete_by_keys(keys)
    }
}

pub fn empty(_confirm: bool) -> anyhow::Result<()> {
    let (files_dir, info_dir) = ensure_trash_dirs()?;
    if let Ok(rd) = std::fs::read_dir(&files_dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && !p.is_symlink() {
                let _ = std::fs::remove_dir_all(&p);
            } else {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    if let Ok(rd) = std::fs::read_dir(&info_dir) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    Ok(())
}

pub fn info() -> anyhow::Result<(u64, u64)> {
    let items = list()?;
    let count = items.len() as u64;
    let bytes: u64 = items.iter().map(|i| i.size).sum();
    Ok((count, bytes))
}
