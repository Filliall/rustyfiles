//! In-window flyouts with arbitrary content (the "Layout" panel…): a floating card under a
//! toolbar button, clamped inside the window viewport, closed by clicking elsewhere or Esc.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::v_flex;
use gpui_kit::*;

use crate::theme::Palette;

/// Builds the flyout content on every frame (so it always shows the current state).
pub type Body = Rc<dyn Fn(&Palette, &mut Window, &mut App) -> AnyElement>;

struct Host {
    owner: Option<AnyWindowHandle>,
    view: Option<Entity<FlyoutView>>,
    key: &'static str,
    closed: Option<(&'static str, Instant)>,
}
impl Global for Host {}

fn host(cx: &mut App) -> &mut Host {
    if !cx.has_global::<Host>() {
        cx.set_global(Host { owner: None, view: None, key: "", closed: None });
    }
    cx.global_mut::<Host>()
}

/// Whether a flyout is open (toolbar buttons hide their tooltips meanwhile).
pub fn is_open(cx: &App) -> bool {
    cx.try_global::<Host>().is_some_and(|h| h.view.is_some())
}

/// The open in-window flyout for `window`, painted as a top overlay by the workspace.
pub fn current(window: &Window, cx: &App) -> Option<Entity<FlyoutView>> {
    let h = cx.try_global::<Host>()?;
    (h.owner == Some(window.window_handle())).then(|| h.view.clone()).flatten()
}

/// Closes the open flyout, if any.
pub fn close(cx: &mut App) {
    let owner = {
        let h = host(cx);
        h.view = None;
        h.owner.take()
    };
    if let Some(w) = owner {
        let _ = w.update(cx, |_, window, _| window.refresh());
    }
}

/// Opens (or, when the same one is open, closes) the flyout `key` under `pos` (owner window
/// coordinates, the flyout's top-left), `width` logical pixels wide.
pub fn toggle(key: &'static str, pos: Point<Pixels>, width: f32, body: Body, _explorer_style: bool, owner: &mut Window, cx: &mut App) {
    let h = host(cx);
    if h.view.is_some() && h.key == key {
        close(cx);
        return;
    }
    if h.closed.is_some_and(|(k, t)| k == key && t.elapsed() < Duration::from_millis(250)) {
        h.closed = None;
        return;
    }
    close(cx);
    let view = cx.new(|cx| FlyoutView {
        key,
        pos,
        width,
        body,
        focus: cx.focus_handle(),
    });
    let focus = view.read(cx).focus.clone();
    let h = host(cx);
    h.owner = Some(owner.window_handle());
    h.view = Some(view);
    h.key = key;
    owner.focus(&focus, cx);
    owner.refresh();
}

pub struct FlyoutView {
    key: &'static str,
    pos: Point<Pixels>,
    width: f32,
    body: Body,
    focus: FocusHandle,
}

impl Render for FlyoutView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window);
        let content = (self.body)(&p, window, cx);
        let vp = window.viewport_size();
        let vw = f32::from(vp.width);
        let vh = f32::from(vp.height);
        let x = f32::from(self.pos.x).min((vw - self.width - 8.).max(8.)).max(8.);
        let y = f32::from(self.pos.y).min((vh - 120.).max(8.)).max(8.);
        let key = self.key;

        let card = v_flex()
            .id("flyout-card")
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(self.width))
            .max_h(px((vh - y - 12.).max(160.)))
            .rounded(crate::theme::RADIUS)
            .bg(p.card_bg)
            .border_1()
            .border_color(p.border)
            .shadow_lg()
            .text_color(p.text)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(content);

        div()
            .id("flyout-layer")
            .absolute()
            .inset_0()
            .track_focus(&self.focus)
            .on_key_down(|ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    close(cx);
                }
            })
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                host(cx).closed = Some((key, Instant::now()));
                close(cx);
            })
            .on_mouse_down(MouseButton::Right, move |_, _, cx| {
                host(cx).closed = Some((key, Instant::now()));
                close(cx);
            })
            .child(card)
    }
}
