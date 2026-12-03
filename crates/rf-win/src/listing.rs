//! Fast POSIX directory listing streaming entries in batches to the UI.

use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::UNIX_EPOCH;

use rf_core::{Entry, EntryKind, attrs};

#[derive(Debug, thiserror::Error)]
pub enum ListError {
    #[error("Folder not found")]
    NotFound,
    #[error("Access denied")]
    AccessDenied,
    #[error("Invalid folder name")]
    InvalidName,
    #[error("Drive not ready")]
    NotReady,
    #[error("Network path not found")]
    NetworkPath,
    #[error("Server not responding")]
    ServerSilent,
    #[error("Listing error (code {0})")]
    Os(u32),
    #[error("Cancelled")]
    Cancelled,
}

fn map_io_err(e: std::io::Error) -> ListError {
    match e.kind() {
        std::io::ErrorKind::NotFound => ListError::NotFound,
        std::io::ErrorKind::PermissionDenied => ListError::AccessDenied,
        std::io::ErrorKind::InvalidInput => ListError::InvalidName,
        _ => ListError::Os(e.raw_os_error().unwrap_or(0) as u32),
    }
}

fn time_ms(t: std::io::Result<std::time::SystemTime>) -> i64 {
    t.ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn build_entry(path: &Path, name: &str, lmeta: &std::fs::Metadata) -> Entry {
    let is_link = lmeta.file_type().is_symlink();
    let target_meta = if is_link { std::fs::metadata(path).ok() } else { None };
    let eff = target_meta.as_ref().unwrap_or(lmeta);
    let is_dir = eff.is_dir();
    let kind = if is_dir { EntryKind::Dir } else { EntryKind::File };
    let size = if is_dir { 0 } else { eff.len() };
    let modified_ms = time_ms(eff.modified());
    let created_ms = time_ms(eff.created());
    let mut a = 0u32;
    if is_dir {
        a |= attrs::DIRECTORY;
    }
    if name.starts_with('.') {
        a |= attrs::HIDDEN;
    }
    if eff.mode() & 0o222 == 0 {
        a |= attrs::READONLY;
    }
    if is_link {
        a |= attrs::REPARSE_POINT;
    }
    let mut e = Entry::new(name, kind, size, modified_ms, created_ms, a);
    e.link = is_link;
    e
}

pub fn list_dir(
    dir: &Path,
    batch_size: usize,
    cancelled: &dyn Fn() -> bool,
    on_batch: &mut dyn FnMut(Vec<Entry>),
) -> Result<usize, ListError> {
    let rd = std::fs::read_dir(dir).map_err(map_io_err)?;
    let mut total = 0usize;
    let cap = batch_size.clamp(64, 4096);
    let mut batch = Vec::with_capacity(cap);

    for item in rd {
        let Ok(de) = item else { continue };
        let name_os = de.file_name();
        let name = name_os.to_string_lossy();
        if name == "." || name == ".." {
            continue;
        }
        let path = de.path();
        let Ok(lmeta) = std::fs::symlink_metadata(&path) else { continue };
        batch.push(build_entry(&path, &name, &lmeta));
        if batch.len() >= batch_size {
            total += batch.len();
            on_batch(std::mem::replace(&mut batch, Vec::with_capacity(cap)));
            if cancelled() {
                return Err(ListError::Cancelled);
            }
        }
    }
    if !batch.is_empty() {
        total += batch.len();
        on_batch(batch);
    }
    Ok(total)
}

pub fn stat_entry(dir: &Path, name: &str) -> Result<Option<Entry>, ListError> {
    let path = dir.join(name);
    match std::fs::symlink_metadata(&path) {
        Ok(lmeta) => Ok(Some(build_entry(&path, name, &lmeta))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(map_io_err(e)),
    }
}
