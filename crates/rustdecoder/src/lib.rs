//! rustdecoder: rustyfiles' own video engine. Containers and bitstreams are parsed here; the
//! compressed pictures go to the graphics card's video engine (D3D11 Video). See
//! `docs/design/rustdecoder.md`.

pub mod annexb;
pub mod audio;
pub mod avi;
pub mod av1;
pub mod dxva_av1;
pub mod bits;
pub mod flac;
pub mod dpb;
pub mod h264;
pub mod h264_dpb;
pub mod hevc;
pub mod container;
pub mod mkv;
pub mod mp4;
pub mod mpeg2;
pub mod ps;
pub mod ts;
pub mod mxf;
pub mod nal;
pub mod dnx;
pub mod dnxtables;
pub mod prores;
#[cfg(windows)]
pub mod dnxdec;
#[cfg(windows)]
pub mod proresdec;
pub mod resample;
pub mod slice;

#[cfg(windows)]
pub mod audio_out;
#[cfg(windows)]
pub mod d3d11;
#[cfg(windows)]
pub mod decoder;
pub mod dxva;
#[cfg(windows)]
pub mod player;
#[cfg(windows)]
pub mod playback;
#[cfg(windows)]
pub mod present;
#[cfg(not(windows))]
pub mod present {
    pub fn rotated_size(w: u32, h: u32, rotation: u16) -> (u32, u32) {
        let r = rotation % 360;
        if r == 90 || r == 270 { (h, w) } else { (w, h) }
    }
}
pub mod dxva_h264;
pub mod dxva_vp9;
pub mod vp9;
#[cfg(windows)]
pub mod av1dec;
#[cfg(windows)]
pub mod vp9dec;
pub mod dxva_mpeg2;
#[cfg(windows)]
pub mod mpeg2dec;
#[cfg(windows)]
pub mod h264dec;
#[cfg(windows)]
pub mod video;
#[cfg(windows)]
pub mod window;
#[cfg(not(windows))]
pub mod window {
    use std::path::Path;
    #[derive(Debug, Clone)]
    pub enum Placement {
        TopLevel { title: String, width: u32, height: u32 },
        Popup { owner: isize, x: i32, y: i32, width: u32, height: u32 },
        Child { parent: isize, x: i32, y: i32, width: u32, height: u32 },
        Existing(isize),
    }
    #[derive(Debug, Clone)]
    pub struct WindowOptions {
        pub background: [f32; 4],
        pub audio: bool,
        pub muted: bool,
        pub volume: f32,
        pub looping: bool,
        pub autoplay: bool,
        pub visible: bool,
        pub ring: usize,
    }
    impl Default for WindowOptions {
        fn default() -> Self {
            Self {
                background: [0.0, 0.0, 0.0, 1.0],
                audio: true,
                muted: false,
                volume: 1.0,
                looping: false,
                autoplay: true,
                visible: true,
                ring: 6,
            }
        }
    }
    #[derive(Debug, Clone, Default)]
    pub struct WindowState {
        pub playing: bool,
        pub ended: bool,
        pub position: f64,
        pub duration: f64,
        pub picture: Option<f64>,
        pub audio_position: Option<f64>,
        pub has_audio: bool,
        pub audio_note: String,
        pub presented: u64,
        pub shown: u64,
        pub dropped: u64,
        pub late: u64,
        pub size: (u32, u32),
        pub video_size: (u32, u32),
        pub codec: &'static str,
        pub volume: f32,
        pub muted: bool,
        pub error: Option<String>,
        pub closed: bool,
    }
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum WindowEvent {
        Click,
        DoubleClick,
        Wheel(i32),
        MouseMove,
        Leave,
        Closed,
    }
    pub struct VideoWindow;
    impl VideoWindow {
        pub fn open(_path: &Path, _place: Placement, _opts: WindowOptions) -> crate::Result<Self> {
            Err(crate::Error::Unsupported("D3D11 video window not available on Linux"))
        }
        pub fn hwnd(&self) -> isize { 0 }
        pub fn play(&self) {}
        pub fn pause(&self) {}
        pub fn toggle(&self) {}
        pub fn seek(&self, _t: f64) {}
        pub fn seek_fraction(&self, _f: f64) {}
        pub fn set_volume(&self, _v: f32) {}
        pub fn set_muted(&self, _m: bool) {}
        pub fn set_looping(&self, _l: bool) {}
        pub fn set_background(&self, _rgba: [f32; 4]) {}
        pub fn redraw(&self) {}
        pub fn state(&self) -> WindowState { WindowState::default() }
        pub fn take_events(&self) -> Vec<WindowEvent> { Vec::new() }
        pub fn set_rect(&self, _x: i32, _y: i32, _w: u32, _h: u32) {}
        pub fn set_visible(&self, _visible: bool) {}
    }
}

#[cfg(windows)]
pub use decoder::{Frame, HevcDecoder, StreamInfo};
#[cfg(windows)]
pub use h264dec::H264Decoder;
#[cfg(windows)]
pub use vp9dec::Vp9Decoder;
#[cfg(windows)]
pub use av1dec::Av1Decoder;
#[cfg(windows)]
pub use video::VideoDecoder;

/// Errors from reading a file.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// The file breaks the format (a box runs past its parent, a table is cut short, …).
    #[error("invalid file: {0}")]
    Invalid(&'static str),
    /// Valid, but something this reader doesn't handle yet.
    #[error("not supported yet: {0}")]
    Unsupported(&'static str),
    /// The graphics driver refused something.
    #[error("GPU: {0}")]
    Gpu(String),
}

pub type Result<T> = std::result::Result<T, Error>;
