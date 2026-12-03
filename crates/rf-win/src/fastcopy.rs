//! Native Linux fast copy / move engine with progress, pause, cancel, speed limit, and conflict resolution.

use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use crate::drives::DiskKind;
use crate::fileops::{Tracker, Transfer};

pub static DROP_WSL_ZONE: AtomicBool = AtomicBool::new(false);
pub const NOT_VERIFIED: &str = "Unverified files";
pub const VERIFYING: &str = "Verifying…";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum Verify {
    #[default]
    Off,
    Quick,
    Full,
}

#[derive(Clone, Debug)]
pub struct Conflict {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub src_dir: bool,
    pub dst_dir: bool,
    pub src_size: u64,
    pub dst_size: u64,
    pub src_time: Option<SystemTime>,
    pub dst_time: Option<SystemTime>,
}

impl Conflict {
    pub fn mismatched(&self) -> bool {
        self.src_dir != self.dst_dir
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Resolve {
    Replace,
    Skip,
    KeepBoth,
}

pub struct Outcome {
    pub copied: usize,
    pub fallback: Vec<PathBuf>,
    pub cancelled: bool,
}

#[derive(Clone, Debug)]
pub struct Interrupted {
    pub journal: PathBuf,
    pub kind: Transfer,
    pub verify: Verify,
    pub sources: Vec<PathBuf>,
    pub dest: PathBuf,
    pub files: usize,
    pub done: usize,
}

pub fn on_wsl(_p: &Path) -> bool {
    false
}

pub fn set_journal_dir(_dir: PathBuf) {}

pub fn interrupted() -> Vec<Interrupted> {
    Vec::new()
}

pub fn discard(_journal: &Path) {}

pub fn resume(_journal: &Path, _tracker: Arc<Tracker>) -> anyhow::Result<bool> {
    Ok(true)
}

pub fn set_disk_overrides(_list: Vec<(String, DiskKind)>) {}

pub fn kind_for(p: &Path) -> DiskKind {
    crate::drives::disk_kind(p)
}

pub fn threads_for_kind(kind: DiskKind, cores: usize) -> usize {
    match kind {
        DiskKind::Hdd | DiskKind::UsbStick => 1,
        DiskKind::Network => 2,
        DiskKind::SataSsd | DiskKind::DramlessSsd => cores.clamp(2, 4),
        DiskKind::NvmeSsd | DiskKind::Unknown => cores.clamp(2, 8),
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) else {
        return false;
    };
    ma.dev() == mb.dev() && ma.ino() == mb.ino()
}

fn measure_tree(sources: &[PathBuf]) -> u64 {
    let mut total = 0u64;
    for s in sources {
        let Ok(m) = std::fs::symlink_metadata(s) else { continue };
        if m.file_type().is_symlink() || !m.is_dir() {
            total += m.len();
        } else {
            let mut stack = vec![s.clone()];
            while let Some(d) = stack.pop() {
                let Ok(rd) = std::fs::read_dir(&d) else { continue };
                for e in rd.flatten() {
                    if let Ok(em) = e.metadata() {
                        if em.is_dir() && !em.file_type().is_symlink() {
                            stack.push(e.path());
                        } else {
                            total += em.len();
                        }
                    }
                }
            }
        }
    }
    total
}

fn copy_file_tracked(src: &Path, dst: &Path, tracker: &Tracker, done_bytes: &AtomicU64, total_bytes: u64) -> anyhow::Result<bool> {
    let mut r = std::fs::File::open(src)?;
    let meta = r.metadata()?;
    let tmp = dst.with_extension("rf_part");
    let target = if dst.exists() { tmp.as_path() } else { dst };
    let mut w = std::fs::File::create(target)?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut window_start = Instant::now();
    let mut window_bytes = 0u64;

    loop {
        while tracker.paused.load(Ordering::Relaxed) && !tracker.cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        if tracker.cancel.load(Ordering::Relaxed) {
            drop(w);
            if target == tmp {
                let _ = std::fs::remove_file(&tmp);
            }
            return Ok(false);
        }
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        w.write_all(&buf[..n])?;
        let d = done_bytes.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
        tracker.bytes.set(d, total_bytes);
        let pct_total = 1000u32;
        let pct_done = if total_bytes > 0 { ((d.min(total_bytes) * 1000) / total_bytes) as u32 } else { 1000 };
        (tracker.on_progress)(pct_total, pct_done, src.file_name().map(|x| x.to_string_lossy().into_owned()));

        let limit = tracker.limit.load(Ordering::Relaxed);
        if limit > 0 {
            window_bytes += n as u64;
            let expected = Duration::from_secs_f64(window_bytes as f64 / limit as f64);
            let elapsed = window_start.elapsed();
            if expected > elapsed {
                std::thread::sleep(expected - elapsed);
            }
            if window_start.elapsed() >= Duration::from_secs(1) {
                window_start = Instant::now();
                window_bytes = 0;
            }
        }
    }
    w.flush()?;
    let _ = w.set_permissions(meta.permissions());
    drop(w);
    if target == tmp {
        std::fs::rename(&tmp, dst)?;
    }
    Ok(true)
}

fn copy_entry(src: &Path, dst: &Path, tracker: &Tracker, done: &AtomicU64, total: u64) -> anyhow::Result<bool> {
    let m = std::fs::symlink_metadata(src)?;
    if m.file_type().is_symlink() {
        let target = std::fs::read_link(src)?;
        if dst.exists() || std::fs::symlink_metadata(dst).is_ok() {
            let _ = std::fs::remove_file(dst);
        }
        std::os::unix::fs::symlink(target, dst)?;
        return Ok(true);
    }
    if m.is_dir() {
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            if !copy_entry(&entry.path(), &dst.join(entry.file_name()), tracker, done, total)? {
                return Ok(false);
            }
        }
        let _ = std::fs::set_permissions(dst, m.permissions());
        return Ok(true);
    }
    copy_file_tracked(src, dst, tracker, done, total)
}

pub fn copy(sources: &[PathBuf], dest_dir: &Path, tracker: &Tracker, _threads: usize) -> Outcome {
    let total = measure_tree(sources);
    tracker.bytes.set(0, total);
    let done = AtomicU64::new(0);
    let mut copied = 0usize;
    let mut fallback = Vec::new();
    for s in sources {
        if tracker.cancel.load(Ordering::Relaxed) {
            return Outcome { copied, fallback, cancelled: true };
        }
        let Some(name) = s.file_name() else { continue };
        let mut dst = dest_dir.join(name);
        if same_file(s, &dst) {
            let stem = s.file_stem().and_then(|x| x.to_str()).unwrap_or("copy");
            let ext = s.extension().and_then(|x| x.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
            dst = crate::fileops::unique_name(dest_dir, &format!("{stem} - copy"), &ext);
        }
        match copy_entry(s, &dst, tracker, &done, total) {
            Ok(true) => {
                copied += 1;
                tracker.results.lock().unwrap().push((s.clone(), dst));
            }
            Ok(false) => return Outcome { copied, fallback, cancelled: true },
            Err(_) => fallback.push(s.clone()),
        }
    }
    Outcome { copied, fallback, cancelled: false }
}

pub fn transfer(kind: Transfer, sources: &[PathBuf], dest_dir: &Path, tracker: Arc<Tracker>) -> anyhow::Result<bool> {
    std::fs::create_dir_all(dest_dir)?;
    let total = measure_tree(sources);
    tracker.bytes.set(0, total);
    let done = AtomicU64::new(0);

    // Collect top-level conflicts when moving/copying into another folder
    let mut targets: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut conflicts: Vec<(usize, Conflict)> = Vec::new();

    for s in sources {
        let Some(name) = s.file_name() else { continue };
        let mut dst = dest_dir.join(name);
        if same_file(s, &dst) {
            if kind == Transfer::Move {
                continue;
            }
            let stem = s.file_stem().and_then(|x| x.to_str()).unwrap_or("copy");
            let ext = s.extension().and_then(|x| x.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
            dst = crate::fileops::unique_name(dest_dir, &format!("{stem} - copy"), &ext);
        } else if let Ok(dm) = std::fs::symlink_metadata(&dst) {
            if let Ok(sm) = std::fs::symlink_metadata(s) {
                conflicts.push((
                    targets.len(),
                    Conflict {
                        src: s.clone(),
                        dst: dst.clone(),
                        src_dir: sm.is_dir(),
                        dst_dir: dm.is_dir(),
                        src_size: sm.len(),
                        dst_size: dm.len(),
                        src_time: sm.modified().ok(),
                        dst_time: dm.modified().ok(),
                    },
                ));
            }
        }
        targets.push((s.clone(), dst));
    }

    let mut resolutions: Vec<Option<Resolve>> = vec![None; targets.len()];
    if !conflicts.is_empty() {
        let c_list: Vec<Conflict> = conflicts.iter().map(|(_, c)| c.clone()).collect();
        let answers = if let Some(ask) = &tracker.ask {
            match ask(&c_list) {
                Some(ans) => ans,
                None => return Ok(false),
            }
        } else {
            vec![Resolve::KeepBoth; c_list.len()]
        };
        for ((idx, _), ans) in conflicts.into_iter().zip(answers) {
            resolutions[idx] = Some(ans);
        }
    }

    for (i, (src, mut dst)) in targets.into_iter().enumerate() {
        if tracker.cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        match resolutions[i] {
            Some(Resolve::Skip) => continue,
            Some(Resolve::KeepBoth) => {
                let stem = dst.file_stem().and_then(|x| x.to_str()).unwrap_or("item").to_string();
                let ext = dst.extension().and_then(|x| x.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
                dst = crate::fileops::unique_name(dest_dir, &stem, &ext);
            }
            Some(Resolve::Replace) | None => {}
        }

        if kind == Transfer::Move {
            // Fast path: rename on same filesystem
            if std::fs::rename(&src, &dst).is_ok() {
                tracker.results.lock().unwrap().push((src, dst));
                continue;
            }
        }

        if !copy_entry(&src, &dst, &tracker, &done, total)? {
            return Ok(false);
        }
        if kind == Transfer::Move {
            let m = std::fs::symlink_metadata(&src)?;
            if m.is_dir() && !m.file_type().is_symlink() {
                std::fs::remove_dir_all(&src)?;
            } else {
                std::fs::remove_file(&src)?;
            }
        }
        tracker.results.lock().unwrap().push((src, dst));
    }

    (tracker.on_progress)(1000, 1000, None);
    Ok(true)
}
