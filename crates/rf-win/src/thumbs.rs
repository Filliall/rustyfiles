//! Native Rust image/SVG/PSD/design thumbnail decoder & worker pool for Linux.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;

#[derive(Clone)]
pub struct Bgra {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Icon,
    Thumbnail,
    ThumbnailOnly,
}

pub fn has_provider(ext: &str) -> bool {
    let e = ext.to_ascii_lowercase();
    matches!(
        e.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff"
            | "tga" | "qoi" | "svg" | "psd" | "psb" | "pnm" | "ppm" | "pgm" | "pbm"
    ) || crate::design::is_design_ext(&e)
}

pub fn keep_gdiplus_alive() {}

pub fn folder_has_own_icon(_attrs: u32) -> bool {
    false
}

pub fn has_unique_icon(ext: &str) -> bool {
    matches!(ext, "ico" | "svg" | "desktop" | "appimage")
}

pub fn picture_only(path: &Path, size: u32) -> Option<Bgra> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if crate::design::is_design_ext(&ext) {
        if let Some(img) = crate::design::preview(path) {
            return Some(crate::look::decode::bgra_within(img, size));
        }
    }
    if crate::psd_thumb::handles(path) {
        if let Some(bgra) = crate::psd_thumb::thumbnail(path, size) {
            return Some(bgra);
        }
    }
    if has_provider(&ext) {
        if let Ok(dec) = crate::look::decode::decode_direct(path, size) {
            if let Some((frame, _)) = dec.frames.into_iter().next() {
                return Some(frame);
            }
        }
    }
    None
}

pub fn get_image(path: &Path, size: u32, kind: Kind) -> anyhow::Result<Bgra> {
    if matches!(kind, Kind::Thumbnail | Kind::ThumbnailOnly) {
        if let Some(img) = picture_only(path, size) {
            return Ok(img);
        }
    }
    anyhow::bail!("no thumbnail for {}", path.display())
}

pub struct Request {
    pub key: u64,
    pub path: PathBuf,
    pub size: u32,
    pub kind: Kind,
    pub urgent: bool,
    pub fit: Option<u32>,
    queued: std::time::Instant,
}

impl Request {
    pub fn new(key: u64, path: PathBuf, size: u32, kind: Kind) -> Self {
        Self {
            key,
            path,
            size,
            kind,
            urgent: false,
            fit: None,
            queued: std::time::Instant::now(),
        }
    }
}

pub struct Response {
    pub key: u64,
    pub image: Option<Arc<Bgra>>,
    pub dropped: bool,
    pub waited: std::time::Duration,
    pub took: std::time::Duration,
    pub urgent: bool,
}

const URGENT_KEEP: usize = 2;
const LANE_THREADS: usize = 2;

struct Lane {
    queue: Arc<Mutex<Vec<Request>>>,
    wake: Sender<()>,
}

impl Lane {
    fn spawn(on_done: Arc<dyn Fn(Response) + Send + Sync>) -> Self {
        let queue: Arc<Mutex<Vec<Request>>> = Arc::new(Mutex::new(Vec::new()));
        let (wake, rx): (Sender<()>, Receiver<()>) = crossbeam_channel::unbounded();
        for i in 0..LANE_THREADS {
            let (q, rx, on_done) = (queue.clone(), rx.clone(), on_done.clone());
            let _ = std::thread::Builder::new()
                .name(format!("rf-thumb-urgent-{i}"))
                .stack_size(8 * 1024 * 1024)
                .spawn(move || {
                    while rx.recv().is_ok() {
                        loop {
                            let req = q.lock().pop();
                            let Some(req) = req else { break };
                            let started = std::time::Instant::now();
                            let image = get_image(&req.path, req.size, req.kind).ok().map(Arc::new);
                            on_done(Response {
                                key: req.key,
                                image,
                                dropped: false,
                                waited: started - req.queued,
                                took: started.elapsed(),
                                urgent: true,
                            });
                        }
                    }
                });
        }
        Self { queue, wake }
    }
}

pub struct ThumbPool {
    stack: Arc<Mutex<Vec<Request>>>,
    wake: Sender<()>,
    on_done: Arc<dyn Fn(Response) + Send + Sync>,
    lane: std::sync::OnceLock<Lane>,
}

impl ThumbPool {
    pub fn new(workers: usize, on_done: impl Fn(Response) + Send + Sync + 'static) -> Self {
        let stack: Arc<Mutex<Vec<Request>>> = Arc::new(Mutex::new(Vec::new()));
        let (wake, rx): (Sender<()>, Receiver<()>) = crossbeam_channel::unbounded();
        let on_done: Arc<dyn Fn(Response) + Send + Sync> = Arc::new(on_done);
        for i in 0..workers.max(1) {
            let stack = stack.clone();
            let rx = rx.clone();
            let on_done = on_done.clone();
            let _ = std::thread::Builder::new()
                .name(format!("rf-thumb-{i}"))
                .stack_size(8 * 1024 * 1024)
                .spawn(move || {
                    while rx.recv().is_ok() {
                        loop {
                            let req = stack.lock().pop();
                            let Some(req) = req else { break };
                            let started = std::time::Instant::now();
                            let sz = req.fit.unwrap_or(req.size);
                            let image = get_image(&req.path, sz, req.kind).ok().map(Arc::new);
                            on_done(Response {
                                key: req.key,
                                image,
                                dropped: false,
                                waited: started - req.queued,
                                took: started.elapsed(),
                                urgent: false,
                            });
                        }
                    }
                });
        }
        Self {
            stack,
            wake,
            on_done,
            lane: std::sync::OnceLock::new(),
        }
    }

    pub fn request(&self, req: Request) {
        if req.urgent {
            return self.request_urgent(req);
        }
        let mut s = self.stack.lock();
        let dropped: Vec<Request> = if s.len() > 512 { s.drain(0..256).collect() } else { Vec::new() };
        s.push(req);
        drop(s);
        for d in dropped {
            (self.on_done)(Response {
                key: d.key,
                image: None,
                dropped: true,
                waited: d.queued.elapsed(),
                took: std::time::Duration::ZERO,
                urgent: d.urgent,
            });
        }
        let _ = self.wake.send(());
    }

    fn request_urgent(&self, req: Request) {
        let lane = self.lane.get_or_init(|| Lane::spawn(self.on_done.clone()));
        let mut q = lane.queue.lock();
        let over = (q.len() + 1).saturating_sub(URGENT_KEEP);
        let dropped: Vec<Request> = q.drain(0..over).collect();
        q.push(req);
        drop(q);
        for d in dropped {
            (self.on_done)(Response {
                key: d.key,
                image: None,
                dropped: true,
                waited: d.queued.elapsed(),
                took: std::time::Duration::ZERO,
                urgent: true,
            });
        }
        let _ = lane.wake.send(());
    }

    pub fn clear(&self) {
        self.stack.lock().clear();
        if let Some(l) = self.lane.get() {
            l.queue.lock().clear();
        }
    }
}
