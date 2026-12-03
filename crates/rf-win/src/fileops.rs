//! Native Linux file operations: copy, move, rename, delete, and FreeDesktop Trash.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    Copy,
    Move,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    Delete,
    Move,
}

#[derive(Debug)]
pub struct InUse;

impl std::fmt::Display for InUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the item is open in another program")
    }
}
impl std::error::Error for InUse {}

#[derive(Default)]
pub struct ByteProgress {
    done: AtomicU64,
    total: AtomicU64,
}

impl ByteProgress {
    pub fn set(&self, done: u64, total: u64) {
        self.total.store(total, Ordering::Relaxed);
        self.done.store(done.min(total), Ordering::Relaxed);
    }

    pub fn get(&self) -> (u64, u64) {
        let done = self.done.load(Ordering::Relaxed);
        let total = self.total.load(Ordering::Relaxed);
        (done.min(total), total)
    }
}

pub struct Tracker {
    pub bytes: Arc<ByteProgress>,
    pub on_progress: Box<dyn Fn(u32, u32, Option<String>) + Send + Sync>,
    pub cancel: Arc<AtomicBool>,
    pub results: std::sync::Mutex<Vec<(PathBuf, PathBuf)>>,
    pub paused: Arc<AtomicBool>,
    pub limit: AtomicU64,
    pub verify: AtomicU8,
    #[allow(clippy::type_complexity)]
    pub ask: Option<Box<dyn Fn(&[crate::fastcopy::Conflict]) -> Option<Vec<crate::fastcopy::Resolve>> + Send + Sync>>,
    pub failures: std::sync::Mutex<Vec<(i32, Option<PathBuf>)>>,
    #[allow(clippy::type_complexity)]
    pub in_use: Option<Box<dyn Fn(&[PathBuf], Held) -> bool + Send + Sync>>,
}

impl Tracker {
    pub fn set_verify(&self, v: crate::fastcopy::Verify) {
        self.verify.store(v as u8, Ordering::Relaxed);
    }

    pub fn verify_mode(&self) -> crate::fastcopy::Verify {
        match self.verify.load(Ordering::Relaxed) {
            1 => crate::fastcopy::Verify::Quick,
            2 => crate::fastcopy::Verify::Full,
            _ => crate::fastcopy::Verify::Off,
        }
    }

    pub fn new(on_progress: Box<dyn Fn(u32, u32, Option<String>) + Send + Sync>, cancel: Arc<AtomicBool>) -> Self {
        Self {
            bytes: Default::default(),
            on_progress,
            cancel,
            results: Default::default(),
            paused: Default::default(),
            limit: Default::default(),
            verify: Default::default(),
            ask: None,
            failures: Default::default(),
            in_use: None,
        }
    }
}

fn quiet_tracker() -> Arc<Tracker> {
    Arc::new(Tracker::new(Box::new(|_, _, _| {}), Arc::new(AtomicBool::new(false))))
}

pub fn set_dialog_owner(_hwnd: isize) {}

pub fn shell_copy(sources: &[PathBuf], dest_dir: &Path, _flags: u32) -> anyhow::Result<()> {
    let _ = crate::fastcopy::transfer(Transfer::Copy, sources, dest_dir, quiet_tracker())?;
    Ok(())
}

pub fn transfer(kind: Transfer, sources: &[PathBuf], dest_dir: &Path) -> anyhow::Result<bool> {
    transfer_tracked(kind, sources, dest_dir, quiet_tracker())
}

pub fn transfer_tracked(kind: Transfer, sources: &[PathBuf], dest_dir: &Path, tracker: Arc<Tracker>) -> anyhow::Result<bool> {
    crate::fastcopy::transfer(kind, sources, dest_dir, tracker)
}

pub fn delete(paths: &[PathBuf], permanent: bool) -> anyhow::Result<bool> {
    delete_tracked(paths, permanent, quiet_tracker())
}

pub fn delete_tracked(paths: &[PathBuf], permanent: bool, tracker: Arc<Tracker>) -> anyhow::Result<bool> {
    if permanent {
        let threads = crate::fastdelete::threads_for(paths);
        return crate::fastdelete::delete_permanent(paths, tracker, threads);
    }
    let total = paths.len().max(1) as u32;
    for (i, p) in paths.iter().enumerate() {
        while tracker.paused.load(Ordering::Relaxed) && !tracker.cancel.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if tracker.cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
        (tracker.on_progress)(total, i as u32, name);
        let trashed = crate::recycle::trash_one(p)?;
        tracker.results.lock().unwrap().push((p.clone(), trashed));
    }
    (tracker.on_progress)(total, total, None);
    Ok(true)
}

pub fn rename(path: &Path, new_name: &str) -> anyhow::Result<bool> {
    let to = path.with_file_name(new_name);
    rename_no_replace(path, &to)?;
    Ok(true)
}

pub fn rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    if from == to {
        return Ok(());
    }
    if std::fs::symlink_metadata(to).is_ok() {
        return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "target already exists"));
    }
    std::fs::rename(from, to)
}

pub fn unique_name(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}{ext}"));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|i| dir.join(format!("{stem} ({i}){ext}")))
        .find(|p| !p.exists())
        .unwrap()
}

pub fn new_folder(dir: &Path, name: &str) -> anyhow::Result<PathBuf> {
    let p = unique_name(dir, name, "");
    std::fs::create_dir(&p)?;
    Ok(p)
}

pub fn new_text_file(dir: &Path, name: &str) -> anyhow::Result<PathBuf> {
    let p = unique_name(dir, name, ".txt");
    std::fs::OpenOptions::new().write(true).create_new(true).open(&p)?;
    Ok(p)
}
