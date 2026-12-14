//! Root layout, sidebar, top bar, the photo grid and the status bar.

use crate::app::*;
use crate::app::{Menu, View};
use crate::theme::{self, c, *};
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

        // Fit as many columns of ~`cell` as possible, then stretch cells to fill the row.
        let viewport = window.viewport_size();
        let mut grid_w = f32::from(viewport.width) - SIDEBAR_W - 16. - 12. - 10.;
        if self.show_inspector && self.view != View::Suggestions {
            grid_w -= INSPECTOR_W + 12.;
        }
        self.cols = (((grid_w + 8.) / (self.cell + 8.)).floor() as usize).max(1);
        self.cell_px = ((grid_w - 8. * (self.cols as f32 - 1.)) / self.cols as f32).floor().max(64.);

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
                    .child(self.render_center(cx))
                    .when(self.show_inspector && self.view != View::Suggestions, |d| {
                        d.child(self.render_inspector(cx))
                    }),
            )
            .child(self.render_status(cx));

        div()
            .id("root")
            .key_context("Shoebox")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.on_key(ev, window, cx)))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(c::canvas())
            .font_family(FONT)
            .text_color(c::text())
            .text_size(px(13.))
            .when(cfg!(any(target_os = "macos", windows)), |d| {
                let title = match self.mode {
                    Mode::Browse => self.view_title(),
                    Mode::Viewer => "Photo viewer".into(),
                    Mode::Spree(_) => self.spree.as_ref()
                        .map_or_else(|| "Spree".into(), |s| s.spree.name.clone()),
                };
                let browsing = self.mode == Mode::Browse && self.prompt.is_none();
                d.child(render_titlebar(window, title, browsing.then(|| self.library_actions(cx, true))))
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_sidebar(cx))
                    .child(main)
                    .when(self.mode == Mode::Viewer, |d| d.child(self.render_viewer(window, cx)))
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
const TITLEBAR_HEIGHT: f32 = 42.;

fn render_titlebar(_window: &Window, title: String, actions: Option<Div>) -> Div {
    let drag = div()
        .id("titlebar-drag")
        .flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .items_center()
        .px_3()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(c::text2())
        .child(div().min_w_0().truncate().child(title));
    #[cfg(target_os = "macos")]
    let drag = drag.on_mouse_down(MouseButton::Left, |event, window, _| {
        if event.click_count == 2 {
            window.titlebar_double_click();
        } else {
            window.start_window_move();
        }
    });
    #[cfg(windows)]
    let drag = drag.window_control_area(WindowControlArea::Drag);

    let bar = div().flex().flex_none().h(px(TITLEBAR_HEIGHT)).items_center()
        .bg(c::overlay()).border_b_1().border_color(c::border());
    #[cfg(target_os = "macos")]
    let bar = bar.child(div().w(px(82.)).flex_none());
    // Keep interactive controls outside the native drag region.
    let bar = bar.child(drag).when_some(actions, |d, actions| d.child(actions.mr_3()));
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
                            "add-shoot" => {
                                let ids = this.selected_ids();
                                this.open_prompt(PromptKind::NewShoot { assets: ids }, "New shoot", "", cx)
                            }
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
            .child(nav(self, "nav-all", "▦", "All photos", Some(s.total), View::All, cx))
            .child(nav(self, "nav-unsorted", "◌", "Not in a shoot", Some(s.unsorted), View::Unsorted, cx))
            .child(nav(self, "nav-picks", "⚑", "Picks", Some(s.picks), View::Picks, cx))
            .child(nav(self, "nav-rejects", "✕", "Rejects", Some(s.rejects), View::Rejects, cx))
            .child(nav(self, "nav-dupes", "⧉", "Possible duplicates", None, View::Duplicates, cx))
            .child(nav(self, "nav-suggest", "✦", "Suggested shoots", None, View::Suggestions, cx));

        // Shoots, with expandable sections.
        list = list.child(self.section_header("add-shoot", "Shoots", Some("+"), cx));
        if self.shoots.is_empty() {
            list = list.child(empty_hint("Group photos into shoots. Try “Suggested shoots”."));
        }
        for sh in &self.shoots {
            let id = sh.id;
            let open = self.expanded.contains(&id);
            let active = matches!(&v, View::Shoot { id: i, section: None } if *i == id);
            let caret = if sh.sections.is_empty() { "▪" } else if open { "▾" } else { "▸" };
            list = list.child(
                self.nav_item(("shoot", id as u64), caret, sh.name.clone(), Some(sh.count as u64), active)
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        if ev.is_right_click() {
                            this.menu = Some(Menu { kind: MenuKind::Shoot(id), pos: ev.position() });
                            cx.notify();
                            return;
                        }
                        if !this.expanded.insert(id) && matches!(this.view, View::Shoot { id: i, section: None } if i == id) {
                            this.expanded.remove(&id);
                        }
                        this.set_view(View::Shoot { id, section: None }, cx)
                    })),
            );
            if open && !sh.sections.is_empty() {
                let mut tree = div().flex().flex_col().ml(px(17.)).pl_2().border_l_1().border_color(c::border_tint());
                for sec in &sh.sections {
                    let sid = sec.id;
                    let active = matches!(&v, View::Shoot { section: Some(x), .. } if *x == sid);
                    tree = tree.child(
                        self.nav_item(("section", sid as u64), "·", sec.name.clone(), Some(sec.count as u64), active)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_view(View::Shoot { id, section: Some(sid) }, cx)
                            })),
                    );
                }
                list = list.child(tree);
            }
        }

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
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        if ev.is_right_click() {
                            this.menu = Some(Menu { kind: MenuKind::Spree(id), pos: ev.position() });
                            cx.notify();
                        } else {
                            this.open_spree(id, cx)
                        }
                    }))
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
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        if ev.is_right_click() {
                            this.menu = Some(Menu { kind: MenuKind::Collection(id), pos: ev.position() });
                            cx.notify();
                        } else {
                            this.set_view(View::Collection(id), cx)
                        }
                    })),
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
        list = list.child(self.section_header("add-source", "Sources", Some("+"), cx));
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
            let active = v == View::Source(src.id.clone());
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
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        if ev.is_right_click() {
                            this.menu = Some(Menu { kind: MenuKind::Source(id2.clone()), pos: ev.position() });
                            cx.notify();
                        } else {
                            this.set_view(View::Source(id2.clone()), cx)
                        }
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

        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(SIDEBAR_W))
            .h_full()
            .bg(c::sunken())
            .border_r_1()
            .border_color(c::border())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .h(px(TOPBAR_H))
                    .px_4()
                    .child(shoebox_mark(36.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(c::text()).child("Shoebox"))
                            .child(div().text_size(px(11.)).text_color(c::muted()).child("Your photo library")),
                    ),
            )
            .child(list)
            .child(
                div().flex_none().mx_3().mb_3().child(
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
                ),
            )
    }

    // ------------------------------------------------------------ top bar

    pub fn view_title(&self) -> String {
        match &self.view {
            View::All => "All photos".into(),
            View::Unsorted => "Not in a shoot".into(),
            View::Picks => "Picks".into(),
            View::Rejects => "Rejects".into(),
            View::Duplicates => "Possible duplicates".into(),
            View::Suggestions => "Suggested shoots".into(),
            View::Shoot { id, section } => {
                let sh = self.shoots.iter().find(|s| s.id == *id);
                let name = sh.map(|s| s.name.clone()).unwrap_or_default();
                match section.and_then(|sec| sh?.sections.iter().find(|x| x.id == sec)) {
                    Some(sec) => format!("{name} › {}", sec.name),
                    None => name,
                }
            }
            View::Collection(id) => self.collections.iter().find(|c| c.id == *id).map(|c| c.name.clone()).unwrap_or_default(),
            View::Thing(id) => self.things.iter().find(|t| t.id == *id).map(|t| t.name.clone()).unwrap_or_default(),
            View::Source(id) => self.sources.iter().find(|s| s.id == *id).map(|s| s.name.clone()).unwrap_or_default(),
        }
    }

    fn render_topbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let search_active = self.search_focused;
        let search_text = if self.search.is_empty() && !search_active {
            "Search names, cameras, people, shoots…".to_string()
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

        let shoot_actions = if let View::Shoot { id, .. } = self.view.clone() {
            Some(id)
        } else {
            None
        };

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
            .when_some(shoot_actions, |d, id| {
                d.child(chip("new-section", "＋ Section", false).on_click(cx.listener(move |this, _, _, cx| {
                    let assets = if this.selection.is_empty() { vec![] } else { this.selected_ids() };
                    this.open_prompt(PromptKind::NewSection { shoot: id, assets }, "New section", "", cx)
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
            .when(!cfg!(any(target_os = "macos", windows)), |bar| bar.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(34.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .min_w_0()
                            .child(div().text_size(px(19.)).font_weight(FontWeight::SEMIBOLD).truncate().child(self.view_title()))
                            .child(badge(
                                if self.loading { "…".to_string() } else { format!("{} photos", self.items.len()) },
                                c::text3(),
                                c::subtle(),
                            )),
                    )
                    .child(div().flex_1())
                    .child(self.library_actions(cx, false)),
            ))
            .child(toolbar)
    }

    fn library_actions(&self, cx: &mut Context<Self>, in_titlebar: bool) -> Div {
        let menu_pos = move |event: &ClickEvent| {
            let mut pos = event.position();
            if in_titlebar {
                pos.y = px(TITLEBAR_HEIGHT + 4.);
            }
            pos
        };
        div().flex().flex_none().items_center().gap_2()
            .when(in_titlebar, |d| d.child(badge(
                if self.loading { "…".into() } else { format!("{} photos", self.items.len()) },
                c::text3(), c::subtle(),
            )))
            .child(
                pill("sort", format!("↕  {}", self.sort.label()), false)
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        this.menu = Some(Menu { kind: MenuKind::Sort, pos: menu_pos(ev) });
                        cx.notify();
                    })),
            )
            .child(
                pill("spree-here", "Start spree", true).on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    let q = if this.selection.len() > 1 {
                        Query::new().with(Filter::Ids(this.selected_ids()))
                    } else {
                        this.current_query()
                    };
                    this.menu = Some(Menu { kind: MenuKind::NewSpree(q), pos: menu_pos(ev) });
                    cx.notify();
                })),
            )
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

    fn render_center(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.view == View::Suggestions {
            return self.render_suggestions(cx).into_any_element();
        }
        if self.items.is_empty() && !self.loading {
            return self.render_empty(cx).into_any_element();
        }
        let rows = self.items.len().div_ceil(self.cols.max(1));
        let cell = self.cell_px;
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .pl_4()
            .child(
                uniform_list(
                    "grid",
                    rows,
                    cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                        let cols = this.cols.max(1);
                        let mut out = Vec::with_capacity(range.len());
                        for row in range.clone() {
                            let mut r = div().flex().gap(px(8.)).pb(px(8.)).h(px(cell + 8.));
                            for col in 0..cols {
                                let ix = row * cols + col;
                                if ix >= this.items.len() {
                                    break;
                                }
                                r = r.child(this.render_cell(ix, cx));
                            }
                            out.push(r);
                        }
                        this.on_visible(range, cx);
                        out
                    }),
                )
                .track_scroll(&self.scroll)
                .size_full(),
            )
            .into_any_element()
    }

    fn render_cell(&mut self, ix: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let g = self.items[ix].clone();
        let selected = self.selection.contains(&g.id);
        let is_cursor = self.cursor == Some(ix);
        let thumb = self.thumbs.get(g.id);
        let placeholder = if thumb.is_none() { self.thumbs.placeholder(g.id, g.thumbhash.as_deref()) } else { None };
        let cell = self.cell_px;

        let mut frame = div()
            .id(("cell", g.id as u64))
            .relative()
            .flex_none()
            .size(px(cell))
            .rounded(px(R_LG))
            .bg(c::surface())
            .cursor_pointer()
            .border_1()
            .border_color(if is_cursor && !selected { c::overlay_edge() } else { c::border() })
            .when(selected, |d| d.shadow(lens_shadow()))
            .hover(|d| d.border_color(c::border_strong()))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if ev.is_right_click() {
                    if !this.selection.contains(&g.id) {
                        this.click_item(ix, Modifiers::default(), 1, cx);
                    }
                    let ids = this.selected_ids();
                    this.menu = Some(Menu { kind: MenuKind::AddToCollection(ids), pos: ev.position() });
                    cx.notify();
                } else {
                    this.click_item(ix, ev.modifiers(), ev.click_count(), cx)
                }
            }));

        let clip = div().absolute().inset_0().rounded(px(R_LG - 1.)).overflow_hidden();
        frame = match (thumb, placeholder) {
            (Some(t), _) => frame.child(clip.child(img(ImageSource::Render(t)).size_full().object_fit(ObjectFit::Contain))),
            (None, Some(p)) => frame.child(clip.child(img(ImageSource::Render(p)).size_full().object_fit(ObjectFit::Cover))),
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

        // Overlays: rating, flag, label, RAW badge.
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
        frame = frame.child(badges);
        match g.flag {
            Flag::Pick => {
                frame = frame.child(
                    overlay_badge().absolute().top(px(6.)).left(px(6.)).bg(c::green_subtle()).border_color(with_alpha(c::green_text(), 0.3)).text_color(c::green_text()).child("⚑ Pick"),
                )
            }
            Flag::Reject => {
                frame = frame
                    .child(div().absolute().inset_0().rounded(px(R_LG - 1.)).bg(rgba(0x111620b8)))
                    .child(overlay_badge().absolute().top(px(6.)).left(px(6.)).bg(c::red_subtle()).border_color(with_alpha(c::red_text(), 0.3)).text_color(c::red_text()).child("✕ Reject"))
            }
            Flag::None => {}
        }
        frame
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

    fn render_suggestions(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = div().id("suggestions").flex().flex_col().gap_3().px_4().pb_6().size_full().overflow_y_scroll();
        if self.suggestions.is_empty() {
            list = list.child(empty_hint("No suggestions: every dated photo is already in a shoot (or still indexing)."));
        }
        for (i, s) in self.suggestions.clone().into_iter().enumerate() {
            let ids = s.asset_ids.clone();
            let name = theme::fmt_date(s.start);
            let mut strip = div().flex().gap_1p5().overflow_hidden();
            let step = (s.asset_ids.len() / 8).max(1);
            for id in s.asset_ids.iter().step_by(step).take(8) {
                let gi = self.cat.grid_items(&[*id]).ok().and_then(|v| v.into_iter().next());
                let t = self.thumbs.get(*id).or_else(|| gi.and_then(|g| self.thumbs.placeholder(*id, g.thumbhash.as_deref())));
                strip = strip.child(
                    div().size(px(84.)).flex_none().rounded(px(R_MD)).overflow_hidden().bg(c::subtle()).border_1().border_color(c::border()).when_some(t, |d, t| {
                        d.child(img(ImageSource::Render(t)).size_full().object_fit(ObjectFit::Cover))
                    }),
                );
            }
            let dur_min = (s.end - s.start) / 60_000;
            list = list.child(
                card().flex_none()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(theme::fmt_time(s.start)))
                                    .child(div().text_color(c::muted()).text_size(px(12.)).child(format!(
                                        "{} photos · {} · {}",
                                        s.asset_ids.len(),
                                        if dur_min > 90 { format!("{:.1} h", dur_min as f64 / 60.) } else { format!("{dur_min} min") },
                                        s.cameras.join(", ")
                                    ))),
                            )
                            .child(div().flex_1())
                            .child(pill(("sug-view", i), "View", false).on_click(cx.listener({
                                let ids = ids.clone();
                                move |this, _, _, cx| {
                                    this.filters = vec![Filter::Ids(ids.clone())];
                                    this.set_view(View::All, cx);
                                }
                            })))
                            .child(pill(("sug-make", i), "Make shoot", true).on_click(cx.listener(move |this, _, _, cx| {
                                this.open_prompt(PromptKind::NewShoot { assets: ids.clone() }, "Name this shoot", &name, cx)
                            }))),
                    )
                    .child(strip),
            );
        }
        self.pump_thumbs(cx);
        div().flex_1().min_w_0().h_full().child(list)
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
