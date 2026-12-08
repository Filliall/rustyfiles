//! FreeDesktop.org Trash specification (home ~/.local/share/Trash + per-mountpoint .Trash-$UID).
//!
//! Using per-mountpoint `.Trash-$UID/{files,info}` keeps moving large files (e.g. 3+ GB ISOs on
//! USB drives or secondary disks) instantaneous via same-filesystem `rename(2)` instead of copying
//! gigabytes across USB into `~/.local/share/Trash`.

use std::os::unix::fs::MetadataExt;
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

/// Never silently copy huge files (> 64 MiB) across filesystems during Trash move.
const MAX_CROSS_DEVICE_COPY_BYTES: u64 = 64 * 1024 * 1024;

fn current_uid() -> u32 {
    unsafe { libc::geteuid() }
}

fn trash_root() -> PathBuf {
    if let Some(data) = dirs::data_local_dir() {
        return data.join("Trash");
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join(".local/share/Trash")
}

fn ensure_trash_dirs_at(root: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
    let files = root.join("files");
    let info = root.join("info");
    std::fs::create_dir_all(&files)?;
    std::fs::create_dir_all(&info)?;
    Ok((files, info))
}

fn ensure_trash_dirs() -> std::io::Result<(PathBuf, PathBuf)> {
    ensure_trash_dirs_at(&trash_root())
}

fn unescape_mount(s: &str) -> String {
    s.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

fn mount_point_for(path: &Path) -> Option<PathBuf> {
    let content = std::fs::read_to_string("/proc/mounts").ok()?;
    let mut best: Option<PathBuf> = None;
    let mut best_len = 0usize;
    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let (_dev, Some(raw_mnt)) = (parts.next(), parts.next()) else { continue };
        let mnt_str = unescape_mount(raw_mnt);
        let mnt = Path::new(&mnt_str);
        if path.starts_with(mnt) && mnt_str.len() >= best_len {
            best_len = mnt_str.len();
            best = Some(mnt.to_path_buf());
        }
    }
    best
}

/// Choose the FreeDesktop Trash root on the same filesystem as `src` whenever possible,
/// returning `(trash_root, Option<mount_root_for_relative_path>)`.
fn trash_root_for(src: &Path) -> std::io::Result<(PathBuf, Option<PathBuf>)> {
    let home_trash = trash_root();
    let _ = ensure_trash_dirs_at(&home_trash);

    let src_parent = src.parent().unwrap_or_else(|| Path::new("/"));
    let src_dev = std::fs::metadata(src_parent).map(|m| m.dev()).ok();
    let home_dev = std::fs::metadata(&home_trash).map(|m| m.dev()).ok();

    if src_dev.is_some() && src_dev == home_dev {
        return Ok((home_trash, None));
    }

    // Different filesystem (e.g. USB drive, external SSD, secondary partition):
    // try FreeDesktop per-mountpoint `<mount>/.Trash-$UID` so rename(2) is O(1) instant!
    if let Some(mnt) = mount_point_for(src) {
        if mnt != Path::new("/") {
            let ext_trash = mnt.join(format!(".Trash-{}", current_uid()));
            if ensure_trash_dirs_at(&ext_trash).is_ok() {
                if std::fs::metadata(&ext_trash).ok().map(|m| m.dev()) == src_dev {
                    return Ok((ext_trash, Some(mnt)));
                }
            }
        }
    }

    Ok((home_trash, None))
}

/// All active Trash roots: Home Trash + any mounted volume containing `.Trash-$UID`.
fn all_trash_roots() -> Vec<(PathBuf, Option<PathBuf>)> {
    let mut roots = Vec::new();
    let home = trash_root();
    roots.push((home.clone(), None));
    let uid = current_uid();
    let suffix = format!(".Trash-{uid}");
    if let Ok(content) = std::fs::read_to_string("/proc/mounts") {
        let mut seen = std::collections::HashSet::new();
        seen.insert(home);
        for line in content.lines() {
            let mut parts = line.split_whitespace();
            let (Some(dev), Some(raw_mnt)) = (parts.next(), parts.next()) else { continue };
            if !dev.starts_with("/dev/") {
                continue;
            }
            let mnt = PathBuf::from(unescape_mount(raw_mnt));
            if mnt == Path::new("/") {
                continue;
            }
            let cand = mnt.join(&suffix);
            if cand.join("files").is_dir() && seen.insert(cand.clone()) {
                roots.push((cand, Some(mnt)));
            }
        }
    }
    roots
}

fn info_dir_for_bin_item(bin_item: &Path) -> PathBuf {
    if let Some(files_dir) = bin_item.parent() {
        if files_dir.file_name().and_then(|n| n.to_str()) == Some("files") {
            if let Some(troot) = files_dir.parent() {
                return troot.join("info");
            }
        }
    }
    trash_root().join("info")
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
    if std::fs::symlink_metadata(src).is_err() {
        anyhow::bail!("Arquivo não encontrado (já excluído): {}", src.display());
    }
    let abs = std::fs::canonicalize(src).unwrap_or_else(|_| src.to_path_buf());
    let (troot, mount_base) = trash_root_for(&abs)?;
    let (files_dir, info_dir) = ensure_trash_dirs_at(&troot)?;

    let base_name = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "item".into());
    let mut trash_name = base_name.clone();
    let mut n = 2usize;
    while files_dir.join(&trash_name).exists()
        || info_dir.join(format!("{trash_name}.trashinfo")).exists()
    {
        trash_name = format!("{base_name}.{n}");
        n += 1;
    }
    let dst = files_dir.join(&trash_name);
    let info_path = info_dir.join(format!("{trash_name}.trashinfo"));
    let now = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S");

    // Per FreeDesktop Trash spec, external mount trashinfo stores relative path from mountpoint.
    let stored_path = if let Some(ref mnt) = mount_base {
        abs.strip_prefix(mnt)
            .map(|rel| rel.to_string_lossy().into_owned())
            .unwrap_or_else(|_| abs.to_string_lossy().into_owned())
    } else {
        abs.to_string_lossy().into_owned()
    };

    let info_body = format!(
        "[Trash Info]\nPath={}\nDeletionDate={now}\n",
        url_encode_path(&stored_path)
    );
    std::fs::write(&info_path, info_body)?;

    if let Err(e) = std::fs::rename(src, &dst) {
        if e.raw_os_error() == Some(libc::EXDEV) {
            let sz = item_size(src);
            if sz > MAX_CROSS_DEVICE_COPY_BYTES {
                let _ = std::fs::remove_file(&info_path);
                anyhow::bail!(
                    "Não foi possível mover '{}' para a Lixeira sem copiar entre discos ({} MB). Use Shift+Del (Excluir permanentemente).",
                    base_name,
                    sz / (1024 * 1024)
                );
            }
            if let Err(ce) = copy_recursive(src, &dst) {
                let _ = std::fs::remove_file(&info_path);
                let _ = if dst.is_dir() && !dst.is_symlink() {
                    std::fs::remove_dir_all(&dst)
                } else {
                    std::fs::remove_file(&dst)
                };
                return Err(ce.into());
            }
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

fn parse_trashinfo(path: &Path, mount_base: Option<&Path>) -> (String, i64) {
    let Ok(txt) = std::fs::read_to_string(path) else {
        return (String::new(), 0);
    };
    let mut orig = String::new();
    let mut ms = 0i64;
    for line in txt.lines() {
        if let Some(p) = line.strip_prefix("Path=") {
            let decoded = url_decode_path(p.trim());
            if !decoded.starts_with('/') {
                if let Some(mnt) = mount_base {
                    orig = mnt.join(&decoded).to_string_lossy().into_owned();
                } else {
                    orig = decoded;
                }
            } else {
                orig = decoded;
            }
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
    let _ = ensure_trash_dirs();
    let mut items = Vec::new();
    for (troot, mnt_base) in all_trash_roots() {
        let files_dir = troot.join("files");
        let info_dir = troot.join("info");
        let Ok(rd) = std::fs::read_dir(&files_dir) else { continue };
        for entry in rd.flatten() {
            let path = entry.path();
            let trash_name = entry.file_name().to_string_lossy().into_owned();
            let info_path = info_dir.join(format!("{trash_name}.trashinfo"));
            let (orig_full, deleted_ms) = parse_trashinfo(&info_path, mnt_base.as_deref());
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
    }
    Ok(items)
}

pub fn restore(items: &[RecycleItem]) -> anyhow::Result<()> {
    for item in items {
        let src = Path::new(&item.parsing_path);
        if !src.exists() {
            continue;
        }
        let info_dir = info_dir_for_bin_item(src);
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
        let info_dir = info_dir_for_bin_item(bin_path);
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
    all_trash_roots().iter().any(|(root, _)| path.starts_with(root))
}

pub fn delete_by_keys(keys: &[String]) -> anyhow::Result<()> {
    for k in keys {
        let p = Path::new(k);
        let info_dir = info_dir_for_bin_item(p);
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
    for (troot, _) in all_trash_roots() {
        let files_dir = troot.join("files");
        let info_dir = troot.join("info");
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
    }
    Ok(())
}

pub fn info() -> anyhow::Result<(u64, u64)> {
    let items = list()?;
    let count = items.len() as u64;
    let bytes: u64 = items.iter().map(|i| i.size).sum();
    Ok((count, bytes))
}
