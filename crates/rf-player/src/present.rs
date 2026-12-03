//! Software video presenter for Linux (GPUI draws decoded BGRA frames directly).

use crate::source::Frame;

pub struct Presenter {
    size: (u32, u32),
    last: Option<Frame>,
}

impl Presenter {
    pub fn new(_hwnd: isize) -> anyhow::Result<Presenter> {
        Ok(Presenter { size: (1, 1), last: None })
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        self.size = (w.max(1), h.max(1));
    }

    pub fn present(&mut self, frame: &Frame) {
        self.last = Some(frame.clone());
    }

    pub fn redraw(&mut self) {}
}

pub fn render_offscreen(frame: &Frame, w: u32, h: u32) -> anyhow::Result<Vec<u8>> {
    let mut bgra = crate::convert::to_bgra(frame, w, h);
    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    Ok(bgra)
}
