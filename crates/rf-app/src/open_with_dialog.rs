//! Native Linux "Open With" dialog for OrionFiles: lists installed desktop applications
//! (recommended first, then all others) with instant search and a "Set as default" checkbox
//! backed by `xdg-mime default`.

use std::path::PathBuf;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::theme::{self, Palette};
use rf_win::openwith::DesktopApp;

pub fn open(paths: Vec<PathBuf>, cx: &mut App) {
    if paths.is_empty() {
        return;
    }
    let display = cx.active_window().and_then(|w| w.update(cx, |_, w, cx| w.display(cx).map(|d| d.id())).ok()).flatten();
    let options = WindowOptions {
        app_id: Some("orionfiles".to_string()),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(display, size(px(460.), px(560.)), cx))),
        display_id: display,
        window_min_size: Some(size(px(380.), px(420.))),
        window_background: WindowBackgroundAppearance::Opaque,
        ..TitleBar::window_options()
    };
    let _ = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| OpenWithView::new(paths, window, cx))
    });
}

struct OpenWithView {
    paths: Vec<PathBuf>,
    mime: String,
    apps: Vec<DesktopApp>,
    selected_id: Option<String>,
    set_as_default: bool,
    search: Entity<InputState>,
    query: String,
    error: Option<String>,
    _sub: Subscription,
}

impl OpenWithView {
    fn new(paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let first = paths[0].clone();
        let (mime, apps) = rf_win::openwith::list_apps(&first);
        let selected_id = apps.first().map(|a| a.id.clone());
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar aplicativos…"));
        let _sub = cx.subscribe_in(&search, window, |this, state, ev: &InputEvent, window, cx| {
            match ev {
                InputEvent::Change => {
                    this.query = state.read(cx).value().to_string();
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.confirm(window, cx);
                }
                _ => {}
            }
        });
        Self {
            paths,
            mime,
            apps,
            selected_id,
            set_as_default: false,
            search,
            query: String::new(),
            error: None,
            _sub,
        }
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sel_id) = &self.selected_id else {
            self.error = Some("Selecione um aplicativo na lista.".into());
            cx.notify();
            return;
        };
        let Some(app) = self.apps.iter().find(|a| &a.id == sel_id).cloned() else {
            return;
        };
        if self.set_as_default {
            if let Err(e) = rf_win::openwith::set_default(&app.id, &self.mime) {
                log::warn!("set_default failed: {e:#}");
            }
        }
        let paths = self.paths.clone();
        std::thread::spawn(move || {
            if let Err(e) = rf_win::openwith::launch(&app, &paths) {
                log::warn!("openwith launch failed: {e:#}");
            }
        });
        window.remove_window();
    }

    fn filtered_apps(&self) -> Vec<&DesktopApp> {
        let q = self.query.trim().to_ascii_lowercase();
        self.apps
            .iter()
            .filter(|a| {
                q.is_empty()
                    || a.name.to_ascii_lowercase().contains(&q)
                    || a.generic.to_ascii_lowercase().contains(&q)
                    || a.id.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }
}

impl Render for OpenWithView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window);
        let file_label = if self.paths.len() == 1 {
            self.paths[0].file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            format!("{} itens selecionados", self.paths.len())
        };

        let filtered = self.filtered_apps();
        let recommended: Vec<DesktopApp> = filtered.iter().filter(|a| a.recommended).copied().cloned().collect();
        let others: Vec<DesktopApp> = filtered.iter().filter(|a| !a.recommended).copied().cloned().collect();

        let render_row = |app: DesktopApp, p: &Palette, selected: bool, cx: &mut Context<Self>| -> AnyElement {
            let app_id = app.id.clone();
            let app_id_dbl = app.id.clone();
            let is_default = app.is_default;
            let subtitle = if !app.generic.is_empty() { app.generic.clone() } else { app.id.clone() };
            h_flex()
                .id(SharedString::from(format!("ow-app-{}", app.id)))
                .w_full()
                .px_3()
                .py_2()
                .gap_2p5()
                .items_center()
                .rounded(theme::RADIUS_SM)
                .cursor_pointer()
                .when(selected, |d| d.bg(p.selection).border_1().border_color(p.selection_border))
                .when(!selected, |d| d.border_1().border_color(gpui_kit::transparent_black()).hover(|s| s.bg(p.hover)))
                .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                    this.selected_id = Some(app_id.clone());
                    this.error = None;
                    if ev.click_count() >= 2 {
                        this.selected_id = Some(app_id_dbl.clone());
                        this.confirm(window, cx);
                    } else {
                        cx.notify();
                    }
                }))
                .child(Icon::new(L::AppWindow).size(px(16.)).text_color(if selected { p.accent } else { p.text_secondary }))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(p.text).truncate().child(app.name))
                        .child(div().text_xs().text_color(p.text_tertiary).truncate().child(subtitle)),
                )
                .when(is_default, |d| {
                    d.child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded(theme::RADIUS_SM)
                            .bg(p.selection)
                            .border_1()
                            .border_color(p.selection_border)
                            .text_xs()
                            .text_color(p.accent)
                            .child("Padrão"),
                    )
                })
                .into_any_element()
        };

        let mut list = v_flex().w_full().gap_1();
        if !recommended.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .pt_1()
                    .pb_0p5()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.accent)
                    .child("Aplicativos recomendados"),
            );
            for app in recommended {
                let sel = self.selected_id.as_deref() == Some(app.id.as_str());
                list = list.child(render_row(app, &p, sel, cx));
            }
        }
        if !others.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .pt_2()
                    .pb_0p5()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text_secondary)
                    .child("Outros aplicativos"),
            );
            for app in others {
                let sel = self.selected_id.as_deref() == Some(app.id.as_str());
                list = list.child(render_row(app, &p, sel, cx));
            }
        }
        if filtered.is_empty() {
            list = list.child(
                div()
                    .p_4()
                    .text_sm()
                    .text_color(p.text_secondary)
                    .child("Nenhum aplicativo encontrado."),
            );
        }

        let checked = self.set_as_default;

        v_flex()
            .size_full()
            .bg(p.window_bg)
            .text_color(p.text)
            .child(
                TitleBar::new().child(
                    h_flex()
                        .h_full()
                        .px_3()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(L::AppWindow).size(px(14.)).text_color(p.accent))
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Abrir com")),
                ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .p_4()
                    .gap_3()
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).truncate().child(file_label))
                            .child(div().text_xs().text_color(p.text_secondary).child(format!("Tipo MIME: {}", self.mime))),
                    )
                    .child(Input::new(&self.search))
                    .child(
                        div()
                            .id("ow-list-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p_1p5()
                            .rounded(theme::RADIUS)
                            .bg(p.content_bg)
                            .border_1()
                            .border_color(p.border)
                            .child(list),
                    )
                    .when_some(self.error.clone(), |d, err| {
                        d.child(div().text_xs().text_color(p.danger).child(err))
                    })
                    .child(
                        h_flex()
                            .id("ow-default-check")
                            .gap_2()
                            .items_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_as_default = !this.set_as_default;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .size(px(18.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.))
                                    .border_1()
                                    .border_color(if checked { p.accent } else { p.border })
                                    .bg(if checked { p.accent } else { p.card_bg })
                                    .when(checked, |d| d.child(Icon::new(L::Check).size(px(12.)).text_color(p.accent_text))),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text)
                                    .child(format!("Usar sempre este aplicativo para arquivos {}", self.mime)),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap_2()
                            .child(
                                div()
                                    .id("ow-cancel")
                                    .px_4()
                                    .py_1p5()
                                    .rounded(theme::RADIUS_SM)
                                    .bg(p.tile_bg)
                                    .border_1()
                                    .border_color(p.border)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.tile_hover))
                                    .text_sm()
                                    .child("Cancelar")
                                    .on_click(|_, window, _| window.remove_window()),
                            )
                            .child(
                                div()
                                    .id("ow-confirm")
                                    .px_5()
                                    .py_1p5()
                                    .rounded(theme::RADIUS_SM)
                                    .bg(p.accent)
                                    .text_color(p.accent_text)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .hover(|s| s.opacity(0.9))
                                    .text_sm()
                                    .child("Abrir")
                                    .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
                            ),
                    ),
            )
    }
}
