//! Fast trash helper delegating to FreeDesktop Trash on Linux.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::fileops::Tracker;

pub fn recycle(paths: &[PathBuf], tracker: &Arc<Tracker>) -> Vec<PathBuf> {
    let mut left = Vec::new();
    let total = paths.len().max(1) as u32;
    for (i, p) in paths.iter().enumerate() {
        if tracker.cancel.load(Ordering::Relaxed) {
            left.extend_from_slice(&paths[i..]);
            break;
        }
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
        (tracker.on_progress)(total, i as u32, name);
        match crate::recycle::trash_one(p) {
            Ok(dst) => tracker.results.lock().unwrap().push((p.clone(), dst)),
            Err(_) => left.push(p.clone()),
        }
    }
    (tracker.on_progress)(total, total, None);
    left
}
