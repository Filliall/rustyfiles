//! Preview / details pane: large thumbnail, text/code preview and file properties for the
//! focused item. Content is read on background threads; nothing here blocks the UI.

use crate::t;
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::*;
use gpui_kit::prelude::FluentBuilder as _;
use rf_core::{Entry, format};

use crate::icons::{self, Category};
use crate::image_cache::ImageCache;
use crate::theme::{self, Palette};

// the same pane laid out for a wide and low box (setting preview_position = bottom)
#[path = "preview_wide.rs"]
mod wide;

const TEXT_LIMIT: usize = 48 * 1024;
const PREVIEW_PX: u32 = 384;

/// The picture size the pane asks for, for a pane `device_px` wide: the next of a few steps up (so a resize by a few pixels asks for
/// no new picture), never under [`PREVIEW_PX`] and never over 2048.
fn pane_picture_px(device_px: f32) -> u32 {
    const STEPS: [u32; 5] = [PREVIEW_PX, 640, 960, 1440, 2048];
    STEPS.into_iter().find(|&s| s as f32 >= device_px).unwrap_or(2048)
}

#[cfg(test)]
mod pane_picture_tests {
    use super::{PREVIEW_PX, pane_picture_px};

    #[test]
    fn the_picture_is_as_wide_as_the_pane_in_steps() {
        assert_eq!(pane_picture_px(300.), PREVIEW_PX);
        assert_eq!(pane_picture_px(384.), PREVIEW_PX);
        assert_eq!(pane_picture_px(400. * 1.5), 640, "a 400 px pane at 150 %");
        assert_eq!(pane_picture_px(700.), 960);
        assert_eq!(pane_picture_px(5000.), 2048);
    }
}

/// Shared folder-size cache (Size column, preview pane, Properties window).
pub fn size_cache() -> &'static rf_win::foldersize::FolderSizeCache {
    rf_win::foldersize::shared_cache()
}

pub struct Preview {
    target: Option<(PathBuf, Entry)>,
    text: Option<(PathBuf, SharedString)>,
    pdf_preview: Option<(PathBuf, std::sync::Arc<RenderImage>, u32)>,
    _pdf_task: Option<Task<()>>,
    folder_size: Option<(PathBuf, Option<rf_win::foldersize::FolderSize>)>,
    /// Media/document properties (duration, resolution, …) for the current target.
    media: Option<(PathBuf, Vec<(&'static str, String)>)>,
    _media_task: Option<Task<()>>,
    size_cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    images: Entity<ImageCache>,
    _task: Option<Task<()>>,
    /// Extension → a Windows preview handler exists (looked up off the UI thread).
    handlers: std::collections::HashMap<String, bool>,
    /// The pane's scrolling, for its scrollbar (issue 401: a long list of details went under the pane's edge with nothing to show
    /// that there was more).
    scroll: ScrollHandle,
    /// What the hosted preview handler currently shows: (file, screen rect).
    host: Option<(PathBuf, [i32; 4])>,
    /// Pane hidden or covered by a dialog/flyout: the host window must not show.
    occluded: bool,
    /// Quick Look (Space): one big visual and a one-line summary instead of the pane layout.
    large: bool,
    /// Quick Look: size of the visual box (measured while painting).
    ql_box: std::cell::Cell<(f32, f32)>,
    /// Archive top level / shortcut target for the current target.
    extra: Option<(PathBuf, Extra)>,
    _extra_task: Option<Task<()>>,
    /// Our own audio / video player for the current target (pure-Rust FilmCraft + cpal):
    /// created on the first Play, never by just selecting a file.
    player: Option<PlayerUi>,
    /// Video frame textures waiting to be released on the next render / entity release.
    pending_drops: Vec<std::sync::Arc<RenderImage>>,
    /// The file whose playback was last stopped part way, where (seconds) and its length: Play on it goes on from there (`left_at`).
    resume: Option<(PathBuf, f64, f64)>,
    /// The last thumbnail shown, and when the target last changed: while the next file's
    /// thumbnail loads, the previous one stays up briefly instead of flashing the type icon.
    last_thumb: Option<std::sync::Arc<RenderImage>>,
    /// An item inside an archive and its extracted copy (thumbnails come from the copy).
    archive_copy: Option<(PathBuf, PathBuf)>,
    _archive_task: Option<Task<()>>,
    /// The target is an item inside an archive: there is no file on disk for it until `archive_copy` has one.
    in_archive: bool,
    /// Set when the target changes: an extraction still running for the previous one stops there.
    archive_cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// An extraction for the target is on its way (or resting before it starts).
    fetching: bool,
    /// Play was pressed on a member that is not extracted yet: (video, owner window). It starts once the copy is there.
    play_wait: Option<(bool, isize)>,
    changed_at: std::time::Instant,
    _hold_task: Option<Task<()>>,
    /// The pane sits at the bottom of the window: the size of its box (width, height), set by the window every frame.
    /// None = at the right (the tall and narrow layout, which is all that was there before).
    wide: Option<(f32, f32)>,
    /// Time marks (a test copy with RUSTYFILES_PREVIEW_TRACE only).
    trace: crate::preview_trace::PaneTrace,
}

/// How long the previous thumbnail may stand in for one that is still loading.
const HOLD: std::time::Duration = std::time::Duration::from_millis(300);

struct PlayerUi {
    path: PathBuf,
    /// Play was pressed at least once (opening or playing).
    started: bool,
    /// Whether this item has video frames to display in the preview box.
    video: bool,
    /// Opening the media file on a background thread.
    opening: bool,
    /// Error message if opening/decoding failed.
    failed: Option<String>,
    /// Active pure-Rust player (FilmCraft decoders + cpal audio sink on Linux).
    player: Option<rf_player::Player>,
    /// Natural display dimensions of the video (pixel aspect ratio applied).
    dims: (f32, f32),
    /// Target device-pixel dimensions for the next frame conversion.
    target: (u32, u32),
    /// Current rendered video frame and previous frame (kept 1 frame before GPU drop).
    image: Option<std::sync::Arc<RenderImage>>,
    previous: Option<std::sync::Arc<RenderImage>>,
    shown_pts: f64,
    converting: bool,
    state: Option<rf_win::preview_host::MediaState>,
    /// The seek bar's bounds (window coordinates), for click-to-seek.
    bar: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// Where the first play starts (the place this file was left at), until it has been used.
    resume_at: Option<f64>,
    _open: Option<Task<()>>,
    _poll: Option<Task<()>>,
}

fn bgra_image(w: u32, h: u32, data: Vec<u8>) -> Option<std::sync::Arc<RenderImage>> {
    let buf = image::RgbaImage::from_raw(w, h, data)?;
    Some(std::sync::Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
}

fn format_media_duration(secs: f64) -> String {
    let t = secs.max(0.0).round() as u64;
    if t >= 3600 {
        format!("{:02}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60)
    } else {
        format!("{:02}:{:02}", t / 60, t % 60)
    }
}

/// Reads media/image metadata (duration, dimensions, frame rate) via platform properties
/// with a native Linux fallback using `rf_player` and `image`.
fn read_media_props(path: &Path) -> Vec<(&'static str, String)> {
    let props = rf_win::props::media_props(path);
    if !props.is_empty() {
        return props;
    }
    let mut out = Vec::new();
    if rf_player::can_open(path) {
        if let Ok(m) = rf_player::open(path) {
            let dur = m.duration();
            if dur > 0.0 && dur.is_finite() {
                out.push(("Süre", format_media_duration(dur)));
            }
            if let Some(v) = m.info().video.as_ref() {
                if v.width > 0 && v.height > 0 {
                    out.push(("Boyutlar", format!("{} × {}", v.width, v.height)));
                }
                let fps = v.frame_rate.as_f64();
                if fps > 0.0 && fps.is_finite() {
                    out.push(("Kare hızı", format!("{fps:.2} fps")));
                }
            }
            return out;
        }
    }
    if let Ok((w, h)) = image::image_dimensions(path) {
        out.push(("Boyutlar", format!("{w} × {h}")));
    }
    out
}

/// The place a file that stopped at `position` of `duration` seconds is taken up again, `None` when it starts over: one that had
/// hardly begun, and one that was at its end.
///
/// WHY (issue 326): the pane has one player, and it stops whenever the pane shows something else. Switching to another tab, or
/// clicking another file, threw the place in a long recording away: back on the file, Play began at 0:00.
fn left_at(position: f64, duration: f64) -> Option<f64> {
    const EDGE: f64 = 2.0;
    (duration > 0.0 && position >= EDGE && position < duration - EDGE).then_some(position)
}

/// A closing window (or tab) must not leave audio playing: the app can stay in the tray.
impl Drop for Preview {
    fn drop(&mut self) {
        self.player = None;
        if self.host.take().is_some() {
            rf_win::preview_host::detach_for_hide();
            rf_win::sta::run_preview(|_| rf_win::preview_host::hide());
        }
    }
}

enum Extra {
    /// (name, is folder, size) of the top-level entries, and how many there are in total.
    Archive(Vec<(String, bool, u64)>, usize),
    Shortcut { target: String, args: String, dir: String },
}

fn is_markdown(e: &Entry) -> bool {
    matches!(&*e.ext, "md" | "markdown" | "mdx")
}

/// Types whose properties hold more than the file system knows (a length, a resolution, an author).
fn is_rich(e: &Entry) -> bool {
    matches!(icons::category(e), Category::Image | Category::Video | Category::Audio | Category::Pdf | Category::Document | Category::Spreadsheet)
}

fn is_pdf(e: &Entry) -> bool {
    matches!(icons::category(e), Category::Pdf) || e.ext.eq_ignore_ascii_case("pdf")
}

fn is_text_like(e: &Entry) -> bool {
    if matches!(icons::category(e), Category::Code | Category::Text) {
        return true;
    }
    if matches!(
        e.ext.to_ascii_lowercase().as_str(),
        "md" | "markdown" | "mdx" | "rst" | "txt" | "nfo" | "log"
            | "xml" | "xsl" | "xslt" | "xsd" | "plist" | "svg" | "rss" | "atom"
            | "json" | "jsonc" | "jsonl" | "yaml" | "yml" | "toml" | "ini" | "cfg" | "conf" | "properties"
            | "csv" | "tsv" | "diff" | "patch" | "srt" | "vtt" | "ass" | "sub"
            | "html" | "htm" | "xhtml" | "css" | "scss" | "sass" | "less"
            | "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "vue" | "svelte"
            | "sh" | "bash" | "zsh" | "fish" | "ksh" | "csh"
            | "py" | "rs" | "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "go" | "java" | "kt" | "rb" | "php" | "lua" | "pl" | "r" | "sql" | "qml" | "nix" | "zig" | "swift" | "dart"
            | "desktop" | "service" | "socket" | "timer" | "mount" | "target" | "rules"
            | "cmake" | "mk" | "gradle" | "gitignore" | "gitattributes" | "gitmodules" | "editorconfig" | "env" | "dockerfile"
    ) {
        return true;
    }
    let lower = e.name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "makefile" | "gnumakefile" | "dockerfile" | "license" | "copying" | "readme" | "changelog" | "authors" | "notice" | ".bashrc" | ".profile" | ".zshrc" | ".bash_profile" | ".gitconfig" | ".vimrc" | "fstab" | "hosts" | "resolv.conf"
    )
}

impl Preview {
    pub fn new(images: Entity<ImageCache>, cx: &mut Context<Self>) -> Self {
        cx.observe(&images, |_, _, cx| cx.notify()).detach();
        cx.on_release(|pv: &mut Self, cx| {
            pv.stop_player();
            for img in pv.pending_drops.drain(..) {
                cx.drop_image(img, None);
            }
        })
        .detach();
        Self {
            target: None,
            text: None,
            pdf_preview: None,
            _pdf_task: None,
            folder_size: None,
            media: None,
            _media_task: None,
            size_cancel: Default::default(),
            images,
            _task: None,
            handlers: Default::default(),
            scroll: ScrollHandle::new(),
            host: None,
            occluded: false,
            large: false,
            ql_box: Default::default(),
            extra: None,
            _extra_task: None,
            player: None,
            pending_drops: Vec::new(),
            resume: None,
            last_thumb: None,
            archive_copy: None,
            _archive_task: None,
            in_archive: false,
            archive_cancel: Default::default(),
            fetching: false,
            play_wait: None,
            changed_at: std::time::Instant::now(),
            _hold_task: None,
            wide: None,
            trace: Default::default(),
        }
    }

    /// The thumbnail to draw for `e`: its own once loaded; meanwhile, for a short while, the
    /// previous one (arrow-keying through photos shouldn't flash an icon between them).
    fn thumb_or_hold(&mut self, dir: &Path, e: &Entry, size: u32, cx: &mut Context<Self>) -> Option<std::sync::Arc<RenderImage>> {
        // an item inside an archive: its extracted copy, once there
        let copy_dir = self
            .archive_copy
            .as_ref()
            .filter(|(p, _)| p.parent() == Some(dir) && p.file_name().is_some_and(|n| n.to_string_lossy() == *e.name))
            .and_then(|(_, real)| real.parent().map(Path::to_path_buf));
        let dir = copy_dir.as_deref().unwrap_or(dir);
        let wants = icons::has_thumbnail(e);
        if wants {
            self.trace.asked(size, true, self.last_thumb.is_some());
        }
        // (the pane's picture is what the user waits for: it is not made behind the list's own tiles)
        let thumb = if wants { self.images.update(cx, |c, cx| c.pane_picture(dir, e, size, cx)) } else { None };
        match thumb {
            Some(im) => {
                self.trace.shown();
                self.last_thumb = Some(im.clone());
                Some(im)
            }
            None if wants && self.changed_at.elapsed() < HOLD => self.last_thumb.clone(),
            None => None,
        }
    }

    fn render_large(&mut self, path: PathBuf, e: Entry, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::for_window(window);
        let cat = icons::category(&e);
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let real = self.real_of(&path);
        let handler = !self.occluded && real.is_some() && self.wants_handler(&path, &e, cx);
        let text = self.text.as_ref().filter(|(tp, _)| *tp == path).map(|(_, t)| t.clone());
        // audio / video: our player, as in the pane
        let playable = !handler && self.playable(&path, &e);
        let video = matches!(cat, Category::Video);
        let video_on = playable && video && !self.occluded && self.player.as_ref().is_some_and(|pl| pl.path == path && pl.started);
        let visual: AnyElement = if video_on {
            self.render_video_box(path.clone(), &p, cx)
        } else if handler {
            let me = cx.entity().downgrade();
            let hp = real.unwrap_or_else(|| path.clone());
            div()
                .size_full()
                .child(
                    canvas(
                        move |bounds, window, cx| {
                            let _ = me.update(cx, |pv, _| pv.place_host(hp.clone(), bounds, window));
                        },
                        |_, _, _, _| {},
                    )
                    .size_full(),
                )
                .into_any_element()
        } else if let Some(text) = text {
            self.hide_host();
            div()
                .id("ql-text")
                .size_full()
                .overflow_y_scroll()
                .p_4()
                .rounded(theme::RADIUS_SM)
                .bg(p.content_bg)
                .text_sm()
                .when(!is_markdown(&e), |d| d.font_family("Cascadia Mono").child(text.clone()))
                .when(is_markdown(&e), |d| d.child(gpui_kit::component::text::TextView::markdown("ql-md", text.clone())))
                .into_any_element()
        } else {
            self.hide_host();
            let thumb = self.thumb_or_hold(&dir, &e, 1280, cx);
            match thumb {
                Some(im) => {
                    // fit by hand: GPUI sizes images by their aspect ratio from the width, which
                    // overflows a wide box with a tall image
                    let s = im.size(0);
                    let (iw, ih) = ((s.width.0 as f32).max(1.), (s.height.0 as f32).max(1.));
                    let (bw, bh) = self.ql_box.get();
                    let k = (bw / iw).min(bh / ih);
                    let me = cx.entity().downgrade();
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            canvas(
                                move |bounds, _, cx| {
                                    let b = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                                    let _ = me.update(cx, |pv, cx| {
                                        if pv.ql_box.get() != b {
                                            pv.ql_box.set(b);
                                            cx.notify();
                                        }
                                    });
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size_full(),
                        )
                        .children((bw > 0.).then(|| img(im).w(px(iw * k)).h(px(ih * k))))
                        .into_any_element()
                }
                None => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(icons::icon_for(cat)).size(px(160.)).text_color(theme::kind_color(cat, p.dark)))
                    .into_any_element(),
            }
        };
        // one line: type · size · the first media facts (resolution, duration…)
        let mut facts = vec![icons::type_label(&e).to_string()];
        if !e.is_dir() {
            facts.push(format::size(e.size));
        }
        if let Some((mp, list)) = &self.media {
            if *mp == path {
                facts.extend(list.iter().take(2).map(|(_, v)| v.clone()));
            }
        }
        facts.push(format::datetime(e.modified_ms));
        v_flex()
            .size_full()
            .gap_3()
            // absolute child = a definite box, so `contain` fits instead of overflowing
            .child(div().flex_1().min_h_0().w_full().relative().overflow_hidden().child(div().absolute().inset_0().child(visual)))
            .when(playable, |c| c.child(self.render_player_bar(&p, video, cx)))
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_baseline()
                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(crate::rtl::display_text(&e.name)))
                    .child(div().text_sm().text_color(p.text_secondary).child(facts.join(" · "))),
            )
            .into_any_element()
    }

    /// The workspace reports each frame whether the pane is shown and uncovered.
    pub fn set_occluded(&mut self, occluded: bool) {
        if occluded && !self.occluded {
            self.hide_host();
            if self.player.as_ref().is_some_and(|pl| pl.started) {
                self.stop_player();
            }
        }
        self.occluded = occluded;
    }

    /// The window moved: re-send the host position on the next frame.
    pub fn invalidate_host(&mut self) {
        if let Some((_, r)) = &mut self.host {
            *r = [i32::MIN; 4];
        }
    }

    /// The drive is about to be ejected: drop a target on it (a hosted preview handler keeps
    /// the file open, which would block the removal).
    pub fn release_drive(&mut self, letter: char, cx: &mut Context<Self>) {
        if self.target.as_ref().is_some_and(|(p, _)| crate::workspace::on_drive(p, letter)) {
            self.hide_host();
            self.set_target(None, cx);
            cx.notify();
        }
    }

    pub fn release_path(&mut self, root: &std::path::Path, cx: &mut Context<Self>) {
        if self.target.as_ref().is_some_and(|(p, _)| p.starts_with(root)) {
            self.hide_host();
            self.set_target(None, cx);
            cx.notify();
        }
    }

    fn hide_host(&mut self) {
        if self.host.take().is_some() {
            rf_win::preview_host::detach_for_hide();
            rf_win::sta::run_preview(|_| rf_win::preview_host::hide());
        }
    }

    /// Stops our player (and queues any decoded GPU frame textures for release).
    fn stop_player(&mut self) {
        let Some(mut pl) = self.player.take() else { return };
        if let Some(im) = pl.image.take() {
            self.pending_drops.push(im);
        }
        if let Some(im) = pl.previous.take() {
            self.pending_drops.push(im);
        }
        if !pl.started {
            return;
        }
        // (remembered for the one file that played last; a file played to its end starts over)
        let st = pl
            .player
            .as_ref()
            .map(|p| {
                let s = p.state();
                rf_win::preview_host::MediaState { playing: s.playing, position: s.position, duration: s.duration }
            })
            .or(pl.state);
        if let Some(st) = st {
            match left_at(st.position, st.duration) {
                Some(at) => self.resume = Some((pl.path, at, st.duration)),
                None if self.resume.as_ref().is_some_and(|r| r.0 == pl.path) => self.resume = None,
                None => {}
            }
        }
        // Dropping `pl` drops `rf_player::Player`, immediately signalling its threads & audio sink to stop.
    }

    /// The file on disk for the target `path`: itself, or for an item inside an archive its extracted copy (None until it is there).
    ///
    /// WHY (rustyfiles Discord, 2026-11-24: "MP3 & MP4 files inside archives" showed in DirectLook and not in the pane): a Windows
    /// preview handler and our player were both handed the path inside the archive, which no program can open.
    fn real_of(&self, path: &Path) -> Option<PathBuf> {
        if !self.in_archive {
            return Some(path.to_path_buf());
        }
        self.archive_copy.as_ref().filter(|(v, _)| v == path).map(|(_, real)| real.clone())
    }

    /// Extracts the target (an item inside an archive) in the background, after `rest` when given; `copy_arrived` takes the result.
    fn fetch_copy(&mut self, path: PathBuf, rest: Option<std::time::Duration>, cx: &mut Context<Self>) {
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.archive_cancel = cancel.clone();
        self.fetching = true;
        self._archive_task = Some(cx.spawn(async move |this, cx| {
            if let Some(rest) = rest {
                cx.background_executor().timer(rest).await;
            }
            let p2 = path.clone();
            let work = cx.background_spawn(async move { crate::archive_view::real_copy_with(&p2, &|| cancel.load(std::sync::atomic::Ordering::Relaxed)) });
            let real = work.await;
            let _ = this.update(cx, |v, cx| v.copy_arrived(path, real, cx));
        }));
    }

    /// The extraction of `path` ended (None: it failed).
    fn copy_arrived(&mut self, path: PathBuf, real: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(e) = self.target.as_ref().filter(|(t, _)| *t == path).map(|(_, e)| e.clone()) else { return };
        self.fetching = false;
        let play = self.play_wait.take();
        cx.notify();
        let Some(real) = real else { return };
        self.archive_copy = Some((path.clone(), real.clone()));
        // the length, the resolution and the like are read from the copy
        if is_rich(&e) {
            let work = cx.background_spawn(async move { read_media_props(&real) });
            let p = path.clone();
            self._media_task = Some(cx.spawn(async move |this, cx| {
                let props = work.await;
                let _ = this.update(cx, |v, cx| {
                    if v.target.as_ref().is_some_and(|(tp, _)| *tp == p) {
                        v.media = Some((p, props));
                        cx.notify();
                    }
                });
            }));
        }
        // (where Windows has a preview handler for the type, the pane now shows that instead of our player)
        if let Some((video, owner)) = play {
            if self.occluded || !self.wants_handler(&path, &e, cx) {
                self.player_start(video, owner, cx);
            }
        }
    }

    /// Audio / video playable by our pure-Rust player (`rf-player`).
    fn playable(&self, path: &Path, e: &Entry) -> bool {
        !e.is_dir() && !e.is_cloud_placeholder() && matches!(icons::category(e), Category::Video | Category::Audio) && rf_player::can_open(path)
    }

    fn owner(window: &Window) -> Option<isize> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => Some(h.hwnd.get()),
            _ => None,
        }
    }

    /// Play / pause pressed.
    fn player_toggle(&mut self, video: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, _)) = self.target.clone() else { return };
        let owner = Self::owner(window).unwrap_or(0);
        if self.real_of(&path).is_none() {
            // inside an archive and not extracted yet: Play fetches it first, whatever its size (as DirectLook does)
            self.play_wait = Some((video, owner));
            if !self.fetching {
                self.fetch_copy(path, None, cx);
            }
            cx.notify();
            return;
        }
        self.player_start(video, owner, cx);
    }

    /// Starts, pauses or resumes the native `rf-player` for the target file on disk (`real_of`).
    fn player_start(&mut self, video: bool, _owner: isize, cx: &mut Context<Self>) {
        let Some((path, _)) = self.target.clone() else { return };
        let Some(media) = self.real_of(&path) else { return };
        let resume_at = self.resume.as_ref().filter(|r| r.0 == path).map(|r| r.1);
        let pl = self.player.get_or_insert_with(|| PlayerUi {
            path: path.clone(),
            started: false,
            video,
            opening: false,
            failed: None,
            player: None,
            dims: (16.0, 9.0),
            target: (640, 360),
            image: None,
            previous: None,
            shown_pts: f64::NAN,
            converting: false,
            state: None,
            bar: Default::default(),
            resume_at,
            _open: None,
            _poll: None,
        });
        if let Some(p) = pl.player.as_mut() {
            let st = p.state();
            if st.playing {
                p.pause();
            } else {
                p.play();
            }
            let st2 = p.state();
            pl.state = Some(rf_win::preview_host::MediaState { playing: st2.playing, position: st2.position, duration: st2.duration });
            if st2.playing {
                self.ensure_player_tick(cx);
            }
            cx.notify();
            return;
        }
        if pl.opening {
            return;
        }
        pl.started = true;
        pl.video = video;
        pl.opening = true;
        pl.failed = None;
        let from = pl.resume_at.take();
        let open_path = media.clone();
        let volume = cx.try_global::<crate::look::config::LookSettings>().map_or(1.0, |s| s.look_volume.clamp(0.0, 1.0));
        let job = cx.background_spawn(async move {
            let m = rf_player::open(&open_path)?;
            let sink: Box<dyn rf_player::AudioSink> = if std::env::var_os("RUSTYFILES_MUTE").is_some() {
                Box::new(rf_player::NullSink::new(48000, 2))
            } else {
                rf_player::wasapi_sink().unwrap_or_else(|e| {
                    log::warn!("preview audio sink: {e:#}");
                    Box::new(rf_player::NullSink::new(48000, 2))
                })
            };
            Ok::<_, anyhow::Error>((m, sink))
        });
        let target_path = path.clone();
        pl._open = Some(cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |pv, cx| {
                let Some(pl) = pv.player.as_mut().filter(|p| p.path == target_path) else { return };
                pl.opening = false;
                pl._open = None;
                match res {
                    Ok((m, sink)) => {
                        let has_video = m.info().has_video();
                        pl.video = has_video;
                        if let Some(v) = m.info().video.as_ref() {
                            let par = if v.par.1 > 0 { v.par.0 as f32 / v.par.1 as f32 } else { 1.0 };
                            let dims = ((v.width as f32 * par).max(1.0), (v.height as f32).max(1.0));
                            pl.dims = dims;
                            // Sensible initial target before canvas measures the box
                            let k = (640.0 / dims.0).min(480.0 / dims.1).min(1.0);
                            pl.target = (((dims.0 * k) as u32).max(2), ((dims.1 * k) as u32).max(2));
                        }
                        let mut player = rf_player::Player::new(m, sink);
                        player.set_volume(volume);
                        if let Some(t) = from {
                            player.seek(t);
                        }
                        player.play();
                        let s = player.state();
                        pl.state = Some(rf_win::preview_host::MediaState { playing: s.playing, position: s.position, duration: s.duration });
                        pl.player = Some(player);
                        pv.ensure_player_tick(cx);
                    }
                    Err(e) => {
                        log::warn!("preview player failed to open {}: {e:#}", target_path.display());
                        pl.started = false;
                        pl.failed = Some(format!("{e:#}"));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Runs the frame/state polling loop for the active `rf-player` until stopped or idle.
    fn ensure_player_tick(&mut self, cx: &mut Context<Self>) {
        let Some(pl) = self.player.as_mut() else { return };
        if pl._poll.is_some() {
            return;
        }
        let target_path = pl.path.clone();
        pl._poll = Some(cx.spawn(async move |this, cx| {
            let mut idle = 0u32;
            loop {
                let tick_ms = this
                    .read_with(cx, |pv, _| match pv.player.as_ref() {
                        Some(pl) if pl.path == target_path && pl.player.is_some() => {
                            let playing = pl.player.as_ref().is_some_and(|p| p.state().playing);
                            if playing && pl.video {
                                16
                            } else if playing {
                                100
                            } else {
                                120
                            }
                        }
                        _ => 0,
                    })
                    .unwrap_or(0);
                if tick_ms == 0 {
                    break;
                }
                cx.background_executor().timer(std::time::Duration::from_millis(tick_ms)).await;
                enum Step {
                    Stop,
                    Continue,
                    Convert(std::sync::Arc<rf_player::Frame>, (u32, u32)),
                }
                let step = this.update(cx, |pv, cx| {
                    let Some(pl) = pv.player.as_mut().filter(|p| p.path == target_path) else { return Step::Stop };
                    let Some(p) = pl.player.as_ref() else { return Step::Stop };
                    let s = p.state();
                    let next_state = Some(rf_win::preview_host::MediaState { playing: s.playing, position: s.position, duration: s.duration });
                    let coarse = |st: Option<rf_win::preview_host::MediaState>| st.map(|x| (x.playing, (x.position * 5.0) as i64, (x.duration * 5.0) as i64));
                    if coarse(next_state) != coarse(pl.state) {
                        cx.notify();
                    }
                    pl.state = next_state;
                    if s.playing {
                        idle = 0;
                    } else {
                        idle += 1;
                    }
                    if pl.video && !pl.converting && pl.target.0 >= 2 && pl.target.1 >= 2 {
                        if let Some(frame) = p.current_frame() {
                            if frame.pts != pl.shown_pts {
                                pl.converting = true;
                                return Step::Convert(frame, pl.target);
                            }
                        }
                    }
                    if !s.playing && idle >= 16 && !pl.converting {
                        pl._poll = None;
                        return Step::Stop;
                    }
                    Step::Continue
                });
                match step {
                    Ok(Step::Stop) | Err(_) => break,
                    Ok(Step::Continue) => {}
                    Ok(Step::Convert(frame, (w, h))) => {
                        let pts = frame.pts;
                        let data = cx.background_spawn(async move { rf_player::to_bgra(&frame, w, h) }).await;
                        let im = bgra_image(w, h, data);
                        let alive = this.update(cx, |pv, cx| {
                            let Some(pl) = pv.player.as_mut().filter(|p| p.path == target_path) else {
                                if let Some(im) = im {
                                    cx.drop_image(im, None);
                                }
                                return false;
                            };
                            pl.converting = false;
                            pl.shown_pts = pts;
                            if let Some(old) = pl.previous.take() {
                                cx.drop_image(old, None);
                            }
                            pl.previous = std::mem::replace(&mut pl.image, im);
                            cx.notify();
                            true
                        });
                        if !matches!(alive, Ok(true)) {
                            break;
                        }
                    }
                }
            }
        }));
    }

    /// Updates the video frame conversion target from the laid-out preview box bounds.
    fn set_video_bounds(&mut self, path: PathBuf, bounds: Bounds<Pixels>, window: &Window) {
        let Some(pl) = self.player.as_mut().filter(|p| p.path == path && p.started) else { return };
        let aw = f32::from(bounds.size.width).max(1.0);
        let ah = f32::from(bounds.size.height).max(1.0);
        let (vw, vh) = pl.dims;
        let s = (aw / vw).min(ah / vh);
        let (dw, dh) = ((vw * s).floor().max(2.0), (vh * s).floor().max(2.0));
        let scale = window.scale_factor();
        let k = ((vw / (dw * scale)).min(vh / (dh * scale))).min(1.0);
        pl.target = (((dw * scale * k) as u32).max(2), ((dh * scale * k) as u32).max(2));
    }

    /// Renders the in-window video surface for all preview layouts (right, bottom, Quick Look).
    pub(super) fn render_video_box(&self, path: PathBuf, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity().downgrade();
        let hp = path.clone();
        let pl = self.player.as_ref().filter(|pl| pl.path == path);
        let frame = pl.and_then(|pl| pl.image.clone());
        let opening = pl.is_some_and(|pl| pl.opening);
        div()
            .id("pv-video-surface")
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .bg(gpui_kit::black())
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.player_toggle(true, window, cx)))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let _ = me.update(cx, |pv, _| pv.set_video_bounds(hp.clone(), bounds, window));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .when_some(frame, |d, im| d.child(img(im).size_full().object_fit(ObjectFit::Contain)))
            .when(opening, |d| d.child(Icon::new(L::LoaderCircle).size(px(28.)).text_color(p.text_secondary)))
            .into_any_element()
    }

    /// Play / pause, a seek bar and the time, under the visual.
    fn render_player_bar(&self, p: &Palette, video: bool, cx: &mut Context<Self>) -> AnyElement {
        // (before Play is pressed on a file that was left part way: the bar and the time stand where it will go on)
        let left = || {
            let (path, at, len) = self.resume.as_ref()?;
            self.target.as_ref().is_some_and(|(t, _)| t == path).then_some(rf_win::preview_host::MediaState { playing: false, position: *at, duration: *len })
        };
        let st = self.player.as_ref().and_then(|pl| pl.state).or_else(left);
        let playing = st.is_some_and(|s| s.playing);
        let opening = self.play_wait.is_some() || self.player.as_ref().is_some_and(|pl| pl.opening);
        let failed = self.player.as_ref().and_then(|pl| pl.failed.clone());
        let (pos, dur) = st.map_or((0.0, 0.0), |s| (s.position, s.duration));
        let frac = if dur > 0.0 { (pos / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let clock = |t: f64| {
            let t = t.max(0.0) as u64;
            if t >= 3600 { format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) } else { format!("{}:{:02}", t / 60, t % 60) }
        };
        // before the first Play: the length from the file's properties ("Süre", 00:01:23)
        let known_len = self
            .media
            .as_ref()
            .filter(|(mp, _)| self.target.as_ref().is_some_and(|(t, _)| t == mp))
            .and_then(|(_, list)| list.iter().find(|(k, _)| *k == "Süre"))
            .and_then(|(_, v)| v.split(':').try_fold(0u64, |acc, part| part.trim().parse::<u64>().ok().map(|n| acc * 60 + n)))
            .map(|secs| secs as f64);
        let bar_cell = self.player.as_ref().map(|pl| pl.bar.clone()).unwrap_or_default();
        let bar_for_click = bar_cell.clone();
        let bar = h_flex()
            .w_full()
            .h(px(36.))
            .gap_2()
            .items_center()
            .child(
                div()
                    .id("pl-toggle")
                    .size(px(32.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(p.accent)
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.85))
                    // (a member of an archive is being extracted or media is opening: the button waits)
                    .child(Icon::new(if opening { L::LoaderCircle } else if playing { L::Pause } else { L::Play }).size(px(16.)).text_color(gpui_kit::white()))
                    .on_click(cx.listener(move |this, _, window, cx| this.player_toggle(video, window, cx))),
            )
            .child(
                div()
                    .id("pl-seek")
                    .flex_1()
                    .h(px(16.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .child(
                        div()
                            .w_full()
                            .h(px(4.))
                            .rounded_full()
                            .bg(p.pressed)
                            .child(div().h_full().rounded_full().bg(p.accent).w(relative(frac))),
                    )
                    .child(
                        canvas(
                            move |bounds, _, _| bar_cell.set(Some(bounds)),
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            let Some(b) = bar_for_click.get() else { return };
                            let w = f32::from(b.size.width).max(1.0);
                            let f = ((f32::from(e.position.x) - f32::from(b.origin.x)) / w).clamp(0.0, 1.0) as f64;
                            if let Some(pl) = this.player.as_mut().filter(|pl| pl.started) {
                                if let Some(player) = pl.player.as_mut() {
                                    let dur = player.state().duration;
                                    if dur > 0.0 {
                                        let pos = dur * f;
                                        player.seek(pos);
                                        pl.shown_pts = f64::NAN;
                                        if let Some(st) = pl.state.as_mut() {
                                            st.position = pos;
                                        }
                                        this.ensure_player_tick(cx);
                                        cx.notify();
                                    }
                                }
                            }
                        }),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(p.text_secondary)
                    .child(format!("{} / {}", clock(pos), if dur > 0.0 { clock(dur) } else { known_len.map_or_else(|| "–".to_string(), clock) })),
            );
        if let Some(err) = failed {
            v_flex()
                .w_full()
                .gap_1()
                .child(bar)
                .child(div().text_xs().text_color(p.text_tertiary).truncate().child(err))
                .into_any_element()
        } else {
            bar.into_any_element()
        }
    }

    /// Whether `path` should go to a Windows preview handler (Office, PDF, video, fonts…):
    /// everything we don't preview ourselves, when a handler is registered.
    fn wants_handler(&mut self, path: &Path, e: &Entry, cx: &mut Context<Self>) -> bool {
        if e.is_dir() || e.is_cloud_placeholder() || matches!(icons::category(e), Category::Image) || is_text_like(e) {
            return false;
        }
        let ext = e.ext.to_string();
        if ext.is_empty() {
            return false;
        }
        // Design files show the picture saved inside them (their thumbnail): CorelDRAW's preview
        // handler draws only the page, an empty sheet when the design sits beside it. Adobe's
        // handler for Illustrator / EPS draws the artwork itself, so it stays when installed.
        if rf_win::design::is_design_ext(&ext) && !matches!(ext.as_str(), "ai" | "eps" | "epsf") {
            return false;
        }
        match self.handlers.get(&ext) {
            Some(v) => *v,
            None => {
                self.handlers.insert(ext.clone(), false);
                let p = path.to_path_buf();
                let task = cx.background_spawn(async move { rf_win::preview_host::handler_for(&p).is_some() });
                cx.spawn(async move |this, cx| {
                    let ok = task.await;
                    let _ = this.update(cx, |pv, cx| {
                        pv.handlers.insert(ext, ok);
                        if ok {
                            cx.notify();
                        }
                    });
                })
                .detach();
                false
            }
        }
    }

    /// Shows / moves the hosted preview over `bounds` (window coordinates).
    fn place_host(&mut self, path: PathBuf, bounds: Bounds<Pixels>, window: &Window) {
        if self.occluded {
            return;
        }
        let scale = window.scale_factor();
        let origin = window.bounds().origin;
        let r = [
            ((f32::from(origin.x) + f32::from(bounds.origin.x)) * scale).round() as i32,
            ((f32::from(origin.y) + f32::from(bounds.origin.y)) * scale).round() as i32,
            ((f32::from(origin.x) + f32::from(bounds.origin.x + bounds.size.width)) * scale).round() as i32,
            ((f32::from(origin.y) + f32::from(bounds.origin.y + bounds.size.height)) * scale).round() as i32,
        ];
        if self.host.as_ref().is_some_and(|(p, rr)| *p == path && *rr == r) {
            return;
        }
        let same_file = self.host.as_ref().is_some_and(|(p, _)| *p == path);
        self.host = Some((path.clone(), r));
        let owner = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
                _ => return,
            }
        };
        let dark = Palette::for_window(window).dark;
        let rect = r;
        if same_file {
            rf_win::sta::run_preview(move |_| rf_win::preview_host::reposition(rect));
        } else {
            let epoch = rf_win::preview_host::begin_show(owner);
            rf_win::sta::run_preview(move |_| {
                let colors = if dark {
                    rf_win::preview_host::Colors { background: 0x2B2B2B, text: 0xF0F0F0 }
                } else {
                    rf_win::preview_host::Colors { background: 0xF9F9F9, text: 0x1B1B1B }
                };
                rf_win::preview_host::show_gen(epoch, owner, &path, rect, &colors);
            });
        }
    }

    /// The lines of the property block, in order (label, value): the same for the pane at the right and at the bottom.
    fn property_rows(&self, path: &Path, e: &Entry, cx: &App) -> Vec<(&'static str, String)> {
        let folder_size = if e.is_dir() && !crate::archive_view::is_browsable_path(path) {
            let on_disk = cx.global::<crate::settings::Settings>().folder_size_on_disk;
            Some(match &self.folder_size {
                Some((fp, Some(fs))) if fp == path => {
                    let shown = if on_disk { fs.allocated.unwrap_or(fs.bytes) } else { fs.bytes };
                    format!("{} · {} {}, {} {}", format::size(shown), group(fs.files), t!("dosya"), group(fs.dirs), t!("klasör"))
                }
                _ => t!("Hesaplanıyor…").to_string(),
            })
        } else {
            None
        };
        let media = self.media.as_ref().filter(|(mp, _)| mp == path).map_or(&[][..], |(_, list)| list.as_slice());
        item_property_rows(path, e, folder_size, media)
    }

    /// The workspace tells the pane every frame where it sits: Some((w, h)) = at the bottom with that box, None = at the right.
    pub fn set_wide(&mut self, wide: Option<(f32, f32)>, cx: &mut Context<Self>) {
        if self.wide != wide {
            self.wide = wide;
            cx.notify();
        }
    }

    /// Called by the workspace whenever the focused item may have changed.
    pub fn set_target(&mut self, target: Option<(PathBuf, Entry)>, cx: &mut Context<Self>) {
        let same = match (&self.target, &target) {
            (Some((a, ea)), Some((b, eb))) => a == b && ea.modified_ms == eb.modified_ms && ea.size == eb.size,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.target = target;
        self.changed_at = std::time::Instant::now();
        if let Some((_, e)) = &self.target {
            self.trace.selected(&e.ext, e.size);
        }
        // redraw once the hold is over: the icon then shows if the thumbnail still isn't there
        self._hold_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOLD).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        }));
        self.stop_player();
        self._task = None;
        self.media = None;
        self._media_task = None;
        self.extra = None;
        self._extra_task = None;
        // (an extraction still running for the previous target stops)
        self.archive_cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        self._archive_task = None;
        self.fetching = false;
        self.play_wait = None;
        // by the path alone (no disk access on the UI thread): a parent named like an archive
        let in_archive = self.target.as_ref().is_some_and(|(path, _)| path.ancestors().skip(1).any(|a| a.as_os_str().len() > 3 && crate::archive_view::is_browsable(a)));
        self.in_archive = in_archive;
        if let Some((path, e)) = &self.target {
            let p = path.clone();
            let work: Option<Task<Option<Extra>>> = if e.is_dir() || e.is_cloud_placeholder() {
                None
            } else if crate::archive_view::is_browsable(path) {
                Some(cx.background_spawn(async move {
                    let all = crate::archive_view::list_inside(&p, Path::new("")).ok()?;
                    let total = all.len();
                    let mut v: Vec<(String, bool, u64)> = all.into_iter().map(|e| (e.name.to_string(), e.is_dir(), e.size)).collect();
                    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
                    v.truncate(200);
                    Some(Extra::Archive(v, total))
                }))
            } else if &*e.ext == "lnk" {
                Some(cx.background_spawn(async move {
                    let s = rf_win::shortcut::resolve(&p).ok()?;
                    Some(Extra::Shortcut {
                        target: s.target.to_string_lossy().into_owned(),
                        args: s.args,
                        dir: s.working_dir.to_string_lossy().into_owned(),
                    })
                }))
            } else {
                None
            };
            if let Some(work) = work {
                let p = path.clone();
                self._extra_task = Some(cx.spawn(async move |this, cx| {
                    let r = work.await;
                    let _ = this.update(cx, |v, cx| {
                        if let Some(x) = r {
                            v.extra = Some((p, x));
                            cx.notify();
                        }
                    });
                }));
            }
        }
        if let Some((path, e)) = &self.target {
            // (an item inside an archive: from its copy, in `copy_arrived`)
            if is_rich(e) && !e.is_dir() && !e.is_cloud_placeholder() && !in_archive {
                let p = path.clone();
                let p2 = path.clone();
                let work = cx.background_spawn(async move { read_media_props(&p2) });
                self._media_task = Some(cx.spawn(async move |this, cx| {
                    let props = work.await;
                    let _ = this.update(cx, |v, cx| {
                        if v.target.as_ref().is_some_and(|(tp, _)| *tp == p) {
                            v.media = Some((p, props));
                            cx.notify();
                        }
                    });
                }));
            }
        }
        self.size_cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        self.folder_size = None;
        if let Some((path, e)) = &self.target {
            // a folder inside an archive has no size on disk to walk
            if e.is_dir() && !crate::archive_view::is_browsable_path(path) {
                let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                self.size_cancel = cancel.clone();
                let p = path.clone();
                self.folder_size = Some((p.clone(), None));
                let work = cx.background_spawn(async move {
                    let cache = size_cache();
                    cache.get_or_compute(&p, &|| cancel.load(std::sync::atomic::Ordering::Relaxed), &mut |_| {}).ok()
                });
                let p2 = path.clone();
                cx.spawn(async move |this, cx| {
                    let r = work.await;
                    let _ = this.update(cx, |v, cx| {
                        if let (Some((cur, slot)), Some(r)) = (v.folder_size.as_mut(), r) {
                            if *cur == p2 {
                                *slot = Some(r);
                                cx.notify();
                            }
                        }
                    });
                })
                .detach();
            }
        }
        if let Some((path, e)) = self.target.clone() {
            // pictures, sound, video and the other pictured files inside an archive: extracted, then the thumbnail, a Windows preview
            // handler and our player all work on the copy
            let shown = icons::has_thumbnail(&e) || matches!(icons::category(&e), Category::Video | Category::Audio);
            if in_archive && !e.is_dir() && shown {
                use crate::archive_view::PaneCopy;
                match crate::archive_view::pane_copy(e.size) {
                    PaneCopy::AtOnce => self.fetch_copy(path.clone(), None, cx),
                    PaneCopy::Rested => self.fetch_copy(path.clone(), Some(crate::archive_view::PREVIEW_REST), cx),
                    PaneCopy::Asked => {}
                }
            }
        }
        if let Some((_, old_pdf, _)) = self.pdf_preview.take() {
            self.pending_drops.push(old_pdf);
        }
        self._pdf_task = None;
        if let Some((path, e)) = &self.target {
            if !e.is_dir() && is_pdf(e) && e.size > 0 && !e.is_cloud_placeholder() && !in_archive {
                let p_target = path.clone();
                let p_bg = path.clone();
                let work = cx.background_spawn(async move {
                    let pdf = rf_win::look::pdf::Pdf::open(&p_bg, None).ok()?;
                    let pages = pdf.page_count();
                    let bgra = pdf.render(0, 720).ok()?;
                    let img = crate::image_cache::to_render_image(&bgra)?;
                    Some((img, pages))
                });
                self._pdf_task = Some(cx.spawn(async move |this, cx| {
                    let rendered = work.await;
                    let _ = this.update(cx, |v, cx| {
                        if v.target.as_ref().is_some_and(|(tp, _)| *tp == p_target) {
                            if let Some((img, pages)) = rendered {
                                if let Some((_, old, _)) = v.pdf_preview.replace((p_target, img, pages)) {
                                    v.pending_drops.push(old);
                                }
                                cx.notify();
                            }
                        }
                    });
                }));
            }
            if !e.is_dir() && is_text_like(e) && e.size > 0 && !e.is_cloud_placeholder() && (!in_archive || e.size <= crate::archive_view::PREVIEW_EXTRACT_MAX) {
                let path = path.clone();
                let p2 = path.clone();
                let read = cx.background_spawn(async move {
                    // inside an archive: the extracted copy (small members only)
                    let real = if p2.exists() { Some(p2) } else { crate::archive_view::real_copy(&p2) };
                    real.and_then(|r| read_text_head(&r))
                });
                self._task = Some(cx.spawn(async move |this, cx| {
                    let text = read.await;
                    let _ = this.update(cx, |v, cx| {
                        v.text = text.map(|t| (path, t.into()));
                        cx.notify();
                    });
                }));
            }
        }
        cx.notify();
    }
}

pub(crate) fn item_property_rows(
    path: &Path,
    e: &Entry,
    folder_size: Option<String>,
    media: &[(&'static str, String)],
) -> Vec<(&'static str, String)> {
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut rows: Vec<(&'static str, String)> = vec![(t!("Tür"), icons::type_label(e).to_string())];
    if e.is_dir() && !crate::archive_view::is_browsable_path(path) {
        if let Some(size) = folder_size {
            rows.push((t!("Boyut"), size));
        }
    } else if !e.is_dir() {
        rows.push((t!("Boyut"), size_and_bytes(e.size)));
    }
    for (label, value) in media {
        rows.push((crate::i18n::t(label), value.clone()));
    }
    rows.push((t!("Değiştirilme"), format::datetime(e.modified_ms)));
    rows.push((t!("Oluşturulma"), format::datetime(e.created_ms)));
    // zero-width space after each separator: long paths wrap at folder boundaries
    rows.push((t!("Konum"), dir.to_string_lossy().replace('\\', "\\\u{200B}")));
    let mut flags = Vec::new();
    if e.is_hidden() {
        flags.push(t!("Gizli"));
    }
    if e.is_system() {
        flags.push(t!("Sistem"));
    }
    if e.attrs & rf_core::attrs::READONLY != 0 {
        flags.push(t!("Salt okunur"));
    }
    if e.is_cloud_placeholder() {
        flags.push(t!("Yalnızca çevrimiçi"));
    }
    if e.is_symlink() {
        flags.push(t!("Bağlantı"));
    }
    if !flags.is_empty() {
        rows.push((t!("Öznitelikler"), flags.join(", ")));
    }
    rows
}

fn read_text_head(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; TEXT_LIMIT];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    if buf.iter().take(4096).filter(|&&b| b == 0).count() > 2 {
        return None; // binary
    }
    // UTF-16 LE BOM
    if buf.starts_with(&[0xFF, 0xFE]) {
        let u: Vec<u16> = buf[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return Some(String::from_utf16_lossy(&u));
    }
    // UTF-8 (with or without BOM), else the locale's legacy ANSI page (Turkish: Windows-1254)
    let s = rf_win::encoding::decode_text(buf.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&buf));
    // keep it light: at most 400 lines
    Some(s.lines().take(400).collect::<Vec<_>>().join("\n"))
}

/// Archive contents / shortcut target block of the pane.
fn render_extra(p: &Palette, x: &Extra) -> AnyElement {
    render_extra_sized(p, x, false)
}

/// `tall`: the block fills the height of its box (the pane at the bottom) instead of stopping at 300 px.
fn render_extra_sized(p: &Palette, x: &Extra, tall: bool) -> AnyElement {
    match x {
        Extra::Archive(list, total) => {
            let rows = list.iter().map(|(name, dir, size)| {
                h_flex()
                    .gap_2()
                    .items_center()
                    .text_xs()
                    .child(Icon::new(if *dir { L::Folder } else { L::File }).size(px(12.)).text_color(p.text_secondary))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(crate::rtl::display_text(&name)))
                    .children((!*dir).then(|| div().text_color(p.text_tertiary).child(format::size(*size))))
            });
            v_flex()
                .id("pv-archive")
                .w_full()
                .when(!tall, |d| d.max_h(px(300.)))
                .when(tall, |d| d.h_full())
                .overflow_y_scroll()
                .p_2()
                .gap_1()
                .rounded(theme::RADIUS_SM)
                .bg(p.tile_bg)
                .border_1()
                .border_color(p.border)
                .child(div().text_xs().text_color(p.text_secondary).child(format!("{} — {}", t!("Arşiv içeriği"), crate::i18n::items(*total))))
                .children(rows)
                .into_any_element()
        }
        Extra::Shortcut { target, args, dir } => v_flex()
            .w_full()
            .gap_1p5()
            .child(prop_row(p, t!("Hedef"), target.replace('\\', "\\\u{200B}")))
            .when(!args.is_empty(), |d| d.child(prop_row(p, t!("Bağımsız değişkenler"), args.clone())))
            .when(!dir.is_empty(), |d| d.child(prop_row(p, t!("Başlangıç yeri"), dir.replace('\\', "\\\u{200B}"))))
            .into_any_element(),
    }
}

fn prop_row(p: &Palette, k: &'static str, v: String) -> impl IntoElement {
    h_flex()
        .w_full()
        .gap_2()
        .items_start()
        .text_xs()
        .child(div().w(px(92.)).flex_shrink_0().text_color(p.text_secondary).child(k))
        .child(div().flex_1().min_w_0().overflow_hidden().child(v))
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for img in self.pending_drops.drain(..) {
            cx.drop_image(img, None);
        }
        let p = Palette::for_window(window);
        let mut col = v_flex().id("preview").size_full().p_3().gap_3().overflow_y_scroll().track_scroll(&self.scroll);
        let Some((path, e)) = self.target.clone() else {
            self.hide_host();
            return col
                .items_center()
                .justify_center()
                .child(Icon::new(if self.wide.is_some() { L::PanelBottom } else { L::PanelRight }).size(px(32.)).text_color(p.text_tertiary))
                .child(div().text_sm().text_color(p.text_secondary).child(t!("Önizleme için bir öğe seçin")))
                .into_any_element();
        };
        if self.large {
            return self.render_large(path, e, window, cx);
        }
        if let Some(size) = self.wide {
            return self.render_wide(path, e, size, window, cx);
        }
        let cat = icons::category(&e);
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let real = self.real_of(&path);
        let handler = !self.occluded && real.is_some() && self.wants_handler(&path, &e, cx);
        let playable = !handler && self.playable(&path, &e);
        let video = matches!(cat, Category::Video);
        let video_on = playable && video && !self.occluded && self.player.as_ref().is_some_and(|pl| pl.path == path && pl.started);
        // Without the file details under it the picture takes the pane's whole height, as Explorer's preview pane does (asked on the
        // rustyfiles Discord: "full half of the screen view would make it work like Windows"); a text or an archive's list below
        // keeps the fixed sizes.
        let fill = !cx.global::<crate::settings::Settings>().preview_details
            && !self.text.as_ref().is_some_and(|(tp, _)| *tp == path)
            && !self.extra.as_ref().is_some_and(|(xp, _)| *xp == path);
        let visual_box: AnyElement = if video_on {
            div()
                .w_full()
                .map(|d| if fill { d.flex_1().min_h(px(232.)) } else { d.h(px(232.)) })
                .flex_shrink_0()
                .rounded(theme::RADIUS)
                .overflow_hidden()
                .bg(gpui_kit::black())
                .child(self.render_video_box(path.clone(), &p, cx))
                .into_any_element()
        } else if handler {
            // a Windows preview handler draws here (in its own window, kept over this box)
            let me = cx.entity().downgrade();
            let hp = real.unwrap_or_else(|| path.clone());
            div()
                .w_full()
                .map(|d| if fill { d.flex_1().min_h(px(232.)) } else { d.h(px(420.)) })
                .rounded(theme::RADIUS)
                .bg(p.hover)
                .child(
                    canvas(
                        move |bounds, window, cx| {
                            let _ = me.update(cx, |pv, _| pv.place_host(hp.clone(), bounds, window));
                        },
                        |_, _, _, _| {},
                    )
                    .size_full(),
                )
                .into_any_element()
        } else {
            self.hide_host();
            // as many pixels as the pane shows (issue 805: a fixed 384 px picture was blown up in a wide pane or on a 150 % screen)
            let want = {
                let st = cx.global::<crate::settings::Settings>();
                let logical = if st.preview_position.is_right() { st.preview_width } else { st.preview_height.max(st.preview_width) };
                pane_picture_px(logical * window.scale_factor())
            };
            let thumb = self.thumb_or_hold(&dir, &e, want, cx);
            // Settings › "Windows' icons while pictures load" › "Preview pane": what has no picture shows Windows' own big icon for its
            // type (a folder's, a program's own), as Explorer's preview pane does, instead of ours
            let preview_win_icons = cx.global::<crate::settings::Settings>().effective_windows_preview_icons().applies(e.is_dir());
            let windows_icon = if thumb.is_none() && preview_win_icons {
                self.images.update(cx, |c, cx| c.windows_icon(&dir, &e, 256, cx))
            } else {
                None
            };
            let visual: AnyElement = match (thumb, windows_icon) {
                (Some(im), _) => img(im).w_full().map(|i| if fill { i.h_full() } else { i.h(px(220.)) }).object_fit(ObjectFit::Contain).into_any_element(),
                (None, Some(icon)) => img(icon).size(px(128.)).object_fit(ObjectFit::Contain).into_any_element(),
                (None, None) if preview_win_icons => div().size(px(96.)).flex_shrink_0().into_any_element(),
                (None, None) => Icon::new(icons::icon_for(cat)).size(px(96.)).flex_shrink_0().text_color(theme::kind_color(cat, p.dark)).into_any_element(),
            };
            div()
                .w_full()
                .map(|d| if fill { d.flex_1().min_h(px(232.)) } else { d.h(px(232.)) })
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme::RADIUS)
                .bg(p.hover)
                .child(visual)
                .into_any_element()
        };
        // a text file whose text is shown: no big type icon above it, the text takes the room (issue 800)
        let pdf_hit = self.pdf_preview.as_ref().filter(|(tp, _, _)| *tp == path).map(|(_, img, pages)| (img.clone(), *pages));
        let text_only = !playable && pdf_hit.is_none() && !icons::has_thumbnail(&e) && self.text.as_ref().is_some_and(|(tp, _)| *tp == path);
        col = col
            .when_some(pdf_hit.clone(), |c, (pdf_img, pages)| {
                c.child(
                    v_flex()
                        .w_full()
                        .gap_1p5()
                        .items_center()
                        .child(
                            div()
                                .w_full()
                                .h(px(340.))
                                .p_1p5()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(theme::RADIUS)
                                .bg(p.tile_bg)
                                .border_1()
                                .border_color(p.border)
                                .child(img(pdf_img).max_w_full().max_h_full().object_fit(ObjectFit::Contain)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.text_secondary)
                                .child(format!("PDF · 1 / {pages}")),
                        ),
                )
            })
            .when(!text_only && pdf_hit.is_none(), |c| c.child(visual_box))
            .when(playable, |c| c.child(self.render_player_bar(&p, video, cx)))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(crate::rtl::display_text(&e.name)),
            );

        if let Some((tp, text)) = &self.text {
            if *tp == path {
                let md = is_markdown(&e);
                col = col.child(
                    div()
                        .id("preview-text")
                        .w_full()
                        .max_h(px(if text_only { 640. } else { 360. }))
                        .overflow_y_scroll()
                        .p_2()
                        .rounded(theme::RADIUS_SM)
                        .bg(p.tile_bg)
                        .border_1()
                        .border_color(p.border)
                        .text_xs()
                        .when(!md, |d| d.font_family("Cascadia Mono").text_color(p.text_secondary).child(text.clone()))
                        .when(md, |d| d.child(gpui_kit::component::text::TextView::markdown("pv-md", text.clone()))),
                );
            }
        }
        if let Some((xp, x)) = &self.extra {
            if *xp == path {
                col = col.child(render_extra(&p, x));
            }
        }

        let mut props = v_flex().w_full().gap_1p5();
        for (k, v) in self.property_rows(&path, &e, cx) {
            props = props.child(prop_row(&p, k, v));
        }
        let hash_section: Option<AnyElement> = if e.is_dir() {
            None
        } else {
            let path2 = path.clone();
            Some(
                div()
                    .id("hash-btn")
                    .px_3()
                    .py_1p5()
                    .rounded(theme::RADIUS_SM)
                    .bg(p.hover)
                    .hover(|s| s.bg(p.pressed))
                    .cursor_pointer()
                    .text_sm()
                    .child(t!("Hash hesapla (MD5, SHA…)"))
                    // (the hashes open in Properties, on their own page: in the pane they squeezed the preview)
                    .on_click(cx.listener(move |this, _, _, cx| crate::properties_view::open_hashes(path2.clone(), this.images.clone(), cx)))
                    .into_any_element(),
            )
        };
        // (the details can be switched off: Settings, "File details in the preview")
        if !cx.global::<crate::settings::Settings>().preview_details {
            return self.with_scrollbar(col.into_any_element());
        }
        self.with_scrollbar(col.child(div().w_full().h(px(1.)).bg(p.divider)).child(props).children(hash_section).into_any_element())
    }
}

impl Preview {
    /// The pane's column with the file list's scrollbar beside it (shown as the list's is: Settings › scrollbars).
    fn with_scrollbar(&self, body: AnyElement) -> AnyElement {
        div()
            .relative()
            .size_full()
            .child(body)
            .child(gpui_kit::component::scroll::Scrollbar::vertical(&self.scroll).id("preview-scrollbar").mode(crate::folder_view::scrollbar_mode()))
            .into_any_element()
    }
}

/// A size as the details say it: "2,4 MB (2.516.582 bayt)", the short form and the exact count of bytes. A size that is
/// below one unit is its count of bytes already, and it is said once: "14 bayt", not "14 bayt (14 bayt)".
pub(crate) fn size_and_bytes(n: u64) -> String {
    let short = format::size(n);
    if short.starts_with(&format!("{n} ")) { short } else { format!("{short} ({} {})", group(n), t!("bayt")) }
}

/// 1234567 → "1.234.567"
pub(crate) fn group(n: u64) -> String {
    let sep = if crate::i18n::is_tr() { '.' } else { ',' };
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(sep);
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    /// A size under one unit is said once (the hover card showed "14 bytes (14 bytes)").
    #[test]
    fn a_small_size_is_not_said_twice() {
        let small = super::size_and_bytes(14);
        assert!(!small.contains('('), "{small}");
        let big = super::size_and_bytes(2_516_582);
        assert!(big.contains('(') && big.contains(&super::group(2_516_582)), "{big}");
    }

    use super::{item_property_rows, left_at};
    use rf_core::{Entry, EntryKind};
    use std::path::Path;

    #[test]
    fn a_file_stopped_part_way_goes_on_from_there_and_one_at_either_end_starts_over() {
        assert_eq!(left_at(95.5, 240.0), Some(95.5));
        assert_eq!(left_at(1.0, 240.0), None, "it had hardly begun");
        assert_eq!(left_at(239.0, 240.0), None, "it was at its end");
        assert_eq!(left_at(240.0, 240.0), None);
        assert_eq!(left_at(30.0, 0.0), None, "a length that is not known yet");
    }

    #[test]
    fn folder_properties_include_size_only_when_already_known() {
        let entry = Entry::new("folder", EntryKind::Dir, 0, 0, 0, 0);
        let path = Path::new(r"C:\parent\folder");
        let rows = item_property_rows(path, &entry, None, &[]);
        assert_eq!(rows.len(), 4);

        let rows = item_property_rows(path, &entry, Some("measured size".into()), &[]);
        assert_eq!(rows.len(), 5);
        assert!(rows.iter().any(|(_, value)| value == "measured size"));
    }

    #[test]
    fn file_properties_include_size_and_media_facts() {
        let entry = Entry::new("photo.jpg", EntryKind::File, 1024, 0, 0, 0);
        let media = [("Dimensions", "1920 x 1080".to_string())];
        let rows = item_property_rows(Path::new(r"C:\parent\photo.jpg"), &entry, None, &media);
        assert_eq!(rows.len(), 6);
        assert!(rows.iter().any(|(_, value)| value == "1920 x 1080"));
    }
}
