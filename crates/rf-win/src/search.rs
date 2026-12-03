//! Recursive filename search on Linux using rayon parallel directory walking.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use crossbeam_channel::{RecvTimeoutError, Sender, unbounded};
use rf_core::{Entry, EntryKind, attrs};

const BATCH: usize = 200;

#[derive(Debug, Clone)]
pub struct SearchQuery {
    pub root: PathBuf,
    pub pattern: String,
    pub include_hidden: bool,
    pub max_results: usize,
}

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub path: PathBuf,
    pub entry: Entry,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SearchStats {
    pub dirs_scanned: usize,
    pub entries_scanned: usize,
    pub hits: usize,
    pub skipped_dirs: usize,
    pub truncated: bool,
    pub cancelled: bool,
}

#[allow(non_snake_case)]
pub(crate) struct RawFindData {
    pub cFileName: Vec<u16>,
    pub dwFileAttributes: u32,
    pub nFileSizeHigh: u32,
    pub nFileSizeLow: u32,
    pub name: String,
    pub modified_ms: i64,
    pub created_ms: i64,
}

fn time_ms(t: std::io::Result<std::time::SystemTime>) -> i64 {
    t.ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub(crate) fn for_each_raw(dir: &Path, mut f: impl FnMut(&RawFindData)) -> Result<(), u32> {
    let rd = std::fs::read_dir(dir).map_err(|e| e.raw_os_error().unwrap_or(1) as u32)?;
    for item in rd {
        let Ok(de) = item else { continue };
        let name = de.file_name().to_string_lossy().into_owned();
        let Ok(m) = std::fs::symlink_metadata(de.path()) else { continue };
        let is_link = m.file_type().is_symlink();
        let is_dir = !is_link && m.is_dir();
        let size = if is_dir { 0 } else { m.len() };
        let mut a = 0u32;
        if is_dir {
            a |= attrs::DIRECTORY;
        }
        if name.starts_with('.') {
            a |= attrs::HIDDEN;
        }
        if is_link {
            a |= attrs::REPARSE_POINT;
        }
        if m.mode() & 0o222 == 0 {
            a |= attrs::READONLY;
        }
        let mut wide: Vec<u16> = name.encode_utf16().collect();
        wide.push(0);
        wide.push(0);
        wide.push(0);
        let d = RawFindData {
            cFileName: wide,
            dwFileAttributes: a,
            nFileSizeHigh: (size >> 32) as u32,
            nFileSizeLow: size as u32,
            name,
            modified_ms: time_ms(m.modified()),
            created_ms: time_ms(m.created()),
        };
        f(&d);
    }
    Ok(())
}

fn fold(s: &str) -> Vec<char> {
    s.to_lowercase()
        .chars()
        .filter(|&c| c != '\u{307}')
        .map(|c| match c {
            'ı' | 'î' => 'i',
            'ş' => 's',
            'ğ' => 'g',
            'ü' | 'û' => 'u',
            'ö' => 'o',
            'ç' => 'c',
            'â' => 'a',
            c => c,
        })
        .collect()
}

pub(crate) enum Matcher {
    All,
    Substr(Vec<char>),
    Glob(Vec<char>),
    Ext(Box<Matcher>, rf_core::namefilter::NameFilter),
}

impl Matcher {
    pub(crate) fn new(pattern: &str) -> Self {
        if rf_core::namefilter::has_ext_word(pattern) {
            let f = rf_core::namefilter::parse(pattern);
            return Matcher::Ext(Box::new(Matcher::new(&f.name)), f);
        }
        let p = fold(pattern.trim());
        if p.is_empty() {
            Matcher::All
        } else if p.iter().any(|&c| c == '*' || c == '?') {
            Matcher::Glob(p)
        } else {
            Matcher::Substr(p)
        }
    }

    pub(crate) fn is_match(&self, name: &str) -> bool {
        match self {
            Matcher::All => true,
            Matcher::Substr(p) => {
                let n = fold(name);
                n.len() >= p.len() && n.windows(p.len()).any(|w| w == p.as_slice())
            }
            Matcher::Glob(p) => glob_match(p, &fold(name)),
            Matcher::Ext(m, f) => f.ext_ok(name) && m.is_match(name),
        }
    }
}

fn glob_match(p: &[char], n: &[char]) -> bool {
    let (mut pi, mut ni) = (0, 0);
    let (mut star, mut mark) = (usize::MAX, 0);
    while ni < n.len() {
        if pi < p.len() && p[pi] == '*' {
            star = pi;
            mark = ni;
            pi += 1;
        } else if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

struct Shared<'a> {
    matcher: &'a Matcher,
    include_hidden: bool,
    max: usize,
    stop: &'a AtomicBool,
    reserved: &'a AtomicUsize,
    dirs: &'a AtomicUsize,
    entries: &'a AtomicUsize,
    skipped: &'a AtomicUsize,
    tx: &'a Sender<Vec<SearchHit>>,
}

fn walk<'s>(sc: &rayon::Scope<'s>, sh: &'s Shared<'s>, dir: PathBuf) {
    if sh.stop.load(Ordering::Relaxed) {
        return;
    }
    let mut batch: Vec<SearchHit> = Vec::new();
    let mut subdirs: Vec<PathBuf> = Vec::new();
    let mut count = 0usize;
    let r = for_each_raw(&dir, |d| {
        if sh.stop.load(Ordering::Relaxed) {
            return;
        }
        let a = d.dwFileAttributes;
        if a & attrs::HIDDEN != 0 && !sh.include_hidden {
            return;
        }
        count += 1;
        let is_dir = a & attrs::DIRECTORY != 0;
        let size = ((d.nFileSizeHigh as u64) << 32) | d.nFileSizeLow as u64;
        let kind = if is_dir { EntryKind::Dir } else { EntryKind::File };
        let mut entry = Entry::new(&d.name, kind, size, d.modified_ms, d.created_ms, a);
        entry.link = a & attrs::REPARSE_POINT != 0;
        if is_dir && a & attrs::REPARSE_POINT == 0 {
            subdirs.push(dir.join(&d.name));
        }
        if sh.matcher.is_match(&d.name) {
            if sh.reserved.fetch_add(1, Ordering::Relaxed) >= sh.max {
                sh.stop.store(true, Ordering::Relaxed);
                return;
            }
            batch.push(SearchHit { path: dir.join(&d.name), entry });
            if batch.len() >= BATCH {
                let _ = sh.tx.send(std::mem::take(&mut batch));
            }
        }
    });
    sh.dirs.fetch_add(1, Ordering::Relaxed);
    sh.entries.fetch_add(count, Ordering::Relaxed);
    if r.is_err() {
        sh.skipped.fetch_add(1, Ordering::Relaxed);
    }
    if !batch.is_empty() {
        let _ = sh.tx.send(batch);
    }
    for sub in subdirs {
        sc.spawn(move |sc| walk(sc, sh, sub));
    }
}

pub fn search(
    q: &SearchQuery,
    cancelled: &dyn Fn() -> bool,
    on_batch: &mut dyn FnMut(Vec<SearchHit>),
) -> anyhow::Result<SearchStats> {
    anyhow::ensure!(q.root.is_dir(), "Folder not found: {}", q.root.display());
    let matcher = Matcher::new(&q.pattern);
    let max = q.max_results;
    let stop = AtomicBool::new(false);
    let reserved = AtomicUsize::new(0);
    let (dirs, entries, skipped) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
    let (tx, rx) = unbounded::<Vec<SearchHit>>();

    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(4, 8);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(|i| format!("rf-search-{i}"))
        .build()?;

    let mut hits = 0usize;
    let mut was_cancelled = false;
    std::thread::scope(|s| {
        let root = q.root.clone();
        s.spawn(|| {
            let sh = Shared {
                matcher: &matcher,
                include_hidden: q.include_hidden,
                max,
                stop: &stop,
                reserved: &reserved,
                dirs: &dirs,
                entries: &entries,
                skipped: &skipped,
                tx: &tx,
            };
            pool.scope(|sc| walk(sc, &sh, root));
            drop(sh);
            drop(tx);
        });
        loop {
            match rx.recv_timeout(Duration::from_millis(25)) {
                Ok(batch) => {
                    hits += batch.len();
                    on_batch(batch);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if cancelled() {
                was_cancelled = true;
                stop.store(true, Ordering::Relaxed);
                break;
            }
        }
    });

    Ok(SearchStats {
        dirs_scanned: dirs.load(Ordering::Relaxed),
        entries_scanned: entries.load(Ordering::Relaxed),
        hits,
        skipped_dirs: skipped.load(Ordering::Relaxed),
        truncated: reserved.load(Ordering::Relaxed) >= max,
        cancelled: was_cancelled,
    })
}
