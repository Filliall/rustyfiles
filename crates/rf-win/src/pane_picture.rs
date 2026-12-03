//! Fast in-process image decode for the preview pane on Linux.

use std::path::Path;

use crate::thumbs::Bgra;

pub fn handles(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    crate::thumbs::has_provider(&ext)
}

pub fn decode(path: &Path, max_side: u32) -> anyhow::Result<Bgra> {
    let dec = crate::look::decode::decode_full(path, max_side)?;
    dec.frames
        .into_iter()
        .next()
        .map(|(b, _)| b)
        .ok_or_else(|| anyhow::anyhow!("no frame"))
}
