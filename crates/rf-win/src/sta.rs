//! Background worker threads (replaces Windows STA shell thread on Linux).

use std::sync::OnceLock;
use crossbeam_channel::{Sender, unbounded};

type Job = Box<dyn FnOnce(isize) + Send>;

static SHELL_TX: OnceLock<Sender<Job>> = OnceLock::new();
static DRAG_TX: OnceLock<Sender<Job>> = OnceLock::new();
static PREVIEW_TX: OnceLock<Sender<Job>> = OnceLock::new();

thread_local! {
    static ON_SHELL_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn start(name: &str, shell_thread: bool) -> Sender<Job> {
    let (tx, rx) = unbounded::<Job>();
    let _ = std::thread::Builder::new().name(name.into()).spawn(move || {
        ON_SHELL_THREAD.with(|c| c.set(shell_thread));
        while let Ok(job) = rx.recv() {
            job(0);
        }
    });
    tx
}

fn shell_tx() -> &'static Sender<Job> {
    SHELL_TX.get_or_init(|| start("rf-worker", true))
}

pub fn run(f: impl FnOnce(isize) + Send + 'static) {
    let _ = shell_tx().send(Box::new(f));
}

pub fn run_drag(f: impl FnOnce(isize) + Send + 'static) {
    let tx = DRAG_TX.get_or_init(|| start("rf-drag", false));
    let _ = tx.send(Box::new(f));
}

pub fn run_preview(f: impl FnOnce(isize) + Send + 'static) {
    let tx = PREVIEW_TX.get_or_init(|| start("rf-preview", false));
    let _ = tx.send(Box::new(f));
}

pub fn call<R: Send + 'static>(limit: std::time::Duration, f: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    if ON_SHELL_THREAD.with(|c| c.get()) {
        return Some(f());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    run(move |_| {
        let _ = tx.send(f());
    });
    rx.recv_timeout(limit).ok()
}
