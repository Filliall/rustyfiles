//! Image rotation using pure Rust `image` crate on Linux.

use std::path::Path;

pub fn can_rotate(p: &Path) -> bool {
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tif" | "tiff")
}

pub fn next_orientation(cur: u16, clockwise: bool) -> u16 {
    match (cur, clockwise) {
        (1, true) => 6,
        (6, true) => 3,
        (3, true) => 8,
        (8, true) => 1,
        (1, false) => 8,
        (8, false) => 3,
        (3, false) => 6,
        (6, false) => 1,
        _ => 1,
    }
}

pub fn rotate(path: &Path, clockwise: bool) -> anyhow::Result<()> {
    let img = image::open(path)?;
    let out = if clockwise { img.rotate90() } else { img.rotate270() };
    out.save(path)?;
    Ok(())
}
