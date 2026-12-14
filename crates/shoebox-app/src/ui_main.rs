//! Root layout, sidebar, top bar, the photo grid and the status bar.

use crate::app::*;
use crate::app::{Menu, View};
use crate::theme::{c, *};
use gpui::{prelude::*, *};
use shoebox_core::*;

impl Render for ShoeboxApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Release GPU textures for evicted images.
        for img in self.thumbs.evicted.drain(..) {
            cx.drop_image(img, Some(window));
        }
        let scale = window.scale_factor();
        self.thumbs.set_target((self.cell * scale) as usize);

        let grid_w = (f32::from(window.viewport_size().width) - SIDEBAR_W - 32.
            - if self.show_inspector && self.view != View::Desktop { INSPECTOR_W + 12. } else { 0. }).max(1.);
        let key = (self.masonry, grid_w, self.cell);
        if self.layout_key != Some(key) {
            let aspects: Vec<_> = self.items.iter().map(|g| layout::aspect_of(g.width, g.height)).collect();
            (self.rects, self.layout_height) = layout::layout(self.masonry, &aspects, grid_w, self.cell, 8.);
            self.max_tile_height = self.rects.iter().map(|rect| rect.h).fold(0., f32::max);
            self.layout_key = Some(key);
        }

        let main = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.render_topbar(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .pr_3()
                    .child(div().relative().flex_1().min_w_0().h_full().overflow_hidden()
                        .child(self.render_center(window, cx))
                        .when(self.peek.is_some() && self.mode == Mode::Browse && self.menu.is_none(), |d| {
                            d.child(self.render_peek(cx))
                        })
                        .when(self.mode == Mode::Viewer, |d| d.child(self.render_viewer(window, cx))))
                    .when((self.show_inspector || self.mode == Mode::Viewer) && self.view != View::Desktop, |d| {
                        d.child(self.render_inspector(cx))
                    }),
            )
            .child(self.render_status(cx));

        div()
            .id("root")
            .key_context("Shoebox")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.on_key(ev, window, cx)))
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| this.browse_scroll(ev, cx)))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(c::canvas())
            .font_family(FONT)
            .text_color(c::text())
            .text_size(px(13.))
            .when(cfg!(any(target_os = "macos", windows)), |d| {
                d.child(render_titlebar(window))
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_sidebar(cx))
                    .child(main)
                    .when(matches!(self.mode, Mode::Spree(_)), |d| d.child(self.render_spree(window, cx)))
                    .when_some(self.menu.as_ref().map(|m| (m.kind.clone(), m.pos)), |d, (kind, pos)| {
                        d.child(self.render_menu(kind, pos, cx))
                    })
                    .when(self.prompt.is_some(), |d| d.child(self.render_prompt(cx)))
                    .when_some(self.toast.as_ref().map(|t| t.0.clone()), |d, msg| d.child(render_toast(msg))),
            )
    }
}

/// App-drawn chrome with native window gestures and controls.
fn render_titlebar(_window: &Window) -> Div {
    let drag = div()
        .id("titlebar-drag")
        .flex()
        .flex_1()
        .h_full()
        .items_center()
        .justify_center()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(c::text2())
        .child("Shoebox");
    #[cfg(target_os = "macos")]
    let drag = drag.pr(px(82.)).on_mouse_down(MouseButton::Left, |event, window, _| {
        if event.click_count == 2 {
            window.titlebar_double_click();
        } else {
            window.start_window_move();
        }
    });
    #[cfg(windows)]
    let drag = drag.window_control_area(WindowControlArea::Drag);

    let bar = div().flex().flex_none().h(px(38.)).items_center()
        .bg(c::overlay()).border_b_1().border_color(c::border());
    #[cfg(target_os = "macos")]
    let bar = bar.child(div().w(px(82.)).flex_none());
    let bar = bar.child(drag);
    #[cfg(windows)]
    let bar = {
        let control = |id: &'static str, glyph: &'static str, area, hover| {
            div().id(id).window_control_area(area)
                .w(px(46.)).h_full().flex().items_center().justify_center()
                .text_color(c::text2()).hover(move |s| s.bg(hover).text_color(white()))
                .child(glyph)
        };
        bar.child(control("window-minimize", "—", WindowControlArea::Min, c::tint()))
            .child(control("window-maximize", if _window.is_maximized() { "❐" } else { "□" }, WindowControlArea::Max, c::tint()))
            .child(control("window-close", "×", WindowControlArea::Close, c::red()))
    };
    bar
}

impl ShoeboxApp {
    // ------------------------------------------------------------ sidebar

    fn nav_item(
        &self,
        id: impl Into<ElementId>,
        icon: &'static str,
        name: impl Into<SharedString>,
        count: Option<u64>,
        active: bool,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .flex()
            .items_center()
            .gap_2()
            .h(px(30.))
            .px_2()
            .rounded(px(R_LG))
            .border_1()
            .cursor_pointer()
            .text_size(px(13.))
            .when(active, |d| {
                d.bg(c::subtle())
                    .border_color(c::border_tint())
                    .shadow(shadow_xs())
                    .text_color(c::accent_text())
                    .font_weight(FontWeight::MEDIUM)
            })
            .when(!active, |d| {
                d.border_color(gpui::transparent_black())
                    .text_color(c::muted())
                    .hover(|s| s.bg(c::tint_subtle()).text_color(c::text2()))
            })
            .child(
                div()
                    .size(px(22.))
                    .flex_none()
                    .rounded(px(R_MD))
                    .bg(if active { c::accent_muted() } else { c::tint_subtle() })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .text_color(if active { c::accent_strong() } else { c::text3() })
                    .child(icon),
            )
            .child(div().flex_1().min_w_0().truncate().child(name.into()))
            .when_some(count.filter(|c| *c > 0), |d, n| {
                d.child(
                    div()
                        .px_1p5()
                        .rounded(px(R_SM))
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if active { c::accent_strong() } else { c::subtle_text() })
                        .when(active, |b| b.bg(c::accent_subtle()))
                        .child(n.to_string()),
                )
            })
    }

    fn section_header(&self, id: &'static str, title: &'static str, action: Option<&'static str>, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .justify_between()
            .pl_2p5()
            .pr_1()
            .pt_5()
            .pb_1p5()
            .child(label(title))
            .when_some(action, |d, a| {
                d.child(
                    div()
                        .id(id)
                        .size(px(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(R_SM))
                        .text_color(c::subtle_text())
                        .cursor_pointer()
                        .hover(|s| s.bg(c::tint()).text_color(c::text2()))
                        .child(a)
                        .on_click(cx.listener(move |this, ev: &ClickEvent, _w, cx| match id {
                            "add-source" => this.add_folder(cx),
                            "add-collection" => {
                                let ids = this.selected_ids();
                                this.open_prompt(PromptKind::NewCollection { assets: ids }, "New collection", "", cx)
                            }
                            "add-spree" => {
                                this.menu = Some(Menu { kind: MenuKind::NewSpree(this.current_query()), pos: ev.position() });
                                cx.notify();
                            }
                            "add-thing" => {
                                let ids = this.selected_ids();
                                this.open_prompt(PromptKind::NewThing { assets: ids, kind: ThingKind::Person }, "New person / thing", "", cx)
                            }
                            _ => {}
                        })),
                )
            })
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let s = &self.stats;
        let v = self.view.clone();
        let mut list = div().id("sidebar-scroll").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().px_3().pb_4();

        let nav = |this: &Self, key: &'static str, icon, name: &'static str, count, view: View, cx: &mut Context<Self>| {
            let active = this.view == view;
            this.nav_item(key, icon, name, count, active)
                .on_click(cx.listener(move |this, _, _, cx| this.set_view(view.clone(), cx)))
        };
        list = list
            .child(label("Library").px_2p5().pt_1().pb_1p5())
            .child(nav(self, "nav-desktop", "▤", "Desktop", None, View::Desktop, cx))
            .child(nav(self, "nav-all", "▦", "All photos", Some(s.total), View::All, cx))
            .child(nav(self, "nav-unsorted", "◌", "Not in a collection", Some(s.unsorted), View::Unsorted, cx))
            .child(nav(self, "nav-dupes", "⧉", "Possible duplicates", None, View::Duplicates, cx));
        // Sprees.
        list = list.child(self.section_header("add-spree", "Sprees", Some("+"), cx));
        if self.sprees.is_empty() {
            list = list.child(empty_hint("Start a spree to swipe through photos and sort them."));
        }
        for sp in &self.sprees {
            let id = sp.id;
            let done = sp.status == SpreeStatus::Completed;
            let pct = if sp.total == 0 { 0. } else { sp.decided as f32 / sp.total as f32 };
            list = list.child(
                div()
                    .id(("spree", id as u64))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_2p5()
                    .py_1p5()
                    .rounded(px(R_MD))
                    .cursor_pointer()
                    .hover(|s| s.bg(c::tint_subtle()))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        this.menu = Some(Menu { kind: MenuKind::Spree(id), pos: ev.position });
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_spree(id, cx)))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_color(c::muted())
                            .child(div().truncate().child(sp.name.clone()))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if done { c::green_text() } else { c::subtle_text() })
                                    .child(if done { "done".to_string() } else { format!("{}/{}", sp.decided, sp.total) }),
                            ),
                    )
                    .child(progress_bar(pct, if done { c::green() } else { c::accent_vivid() })),
            );
        }

        // Collections.
        list = list.child(self.section_header("add-collection", "Collections", Some("+"), cx));
        for col in &self.collections {
            let id = col.id;
            let icon = match col.kind {
                CollectionKind::Manual => "▣",
                CollectionKind::Ephemeral => "◇",
                CollectionKind::Smart => "✧",
            };
            list = list.child(
                self.nav_item(("col", id as u64), icon, col.name.clone(), Some(col.count as u64), v == View::Collection(id))
                    .when(col.kind == CollectionKind::Ephemeral, |d| d.opacity(0.8))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        this.menu = Some(Menu { kind: MenuKind::Collection(id), pos: ev.position });
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_view(View::Collection(id), cx))),
            );
        }

        // Things.
        list = list.child(self.section_header("add-thing", "People & things", Some("+"), cx));
        for t in &self.things {
            let id = t.id;
            let icon = match t.kind {
                ThingKind::Person => "☺",
                ThingKind::Animal => "❀",
                ThingKind::Place => "⌖",
                _ => "#",
            };
            list = list.child(
                self.nav_item(("thing", id as u64), icon, t.name.clone(), Some(t.count as u64), v == View::Thing(id))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_view(View::Thing(id), cx))),
            );
        }

        // Sources.
        list = list.child(self.section_header("add-source", "Files", Some("+"), cx));
        if self.sources.is_empty() {
            list = list.child(
                div().px_2p5().py_2().child(
                    pill("add-first", "＋  Add a folder", true)
                        .on_click(cx.listener(|this, _, _, cx| this.add_folder(cx))),
                ),
            );
        }
        for src in &self.sources {
            let id = src.id.clone();
            let online = self.online.contains(&src.id);
            let here = src.device_id == self.paths.device_id;
            let scanning = self.scanning.get(&src.id).copied();
            let count = self.source_counts.get(&src.id).copied();
            let active = matches!(&v, View::Folder(f) if f.source_id == src.id);
            let id2 = id.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("src-{id}")))
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_h(px(30.))
                    .py_1()
                    .px_2()
                    .rounded(px(R_MD))
                    .border_1()
                    .cursor_pointer()
                    .when(active, |d| d.bg(c::subtle()).border_color(c::border_tint()).shadow(shadow_xs()))
                    .when(!active, |d| d.border_color(gpui::transparent_black()).hover(|s| s.bg(c::tint_subtle())))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        this.menu = Some(Menu { kind: MenuKind::Source(id.clone()), pos: ev.position });
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_view(View::Folder(FolderRef::root(id2.clone())), cx)
                    }))
                    .child(div().w(px(20.)).flex().justify_center().child(status_dot(if online { c::green() } else { c::faint() })))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().text_color(if active { c::accent_text() } else { c::muted() }).child(src.name.clone()))
                            .when(!here, |d| d.child(div().text_size(px(10.5)).text_color(c::faint()).child("on another device")))
                            .when(here && !online, |d| d.child(div().text_size(px(10.5)).text_color(c::faint()).child("not connected"))),
                    )
                    .child(div().text_size(px(11.)).font_weight(FontWeight::MEDIUM).text_color(c::subtle_text()).child(match scanning {
                        Some(n) => format!("scanning {n}"),
                        None => count.map(|c| c.to_string()).unwrap_or_default(),
                    })),
            );
        }

        let dock_button = |id: &'static str, icon: &'static str, active: bool| {
            div().id(id).size(px(36.)).rounded(px(13.)).flex().items_center().justify_center()
                .cursor_pointer().text_size(px(19.)).text_color(if active { c::accent_strong() } else { c::text2() })
                .bg(if active { c::accent_muted() } else { c::surface() })
                .hover(|d| d.bg(c::raised())).active(|d| d.opacity(0.75)).child(icon)
        };
        let dock = div().flex_none().flex().flex_col().items_center().gap_2().m_2().p_1p5()
            .rounded(px(21.)).border_1().border_color(c::border_strong()).bg(c::overlay()).shadow(soft_shadow())
            .child(shoebox_mark(34.))
            .child(dock_button("dock-desktop", "▤", v == View::Desktop)
                .on_click(cx.listener(|this, _, _, cx| this.set_view(View::Desktop, cx))))
            .child(dock_button("dock-photos", "▦", v == View::All)
                .on_click(cx.listener(|this, _, _, cx| this.set_view(View::All, cx))))
            .child(dock_button("dock-add", "+", false)
                .on_click(cx.listener(|this, _, _, cx| this.add_folder(cx))));

        div()
            .flex()
            .flex_none()
            .w(px(SIDEBAR_W))
            .h_full()
            .bg(c::sunken())
            .border_r_1()
            .border_color(c::border())
            .child(div().flex_none().pt_2().child(dock))
            .child(
                div().flex().flex_col().flex_1().min_w_0().h_full()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none().justify_center().h(px(TOPBAR_H)).px_3()
                            .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(c::text()).child("Shoebox"))
                            .child(div().text_size(px(11.)).text_color(c::muted()).child("Your photo library")),
                    )
                    .child(list)
                    .child(div().flex_none().mx_2().mb_3().child(
                    card().relative().overflow_hidden().px_3().py_2().flex().items_center().gap_2()
                        .child(div().absolute().size(px(46.)).rounded_full().right(px(-6.)).bottom(px(-27.)).bg(rgb(0x47416b)))
                        .child(div().absolute().size(px(42.)).rounded_full().right(px(20.)).bottom(px(-31.)).bg(rgb(0x354b66)))
                        .child(status_dot(if self.online.is_empty() { c::muted() } else { c::green() }))
                        .child(
                            div().flex().flex_col().min_w_0()
                                .child(div().truncate().font_weight(FontWeight::MEDIUM).child(self.paths.device_name.clone()))
                                .child(div().text_size(px(11.)).text_color(c::muted())
                                    .child(format!("{} sources connected", self.online.len()))),
                        ),
                    )),
            )
    }

    // ------------------------------------------------------------ top bar

    pub fn view_title(&self) -> String {
        match &self.view {
            View::Desktop => "Desktop".into(),
            View::Folder(f) => {
                let root = self.sources.iter().find(|s| s.id == f.source_id).map_or("Files", |s| &s.name);
                if f.dir.is_empty() { root.into() } else { f.name().into() }
            }
            View::All => "All photos".into(),
            View::Unsorted => "Not in a collection".into(),
            View::Duplicates => "Possible duplicates".into(),
            View::Collection(id) => self.collections.iter().find(|c| c.id == *id).map(|c| c.name.clone()).unwrap_or_default(),
            View::Thing(id) => self.things.iter().find(|t| t.id == *id).map(|t| t.name.clone()).unwrap_or_default(),
        }
    }

    fn render_topbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let folder = match &self.view {
            View::Folder(f) => Some(f.clone()),
            _ => None,
        };
        let search_active = self.search_focused;
        let search_text = if self.search.is_empty() && !search_active {
            "Search names, cameras, people, collections…".to_string()
        } else {
            self.search.clone()
        };
        let mut chips = div().flex().items_center().gap_1p5().flex_wrap();
        for (i, f) in self.filters.iter().enumerate() {
            chips = chips.child(
                chip(("filter", i), format!("{}  ✕", f.label()), true)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if i < this.filters.len() {
                            this.filters.remove(i);
                            this.requery(cx);
                        }
                    })),
            );
        }
        chips = chips.child(chip("add-filter", "＋ Filter", false).on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
            this.menu = Some(Menu { kind: MenuKind::AddFilter, pos: ev.position() });
            cx.notify();
        })));

        let search = div()
            .id("search")
            .flex()
            .items_center()
            .gap_2()
            .w(px(280.))
            .min_w(px(120.))
            .h(px(30.))
            .px_2p5()
            .rounded(px(R_MD))
            .bg(c::inset())
            .border_1()
            .border_color(if search_active { c::accent_vivid() } else { c::border() })
            .when(search_active, |d| {
                d.shadow(vec![BoxShadow {
                    color: with_alpha(c::accent_vivid(), 0.25).into(),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(3.),
                    inset: false,
                }])
            })
            .cursor_text()
            .on_click(cx.listener(|this, _, _, cx| {
                this.search_focused = true;
                cx.notify();
            }))
            .child(div().text_color(c::subtle_text()).child("⌕"))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(if self.search.is_empty() { c::subtle_text() } else { c::text() })
                    .child(search_text),
            )
            .when(search_active, |d| d.child(div().w(px(1.5)).h(px(15.)).bg(c::accent_text())))
            .when(!search_active && self.search.is_empty(), |d| {
                d.child(div().px_1().rounded(px(R_SM)).border_1().border_color(c::border_strong()).text_size(px(10.5)).text_color(c::subtle_text()).child("/"))
            });

        let toolbar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .p(px(5.))
            .rounded(px(R_LG))
            .bg(c::subtle())
            .border_1()
            .border_color(c::border())
            .shadow(shadow_lg())
            .child(search)
            .child(div().w(px(1.)).h(px(18.)).bg(c::border_strong()))
            .child(div().flex_1().min_w_0().child(chips))
            .child(chip("masonry", if self.masonry == Masonry::Rows { "Rows" } else { "Columns" }, false)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.masonry = if this.masonry == Masonry::Rows { Masonry::Columns } else { Masonry::Rows };
                    this.scroll.set_offset(point(px(0.), px(0.)));
                    cx.notify();
                })))
            .when_some(folder.clone(), |d, f| {
                let parent = f.parent().map(View::Folder).unwrap_or(View::Desktop);
                d.child(chip("folder-up", "↑ Up", false).on_click(cx.listener(move |this, _, _, cx| {
                    this.set_view(parent.clone(), cx);
                })))
                .child(chip("folder-include", "Include folder…", false).on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    this.menu = Some(Menu { kind: MenuKind::LinkFolder(f.clone()), pos: ev.position() });
                    cx.notify();
                })))
            })
            .when_some(self.ephemeral_collection(), |d, id| {
                d.child(chip("keep-col", "Keep this collection", true).on_click(cx.listener(move |this, _, _, cx| {
                    let name = this.view_title();
                    this.open_prompt(PromptKind::KeepCollection(id), "Keep collection as", &name, cx)
                })))
            })
            .child(
                // Segmented zoom control.
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(26.))
                    .p(px(2.))
                    .rounded(px(R_MD))
                    .bg(c::inset())
                    .border_1()
                    .border_color(c::border_muted())
                    .child(seg("zoom-out", "−").on_click(cx.listener(|this, _, _, cx| this.zoom_grid(1. / 1.2, cx))))
                    .child(seg("zoom-in", "+").on_click(cx.listener(|this, _, _, cx| this.zoom_grid(1.2, cx)))),
            )
            .child(
                chip("inspector", "Info", self.show_inspector).on_click(cx.listener(|this, _, _, cx| {
                    this.show_inspector = !this.show_inspector;
                    cx.notify();
                })),
            );

        div()
            .flex()
            .flex_col()
            .gap_3()
            .pl_4()
            .pr_3()
            .pt_3()
            .pb_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(34.))
                    .child(chip("history-back", "←", false).on_click(cx.listener(|this, _, _, cx| this.navigate(false, cx))))
                    .child(chip("history-forward", "→", false).on_click(cx.listener(|this, _, _, cx| this.navigate(true, cx))))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .min_w_0()
                            .child(div().text_size(px(19.)).font_weight(FontWeight::SEMIBOLD).truncate().child(self.view_title()))
                            .when(self.view != View::Desktop, |d| d.child(badge(
                                if self.loading { "…".to_string() } else { format!("{} photos", self.items.len()) },
                                c::text3(),
                                c::subtle(),
                            ))),
                    )
                    .child(div().flex_1())
                    .when(self.view == View::Desktop, |d| d.child(
                        pill("desktop-add", "＋ Add folder", true)
                            .on_click(cx.listener(|this, _, _, cx| this.add_folder(cx))),
                    ))
                    .when(self.view != View::Desktop, |d| d.child(
                        pill("sort", format!("↕  {}", self.sort.label()), false)
                            .on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                                this.menu = Some(Menu { kind: MenuKind::Sort, pos: ev.position() });
                                cx.notify();
                            })),
                    ))
                    .when(self.view != View::Desktop, |d| d.child(
                        pill("spree-here", "Start spree", true).on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                            let q = if this.selection.len() > 1 {
                                Query::new().with(Filter::Ids(this.selected_ids()))
                            } else {
                                this.current_query()
                            };
                            this.menu = Some(Menu { kind: MenuKind::NewSpree(q), pos: ev.position() });
                            cx.notify();
                        })),
                    )),
            )
            .when_some(folder, |d, folder| d.child(self.render_breadcrumbs(&folder, cx)))
            .when(self.view != View::Desktop, |d| d.child(toolbar))
    }

    fn render_breadcrumbs(&self, folder: &FolderRef, cx: &mut Context<Self>) -> Div {
        let source = self.sources.iter().find(|s| s.id == folder.source_id).map_or("Files", |s| &s.name);
        let mut row = div().flex().flex_wrap().items_center().gap_1().px_1()
            .child(chip("desktop-crumb", "Desktop", false).on_click(cx.listener(|this, _, _, cx| {
                this.set_view(View::Desktop, cx);
            })));
        for (i, ancestor) in folder.ancestors().into_iter().chain(std::iter::once(folder.clone())).enumerate() {
            let current = ancestor == *folder;
            let name = if ancestor.dir.is_empty() { source } else { ancestor.name() };
            row = row.child(div().text_color(c::muted()).child("›"))
                .child(chip(("path-crumb", i), name.to_owned(), current)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_view(View::Folder(ancestor.clone()), cx))));
        }
        row
    }

    fn ephemeral_collection(&self) -> Option<i64> {
        match self.view {
            View::Collection(id) => self
                .collections
                .iter()
                .find(|c| c.id == id && c.kind == CollectionKind::Ephemeral)
                .map(|c| c.id),
            _ => None,
        }
    }

    // ------------------------------------------------------------ centre

    fn render_folders(&mut self, width: f32, cx: &mut Context<Self>) -> Div {
        let desktop = self.view == View::Desktop;
        let mut entries = vec![];
        for tree in &self.folders {
            let nodes = match &self.view {
                View::Desktop => {
                    let mut nodes = vec![];
                    for node in &tree.nodes {
                        let folder = tree.folder_ref(node);
                        if (node.dir.is_empty() && node.unsorted > 0) || self.folder_collection(&folder).is_some() {
                            nodes.push(node);
                        }
                    }
                    nodes
                }
                View::Folder(f) if f.source_id == tree.source_id => tree.children(&f.dir, false),
                _ => vec![],
            };
            for node in nodes {
                let folder = tree.folder_ref(node);
                let collection = self.folder_collection(&folder);
                let name = if folder.dir.is_empty() {
                    self.sources.iter().find(|s| s.id == tree.source_id).map_or("Folder", |s| &s.name)
                } else {
                    &node.name
                };
                let unfiled = desktop && collection.is_none();
                entries.push((folder, name.to_owned(), if unfiled { node.unsorted } else { node.total },
                    if unfiled { &node.unsorted_covers } else { &node.covers }, &tree.hashes, collection));
            }
        }
        if desktop {
            entries.sort_by_cached_key(|(_, name, count, _, _, _)| {
                (if self.desktop.by_count { std::cmp::Reverse(*count) } else { std::cmp::Reverse(0) }, name.to_lowercase())
            });
            self.desktop.tiles.clear();
        }
        let mut tiles = div().relative().flex_none().flex().flex_wrap().gap_2();
        let mut height: f32 = 0.;
        let mut represented = std::collections::HashSet::new();
        let has_folders = !entries.is_empty();
        for (index, (folder, name, photos, covers, hashes, collection)) in entries.into_iter().enumerate() {
            represented.extend(collection);
            let tile = desktop.then(|| self.desktop.tile(&folder, index, width));
            if let Some(rect) = tile {
                height = height.max(rect.bottom() + 8.);
                self.desktop.tiles.push((folder.clone(), rect));
            }
            let spread = collection.is_some();
            let mut artwork = div().relative().w(px(108.)).h(px(82.))
                .when(!spread, |d| d
                    .child(div().absolute().left(px(4.)).top(px(13.)).w(px(46.)).h(px(21.)).rounded(px(6.)).bg(rgb(0x677fa8)))
                    .child(div().absolute().left(px(4.)).right(px(4.)).top(px(23.)).bottom(px(6.)).rounded(px(8.)).bg(rgb(0x506b99))));
            for (i, &id) in covers.iter().take(3).enumerate() {
                let image = self.thumbs.get(id).or_else(|| self.thumbs.placeholder(id, hashes.get(&id).map(Vec::as_slice)));
                artwork = artwork.child(
                    div().absolute().left(px(if spread { 3. + i as f32 * 24. } else { 14. + i as f32 * 24. }))
                        .top(px(if spread { 17. - (i % 2) as f32 * 9. } else { 13. - (i % 2) as f32 * 5. }))
                        .w(px(if spread { 53. } else { 36. })).h(px(if spread { 55. } else { 45. }))
                        .rounded(px(4.)).border_2().border_color(rgb(0xe6eefc)).shadow(shadow_xs())
                        .bg(rgb(0x9eb7df)).overflow_hidden()
                        .when_some(image, |d, image| d.child(img(image).size_full().object_fit(ObjectFit::Cover))),
                );
            }
            artwork = artwork.when(!spread, |d| d.child(div().absolute().left_0().right_0().bottom_0().h(px(43.)).rounded(px(8.))
                .border_1().border_color(rgb(0x98b7e7))
                .bg(linear_gradient(180., linear_color_stop(rgb(0x83a6da), 0.), linear_color_stop(rgb(0x5675a7), 1.)))));
            let context = folder.clone();
            let moving = folder.clone();
            let selected = if desktop { self.desktop.selected.contains(&folder) } else { self.selected_folder.as_ref() == Some(&folder) };
            let compact = desktop && self.desktop.compact;
            tiles = tiles.child(
                div().id(SharedString::from(format!("folder:{}:{}", folder.source_id, folder.dir)))
                    .w(px(142.)).p_2().flex().flex_col().items_center().rounded(px(R_MD))
                    .when_some(tile, |d, r| d.absolute().left(px(r.x)).top(px(r.y)).w(px(r.w)).h(px(r.h)))
                    .hover(|d| d.bg(c::tint())).cursor(if desktop { CursorStyle::OpenHand } else { CursorStyle::PointingHand })
                    .when(selected, |d| d.bg(c::accent_subtle()))
                    .child(artwork)
                    .child(div().max_w_full().truncate().child(name))
                    .when(!compact, |d| d.child(div().text_size(px(11.)).text_color(c::text2()).child(format!("{photos} photos"))))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        this.selected_folder = Some(context.clone());
                        this.menu = Some(Menu { kind: MenuKind::LinkFolder(context.clone()), pos: ev.position });
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .when(desktop, |d| d.on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        if ev.click_count >= 2 {
                            this.open_folder(moving.clone(), cx);
                            cx.stop_propagation();
                            return;
                        }
                        this.desktop.begin_move(&moving, ev, this.selected_folder.as_ref());
                        this.selected_folder = Some(moving.clone());
                        this.search_focused = false;
                        cx.stop_propagation();
                        cx.notify();
                    })))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        this.search_focused = false;
                        if !desktop && ev.click_count() >= 2 {
                            this.open_folder(folder.clone(), cx);
                        } else if !desktop {
                            this.selected_folder = Some(folder.clone());
                            this.selection.clear();
                            this.cursor = None;
                            this.detail = None;
                            cx.notify();
                        }
                    })),
            );
        }
        if !desktop {
            return div().flex_none().when(has_folders, |d| d.child(
                div().id("folder-tiles").overflow_y_scroll().max_h(px(190.)).pb_3().child(tiles),
            ));
        }
        let collections = div().flex().flex_wrap().gap_2().p_2().children(self.collections.iter()
            .filter(|col| !represented.contains(&col.id)).map(|col| {
                let id = col.id;
                pill(("desktop-collection", id as u64), col.name.clone(), false)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        this.menu = Some(Menu { kind: MenuKind::Collection(id), pos: ev.position });
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_view(View::Collection(id), cx)))
            }));
        div().relative().size_full().overflow_hidden().rounded(px(R_XL)).bg(c::sunken())
            .when_some(self.desktop.wallpaper.clone(), |d, image| d
                .child(img(image).absolute().inset_0().size_full().object_fit(ObjectFit::Cover))
                .child(div().absolute().inset_0().bg(rgba(0x10152160))))
            .child(div().id("desktop-canvas").size_full().overflow_y_scroll().track_scroll(&self.desktop.scroll)
                .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    this.desktop.begin_selection(ev);
                    this.selected_folder = None;
                    cx.notify();
                }))
                .on_mouse_down(MouseButton::Right, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    this.menu = Some(Menu { kind: MenuKind::Desktop, pos: ev.position });
                    cx.stop_propagation();
                    cx.notify();
                }))
                .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                    if this.desktop.motion(ev) { cx.notify(); }
                }))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if this.desktop.finish() { cx.notify(); }
                }))
                .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if this.desktop.finish() { cx.notify(); }
                }))
                .child(tiles.h(px(height)).when_some(self.desktop.marquee, |d, r| d.child(
                    div().absolute().left(px(r.x)).top(px(r.y)).w(px(r.w)).h(px(r.h))
                        .bg(with_alpha(c::accent_vivid(), 0.18)).border_1().border_color(c::accent_text()),
                )))
                .child(collections)
                .when(!has_folders && !self.loading, |d| d.child(div().px_4().text_color(c::text2())
                    .child("Right-click to refresh, add a folder, or choose a wallpaper."))))
    }

    fn render_center(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let folder_width = (f32::from(window.viewport_size().width) - SIDEBAR_W - 32.).max(1.);
        if self.view == View::Desktop {
            let folders = self.render_folders(folder_width, cx);
            self.pump_thumbs(cx);
            return div().size_full().pl_3().child(folders).into_any_element();
        }
        let folders = self.render_folders(folder_width, cx);
        let offset = -f32::from(self.scroll.offset().y);
        let top = (offset - 200.).max(0.);
        let bottom = offset + f32::from(self.scroll.bounds().size.height).max(900.) + 200.;
        let visible = layout::visible(&self.rects, self.max_tile_height, top, bottom);
        let mut photos = div().relative().flex_none().h(px(self.layout_height)).w_full();
        for &ix in &visible {
            photos = photos.child(self.render_cell(ix, self.rects[ix], cx));
        }
        self.on_visible(&visible, cx);
        div().flex().flex_col().flex_1().min_w_0().h_full().pl_4()
            .child(folders)
            .when(!self.items.is_empty(), |d| d.child(
                div().id("grid").flex_1().min_h_0().overflow_y_scroll().restrict_scroll_to_axis()
                    .track_scroll(&self.scroll).child(photos)
            ))
            .when(self.items.is_empty() && !self.loading && !matches!(self.view, View::Desktop | View::Folder(_)), |d| {
                d.child(self.render_empty(cx))
            })
            .into_any_element()
    }

    fn render_cell(&mut self, ix: usize, rect: Rect, cx: &mut Context<Self>) -> impl IntoElement {
        let g = self.items[ix].clone();
        let selected = self.selection.contains(&g.id);
        let is_cursor = self.cursor == Some(ix);
        let hover = self.hover_photo == Some(g.id);
        let id = g.id;
        let thumb = self.thumbs.get(g.id);
        let placeholder = if thumb.is_none() { self.thumbs.placeholder(g.id, g.thumbhash.as_deref()) } else { None };

        let frame = div()
            .id(("cell", g.id as u64))
            .absolute().left(px(rect.x)).top(px(rect.y))
            .w(px(rect.w)).h(px(rect.h))
            .bg(c::surface())
            .cursor_pointer()
            .border_1()
            .border_color(if is_cursor && !selected { c::overlay_edge() } else { c::border() })
            .when(selected, |d| d.shadow(lens_shadow()))
            .hover(|d| d.border_color(c::border_strong()))
            .on_hover(cx.listener(move |this, active: &bool, window, cx| {
                if *active && this.mode == Mode::Browse && this.peek.is_none() && this.menu.is_none() && this.prompt.is_none() {
                    this.hover_photo = Some(id);
                    this.hover_timer = Some(cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_millis(650)).await;
                        let _ = this.update_in(cx, |this, window, cx| {
                            if this.hover_photo == Some(id) && this.mode == Mode::Browse && this.menu.is_none() && this.prompt.is_none() {
                                this.peek = Some((id, window.mouse_position()));
                                this.fetch_viewer(id, false, cx);
                                cx.notify();
                            }
                        });
                    }));
                    cx.notify();
                } else if !*active && this.hover_photo == Some(id) {
                    this.hover_photo = None;
                    this.hover_timer = None;
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                if !this.selection.contains(&id) {
                    this.click_item(ix, Modifiers::default(), 1, cx);
                }
                this.menu = Some(Menu { kind: MenuKind::AddToCollection(this.selected_ids()), pos: ev.position });
                cx.stop_propagation();
                cx.notify();
            }))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                this.click_item(ix, ev.modifiers(), ev.click_count(), cx)
            }));

        let photo = |image: std::sync::Arc<RenderImage>, fit| {
            let clip = div().absolute().inset_0().overflow_hidden()
                .child(img(image).size_full().object_fit(fit));
            if hover {
                clip.with_animation(("hover-photo", id as u64), Animation::new(std::time::Duration::from_millis(110)), move |d, t| {
                    let edge = px(-(rect.w.min(rect.h) * 0.055).clamp(6., 18.) * t);
                    d.top(edge).left(edge).right(edge).bottom(edge)
                }).into_any_element()
            } else {
                clip.into_any_element()
            }
        };
        let frame = match (thumb, placeholder) {
            (Some(t), _) => frame.child(photo(t, ObjectFit::Contain)),
            (None, Some(p)) => frame.child(photo(p, ObjectFit::Cover)),
            (None, None) => frame.child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(c::subtle_text())
                    .text_size(px(11.))
                    .child(if g.stage == IndexStage::Failed { "can't read" } else { "" }),
            ),
        };

        // Overlays: rating, label, RAW badge.
        let mut badges = div().absolute().bottom(px(6.)).left(px(6.)).right(px(6.)).flex().items_center().gap_1();
        if g.rating > 0 {
            badges = badges.child(
                overlay_badge().text_color(c::star()).child("★".repeat(g.rating as usize)),
            );
        }
        badges = badges.child(div().flex_1());
        if g.color_label != ColorLabel::None {
            badges = badges.child(dot(rgb(g.color_label.hex()), 9.));
        }
        if g.kind == AssetKind::Raw {
            badges = badges.child(
                overlay_badge().text_color(c::text2()).child(if g.paired { "RAW+J" } else { "RAW" }),
            );
        }
        frame.child(badges)
    }

    fn render_empty(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let first_run = self.sources.is_empty();
        div().flex_1().h_full().flex().items_center().justify_center().child(
            card()
                .w(px(420.))
                .p_8()
                .flex()
                .flex_col()
                .items_center()
                .gap_3()
                .rounded(px(R_XL))
                .shadow(soft_shadow())
                .when(first_run, |d| d.child(
                    shoebox_mark(64.).with_animation(
                        "welcome-mark",
                        Animation::new(std::time::Duration::from_millis(360)).with_easing(settle),
                        |mark, t| mark.top(px(12. * (1. - t))),
                    ),
                ))
                .when(!first_run, |d| d.child(
                    div()
                        .size(px(56.))
                        .rounded(px(R_LG))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(c::accent_subtle())
                        .border_1()
                        .border_color(c::accent_border())
                        .text_color(c::accent_text())
                        .text_size(px(26.))
                        .child("∅"),
                ))
                .child(div().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).child(if first_run {
                    "Welcome to Shoebox"
                } else {
                    "Nothing here yet"
                }))
                .child(div().text_color(c::muted()).text_center().child(if first_run {
                    "Add a folder or your camera's card. Photos stay where they are; Shoebox only indexes them."
                } else {
                    "No photos match. Try removing a filter."
                }))
                .when(first_run, |d| {
                    d.child(pill("empty-add", "＋  Add a folder", true).on_click(cx.listener(|this, _, _, cx| this.add_folder(cx))))
                })
                .when(!first_run && (!self.filters.is_empty() || !self.search.is_empty()), |d| {
                    d.child(pill("clear-filters", "Clear filters", false).on_click(cx.listener(|this, _, _, cx| {
                        this.filters.clear();
                        this.search.clear();
                        this.requery(cx);
                    })))
                }),
        )
    }

    // ------------------------------------------------------------ status bar

    fn render_status(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let s = &self.stats;
        let pending = s.pending_metadata + s.pending_thumbs;
        let scanning: usize = self.scanning.values().sum();
        let busy = pending > 0 || !self.scanning.is_empty();
        let text = if !self.scanning.is_empty() {
            format!("Scanning… {scanning} files found")
        } else if self.paused && pending > 0 {
            format!("Paused · {pending} photos waiting")
        } else if s.pending_metadata > 0 {
            format!("Reading metadata · {} left", s.pending_metadata)
        } else if s.pending_thumbs > 0 {
            format!("Making thumbnails · {} left", s.pending_thumbs)
        } else if s.total > 0 {
            format!("All {} photos indexed", s.total)
        } else {
            "Ready".into()
        };
        let done = s.total.saturating_sub(pending) as f32 / s.total.max(1) as f32;
        let sel = self.selection.len();
        div()
            .flex()
            .items_center()
            .gap_3()
            .h(px(STATUS_H))
            .px_4()
            .text_size(px(11.5))
            .text_color(c::subtle_text())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pl_1()
                    .pr_3()
                    .h(px(26.))
                    .rounded(px(PILL))
                    .bg(c::surface())
                    .border_1()
                    .border_color(c::border())
                    .shadow(shadow_xs())
                    .text_color(c::text3())
                    .font_weight(FontWeight::MEDIUM)
                    .child(status_dot(if self.paused && pending > 0 { c::warning() } else if busy { c::accent_vivid() } else { c::green() }))
                    .child(text)
                    .when(busy, |d| d.child(div().w(px(80.)).child(progress_bar(done, c::accent_vivid())))),
            )
            .when(pending > 0, |d| {
                d.child(chip("pause", if self.paused { "Resume" } else { "Pause" }, false).on_click(cx.listener(|this, _, _, cx| {
                    this.paused = !this.paused;
                    this.indexer.send(shoebox_index::Command::SetPaused(this.paused));
                    cx.notify();
                })))
            })
            .when(s.failed > 0, |d| {
                d.child(chip("retry", format!("{} unreadable · retry", s.failed), false).on_click(cx.listener(|this, _, _, cx| {
                    this.indexer.send(shoebox_index::Command::RetryFailed);
                    cx.notify();
                })))
            })
            .child(div().flex_1())
            .when(sel > 1, |d| d.child(format!("{sel} selected")))
            .child(format!(
                "{} · {}/{} sources online · thumbs {} MB",
                self.paths.device_name,
                self.online.len(),
                self.sources.iter().filter(|s| s.device_id == self.paths.device_id).count(),
                self.thumbs.mem_mb()
            ))
    }
}

pub fn progress_bar(pct: f32, color: Rgba) -> Div {
    div()
        .h(px(5.))
        .w_full()
        .rounded(px(PILL))
        .bg(c::emphasis())
        .child(div().h_full().w(relative(pct.clamp(0., 1.))).rounded(px(PILL)).bg(color))
}

pub fn empty_hint(text: &'static str) -> Div {
    div().px_2p5().py_1().text_size(px(11.5)).text_color(c::faint()).child(text)
}

fn render_toast(msg: String) -> impl IntoElement {
    div().absolute().bottom(px(52.)).left_0().right_0().flex().justify_center().child(
        div()
            .px_4()
            .py_2()
            .rounded(px(PILL))
            .bg(c::overlay())
            .border_1()
            .border_color(c::overlay_edge())
            .shadow(soft_shadow())
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .child(msg),
    )
}

/// Badge drawn over a photo: dark glass with a hairline.
fn overlay_badge() -> Div {
    div()
        .flex_none()
        .px_1p5()
        .rounded(px(R_SM))
        .bg(c::scrim())
        .border_1()
        .border_color(c::border_strong())
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
}

/// One segment of a segmented control.
fn seg(id: &'static str, text: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(24.))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(R_SM))
        .text_color(c::muted())
        .cursor_pointer()
        .hover(|s| s.bg(c::tint()).text_color(c::text()))
        .child(text)
}
