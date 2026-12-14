//! Inspector, full-screen viewer, spree mode, popover menus and the text prompt.

use crate::app::*;
use crate::app::{Menu, View};
use crate::theme::{self, c, *};
use crate::ui_main::progress_bar;
use gpui::{prelude::*, *};
use shoebox_core::*;
use std::sync::Arc;

impl ShoeboxApp {
    // ------------------------------------------------------------ inspector

    pub fn render_inspector(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = div().id("inspector").flex().flex_col().gap_3().p_3().size_full().overflow_y_scroll();
        if let Some(peek) = self.peek.as_ref().filter(|peek| {
            self.mode == Mode::Browse && self.menu.is_none() && self.prompt.is_none() && self.index_of.contains_key(&peek.id)
        }) {
            let (id, detail) = (peek.id, peek.detail.clone());
            let histogram = self.inspector_histogram_for(id, cx);
            body = body.child(section("Preview histogram", histogram.unwrap_or_else(|| {
                div().p_3().text_color(c::muted()).child("No image data yet")
            })));
            body = if let Some(detail) = detail {
                body.child(self.render_photo_metadata(&detail, false, cx))
            } else {
                body.child(div().p_3().text_color(c::muted()).child("Loading photo details…"))
            };
            return card().w(px(INSPECTOR_W)).flex_none().h_full().mb_1().overflow_hidden().child(body);
        }
        let sel = self.selection.len();
        let Some(d) = self.detail.as_ref().filter(|d| self.mode == Mode::Viewer && Some(d.id) == self.cursor_id()).cloned() else {
            return card()
                .w(px(INSPECTOR_W))
                .flex_none()
                .h_full()
                .mb_1()
                .overflow_hidden()
                .child(body.child(self.render_inspector_context()));
        };
        let ids = self.selected_ids();

        let histogram = self.inspector_histogram_for(d.id, cx);
        body = body.child(section("Histogram", histogram.unwrap_or_else(|| {
            div().p_3().text_color(c::muted()).child("No image data yet")
        })));
        if sel > 1 {
            body = body.child(div().text_color(c::accent()).font_weight(FontWeight::MEDIUM).child(format!("{sel} photos selected: actions apply to all")));
        }
        if !d.palette.is_empty() {
            let mut row = div().flex_none().flex().gap_1().h(px(18.));
            for (i, hexs) in d.palette.iter().enumerate() {
                let h = d.hue;
                let colour = hex(hexs);
                row = row.child(
                    div()
                        .id(("pal", i))
                        .flex_1()
                        .h_full()
                        .rounded(px(R_SM))
                        .bg(colour)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            // Filter by the photo's dominant hue (or monochrome).
                            this.filters.retain(|f| !matches!(f, Filter::Hue { .. } | Filter::Monochrome));
                            this.filters.push(match h {
                                Some(h) => Filter::Hue { hue: h, tolerance: 20. },
                                None => Filter::Monochrome,
                            });
                            this.requery(cx);
                        })),
                );
            }
            body = body.child(row);
        }

        // Rating and labels.
        let mut stars = div().flex().items_center().gap_0p5();
        for r in 1..=5u8 {
            stars = stars.child(
                div()
                    .id(("star", r as u64))
                    .px_0p5()
                    .text_size(px(18.))
                    .cursor_pointer()
                    .text_color(if r <= d.rating { c::star() } else { c::muted() })
                    .hover(|s| s.text_color(c::star()))
                    .child(if r <= d.rating { "★" } else { "☆" })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let cur = this.detail.as_ref().map(|d| d.rating).unwrap_or(0);
                        this.rate(if cur == r { 0 } else { r }, cx)
                    })),
            );
        }
        let mut labels = div().flex().gap_1p5();
        for l in [ColorLabel::Red, ColorLabel::Yellow, ColorLabel::Green, ColorLabel::Blue, ColorLabel::Purple] {
            labels = labels.child(
                div()
                    .id(("label", l.to_i64() as u64))
                    .size(px(16.))
                    .rounded(px(PILL))
                    .bg(rgb(l.hex()))
                    .cursor_pointer()
                    .when(d.color_label == l, |s| s.border_2().border_color(c::text()))
                    .when(d.color_label != l, |s| s.opacity(0.55))
                    .on_click(cx.listener(move |this, _, _, cx| this.label(l, cx))),
            );
        }
        body = body.child(
            card()
                .flex_none()
                .p_3()
                .flex()
                .flex_col()
                .gap_2p5()
                .child(div().flex().items_center().justify_between().child(stars).child(labels)),
        );

        body = body.child(self.render_photo_metadata(&d, true, cx));

        // Organisation.
        let mut org = div().p_3().flex().flex_col().gap_2().child(label("People & things"));
        let mut thing_chips = div().flex().flex_wrap().gap_1p5();
        for t in &d.things {
            let tid = t.id;
            let ids = ids.clone();
            thing_chips = thing_chips.child(chip(("tag", tid as u64), format!("{}  ✕", t.name), true).on_click(cx.listener(move |this, _, _, cx| {
                let _ = this.cat.untag(&ids, tid);
                this.reload_sidebar();
                this.refresh_detail();
                cx.notify();
            })));
        }
        let ids3 = ids.clone();
        thing_chips = thing_chips.child(chip("add-tag", "＋ Tag", false).on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
            this.menu = Some(Menu { kind: MenuKind::Tag(ids3.clone()), pos: ev.position() });
            cx.notify();
        })));
        org = org.child(thing_chips).child(label("Collections"));
        let mut col_chips = div().flex().flex_wrap().gap_1p5();
        for (cid, name) in &d.collections {
            let cid = *cid;
            col_chips = col_chips.child(chip(("in-col", cid as u64), name.clone(), true).on_click(cx.listener(move |this, _, _, cx| {
                this.set_view(View::Collection(cid), cx)
            })));
        }
        let ids4 = ids.clone();
        col_chips = col_chips.child(chip("add-col-i", "＋ Collection", false).on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
            this.menu = Some(Menu { kind: MenuKind::AddToCollection(ids4.clone()), pos: ev.position() });
            cx.notify();
        })));
        body = body.child(section("Organisation", org.child(col_chips)));

        // Files.
        let mut files = div().p_3().flex().flex_col().gap_1p5();
        for f in &d.files {
            let online = self.online.contains(&f.source_id);
            let path = std::path::PathBuf::from(&f.abs_path);
            files = files.child(
                div()
                    .id(SharedString::from(format!("file-{}", f.file_id)))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(|s| s.text_color(c::text()))
                    .text_color(c::text2())
                    .on_click(cx.listener(move |_, _, _, cx| cx.reveal_path(&path)))
                    .child(dot(if online { c::green() } else { c::muted() }, 6.))
                    .child(div().flex_1().min_w_0().text_size(px(11.5)).truncate().child(f.rel_path.clone())),
            );
        }
        body = body.child(section("Files", files));

        card().w(px(INSPECTOR_W)).flex_none().h_full().mb_1().overflow_hidden().child(body)
    }

    fn render_photo_metadata(&self, d: &AssetDetail, interactive: bool, cx: &mut Context<Self>) -> Div {
        // Camera stats.
        let mut grid = div().flex().flex_wrap().gap_1p5();
        if let Some(v) = d.iso {
            grid = grid.child(stat("ISO", v.to_string()));
        }
        if let Some(v) = d.aperture {
            grid = grid.child(stat("Aperture", format!("f/{v:.1}").replace(".0", "")));
        }
        if let Some(v) = d.shutter {
            grid = grid.child(stat("Shutter", theme::fmt_shutter(v)));
        }
        if let Some(v) = d.focal_length {
            grid = grid.child(stat("Focal", format!("{v:.0} mm")));
        }
        if let (Some(w), Some(h)) = (d.width, d.height) {
            grid = grid.child(stat("Size", format!("{w}×{h}")));
        }
        grid = grid.child(stat("File", theme::fmt_bytes(d.file_size)));
        let mut info = div().p_3().flex().flex_col().gap_2();
        if let Some(t) = d.taken_at {
            info = info.child(div().font_weight(FontWeight::MEDIUM).child(theme::fmt_time(t)));
        }
        let cam = d.camera_model.clone().unwrap_or_else(|| "Unknown camera".into());
        info = info.when_some(d.files.first(), |d, file| {
            d.child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(file.file_name.clone()))
        });
        info = if interactive {
            info.child(self.filter_link("cam-link", cam, d.camera_model.clone().map(Filter::Camera), cx))
                .when_some(d.lens.clone(), |i, lens| i.child(self.filter_link("lens-link", lens.clone(), Some(Filter::Lens(lens)), cx)))
        } else {
            info.child(cam).when_some(d.lens.clone(), |i, lens| i.child(div().text_color(c::muted()).child(lens)))
        };
        info = info.child(grid.child(stat("Format", d.kind.label())));
        if let Some((lat, lon)) = d.gps {
            info = info.child(div().text_size(px(11.5)).text_color(c::muted()).child(format!("⌖ {lat:.4}, {lon:.4}")));
        }
        section("Photo details", info)
    }

    fn render_inspector_context(&self) -> Div {
        let folder = self.selected_folder.as_ref().or_else(|| match &self.view {
            View::Folder(folder) => Some(folder),
            _ => None,
        });
        if let Some(folder) = folder {
            if let Some(source) = self.sources.iter().find(|source| source.id == folder.source_id) {
                let tree = self.folders.iter().find(|tree| tree.source_id == source.id);
                let node = tree.and_then(|tree| tree.get(&folder.dir));
                let path = std::path::Path::new(&source.root_path).join(&folder.dir);
                let mut children = div().flex().flex_col().gap_1();
                if let Some(tree) = tree {
                    let subfolders = tree.children(&folder.dir, false);
                    if !subfolders.is_empty() {
                        children = children.child(label("Subfolders"));
                        for child in subfolders.iter().take(6) {
                            children = children.child(div().flex().justify_between().gap_2()
                                .child(div().min_w_0().truncate().child(child.name.clone()))
                                .child(div().text_color(c::muted()).child(child.total.to_string())));
                        }
                        if subfolders.len() > 6 {
                            children = children.child(div().text_color(c::muted()).child(format!("+{} more", subfolders.len() - 6)));
                        }
                    }
                }
                return section("Folder", div().p_3().flex().flex_col().gap_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD)
                        .child(if folder.dir.is_empty() { source.name.clone() } else { folder.name().to_owned() }))
                    .child(div().text_size(px(11.)).truncate().text_color(c::muted()).child(path.display().to_string()))
                    .child(div().flex().items_center().gap_2()
                        .child(status_dot(if self.online.contains(&source.id) { c::green() } else { c::faint() }))
                        .child(if self.online.contains(&source.id) { "Available on this device" } else { "Source offline" }))
                    .when_some(node, |d, node| d.child(div().flex().flex_wrap().gap_2()
                        .child(stat("Direct photos", node.direct.to_string()))
                        .child(stat("Only in subfolders", node.total.saturating_sub(node.direct).to_string()))
                        .child(stat("Unfiled", node.unsorted.to_string()))))
                    .child(children)
                    .when(matches!(&self.view, View::Folder(active) if active == folder),
                        |d| d.child(self.render_view_summary())));
            }
        }
        if let View::Collection(id) = self.view {
            if let Some(collection) = self.collections.iter().find(|collection| collection.id == id) {
                let count = if collection.kind == CollectionKind::Smart { self.items.len() } else { collection.count as usize };
                let mut includes = div().flex().flex_col().gap_1();
                let mut links = self.collection_links.iter().filter(|link| link.collection_id == id).peekable();
                if links.peek().is_some() {
                    includes = includes.child(label("Includes"));
                    for link in links.by_ref().take(8) {
                        let (kind, name) = match &link.target {
                            LinkTarget::Folder(folder) => {
                                let source = self.sources.iter().find(|s| s.id == folder.source_id).map_or("Source", |s| &s.name);
                                ("Folder", if folder.dir.is_empty() { source.to_owned() } else { format!("{source} / {}", folder.dir) })
                            }
                            LinkTarget::Collection(child) => ("Collection", self.collections.iter()
                                .find(|c| c.id == *child).map_or_else(|| "Unavailable collection".into(), |c| c.name.clone())),
                        };
                        includes = includes.child(div().flex().flex_col()
                            .child(div().text_size(px(10.)).text_color(c::muted()).child(kind))
                            .child(div().truncate().child(name)));
                    }
                    let remaining = links.count();
                    if remaining > 0 {
                        includes = includes.child(div().text_color(c::muted()).child(format!("+{remaining} more")));
                    }
                }
                return section("Collection", div().p_3().flex().flex_col().gap_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(collection.name.clone()))
                    .child(div().text_size(px(11.)).text_color(c::muted())
                        .child(format!("Created {}", theme::fmt_time(collection.created_at))))
                    .when_some(collection.spree_id.and_then(|spree| self.sprees.iter().find(|s| s.id == spree)),
                        |d, spree| d.child(div().text_color(c::muted()).child(format!("Saved from {}", spree.name))))
                    .when(!collection.description.is_empty(), |d| d.child(collection.description.clone()))
                    .child(stat("Collection total", count.to_string()))
                    .child(includes)
                    .child(self.render_view_summary())
                    .when_some(collection.drive_link.clone(), |d, link| {
                        d.child(div().truncate().text_size(px(11.)).text_color(c::muted()).child(link))
                    }));
            }
        }
        section("Library", div().p_3().flex().flex_col().gap_2()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(self.view_title()))
            .child(self.render_view_summary()))
    }

    fn render_view_summary(&self) -> Div {
        let summary = &self.view_summary;
        let mut body = div().flex().flex_col().gap_2().pt_2().child(label("In this view"));
        if let Some(first) = summary.first_capture {
            let mut dates = div().flex().flex_col().gap_1()
                .child(stat("Earliest capture", theme::fmt_time(first)));
            if let Some(last) = summary.last_capture.filter(|&last| last != first) {
                dates = dates.child(stat("Latest capture", theme::fmt_time(last)));
            }
            body = body.child(dates);
        }
        body.child(div().flex().flex_wrap().gap_1p5().children(
            summary.formats.iter().map(|(kind, count)| stat(kind.label(), count.to_string())),
        )).when(self.items.is_empty(), |d| d.child(div().text_color(c::muted()).child(
            if self.loading { "Loading photos…" } else { "No matching photos" },
        )))
    }

    fn filter_link(&self, id: &'static str, text: String, f: Option<Filter>, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id(id)
            .text_color(c::text2())
            .cursor_pointer()
            .hover(|s| s.text_color(c::accent()))
            .child(text)
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(f) = f.clone() {
                    if !this.filters.contains(&f) {
                        this.filters.push(f);
                        this.requery(cx);
                    }
                }
            }))
    }

    // ------------------------------------------------------------ viewer

    fn stage_image(&mut self, id: AssetId) -> Option<(Arc<RenderImage>, bool)> {
        if let Some(v) = self.viewer.as_ref().filter(|v| v.id == id) {
            return Some((v.image.clone(), true));
        }
        if let Some(t) = self.thumbs.get(id) {
            return Some((t, false));
        }
        let hash = self.cat.grid_items(&[id]).ok()?.into_iter().next()?.thumbhash;
        self.thumbs.placeholder(id, hash.as_deref()).map(|p| (p, false))
    }

    pub fn render_peek(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some((id, origin)) = self.peek.as_ref().map(|p| (p.id, p.origin)) else { return div().into_any_element() };
        let image = self.peek_image(id).or_else(|| self.stage_image(id).map(|(image, _)| image));
        div().id("photo-peek").absolute().inset_0().occlude().cursor_pointer()
            .flex().flex_col().items_center().justify_center().gap_3()
            .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                if !*inside && this.peek.as_ref().is_some_and(|peek| peek.id == id) {
                    this.peek = None;
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                let dx = f32::from(ev.position.x - origin.x);
                let dy = f32::from(ev.position.y - origin.y);
                if dx * dx + dy * dy > 36. {
                    this.peek = None;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.commit_peek(id, 0., cx)))
            .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _, cx| {
                let dy = f32::from(ev.delta.pixel_delta(px(40.)).y);
                if dy != 0. {
                    this.commit_peek(id, dy.abs(), cx);
                }
                cx.stop_propagation();
            }))
            .on_pinch(cx.listener(move |this, ev: &PinchEvent, _, cx| {
                if ev.delta > 0. {
                    this.commit_peek(id, ev.delta.ln_1p() / 0.003, cx);
                    cx.stop_propagation();
                }
            }))
            .child(div().w(relative(0.88)).h(relative(0.82)).when_some(image, |d, image| {
                d.child(img(image).size_full().object_fit(ObjectFit::Contain))
            }))
            .child(div().text_color(c::text2()).child("Click to open · Move to dismiss"))
            .with_animation(("peek", id as u64), Animation::new(std::time::Duration::from_millis(150)), |d, t| {
                d.bg(with_alpha(c::sunken(), 0.96 * t)).opacity(0.65 + 0.35 * t)
            })
            .into_any_element()
    }

    fn render_stage(&mut self, id: Option<AssetId>, cx: &mut Context<Self>) -> Div {
        let (zoom, pan) = if self.mode == Mode::Viewer {
            (self.viewer_zoom, self.viewer_pan)
        } else {
            (1., point(px(0.), px(0.)))
        };
        let mut stage = div().relative().flex_1().min_h_0().w_full().flex().items_center().justify_center().overflow_hidden();
        if let Some(id) = id {
            if let Some((image, sharp)) = self.stage_image(id) {
                stage = stage.child(div().relative().flex_none()
                    .w(relative(zoom)).h(relative(zoom)).left(pan.x).top(pan.y)
                    .child(img(ImageSource::Render(image)).size_full().object_fit(ObjectFit::Contain)));
                if !sharp {
                    stage = stage.child(
                        div().absolute().top(px(12.)).right(px(12.)).px_2().py_0p5().rounded(px(PILL)).bg(c::scrim()).text_size(px(11.)).text_color(c::text2()).child("loading full image…"),
                    );
                }
            }
        }
        self.pump_thumbs(cx);
        stage
    }

    fn inspector_histogram_for(&mut self, id: AssetId, cx: &mut Context<Self>) -> Option<Div> {
        if let Some(viewer) = self.viewer.as_ref().filter(|viewer| viewer.id == id) {
            return Some(Self::render_histogram(&viewer.histogram));
        }
        let thumb = self.thumbs.get(id);
        self.pump_thumbs(cx);
        let thumb = thumb?;
        if let Some((_, hist)) = self.inspector_histogram.as_ref().filter(|(image, _)| *image == thumb.id) {
            return Some(Self::render_histogram(hist));
        }
        if self.histogram_pending.is_none() {
            let image = thumb.id;
            self.histogram_pending = Some(image);
            let task = cx.background_executor().spawn(async move {
                Box::new(crate::images::thumbnail_histogram(&thumb))
            });
            cx.spawn(async move |this, cx| {
                let hist = task.await;
                let _ = this.update(cx, |this, cx| {
                    this.histogram_pending = None;
                    this.inspector_histogram = Some((image, hist));
                    cx.notify();
                });
            }).detach();
        }
        Some(div().p_3().text_color(c::muted()).child("Calculating histogram…"))
    }

    fn render_histogram(hist: &crate::images::Histogram) -> Div {
        let max = hist.iter().take(3).flat_map(|h| h[2..254].iter()).copied().max().unwrap_or(1).max(1) as f32;
        let mut bars = div().flex().items_end().h(px(64.)).w(px(256.)).gap_0();
        for i in (0..256).step_by(2) {
            let l = (hist[3][i] + hist[3][i + 1]) as f32 / 2. / max;
            let r = (hist[0][i] + hist[0][i + 1]) as f32 / 2. / max;
            let g = (hist[1][i] + hist[1][i + 1]) as f32 / 2. / max;
            let b = (hist[2][i] + hist[2][i + 1]) as f32 / 2. / max;
            bars = bars.child(
                div()
                    .relative()
                    .w(px(2.))
                    .h_full()
                    .child(div().absolute().bottom_0().w_full().h(relative(r.min(1.))).bg(rgba(0xff5c6c70)))
                    .child(div().absolute().bottom_0().w_full().h(relative(g.min(1.))).bg(rgba(0x4ade8070)))
                    .child(div().absolute().bottom_0().w_full().h(relative(b.min(1.))).bg(rgba(0x60a5fa70)))
                    .child(div().absolute().bottom_0().w_full().h(relative(l.min(1.))).bg(rgba(0xffffff55))),
            );
        }
        let total: u32 = hist[3].iter().sum::<u32>().max(1);
        let clip_lo = hist[3][..3].iter().sum::<u32>() as f32 / total as f32 * 100.;
        let clip_hi = hist[3][253..].iter().sum::<u32>() as f32 / total as f32 * 100.;
        div()
                .p_2()
                .rounded(px(R_MD))
                .bg(c::scrim())
                .flex()
                .flex_col()
                .gap_1()
                .child(bars)
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .text_size(px(10.))
                        .text_color(if clip_lo > 2. { c::accent_text() } else { c::muted() })
                        .child(format!("shadows clipped {clip_lo:.1}%"))
                        .child(div().text_color(if clip_hi > 2. { c::red() } else { c::muted() }).child(format!("highlights {clip_hi:.1}%"))),
                )
    }

    fn exif_line(d: &AssetDetail) -> String {
        let mut parts = vec![];
        if let Some(m) = &d.camera_model {
            parts.push(m.clone());
        }
        if let Some(v) = d.focal_length {
            parts.push(format!("{v:.0}mm"));
        }
        if let Some(v) = d.aperture {
            parts.push(format!("f/{v:.1}").replace(".0", ""));
        }
        if let Some(v) = d.shutter {
            parts.push(theme::fmt_shutter(v));
        }
        if let Some(v) = d.iso {
            parts.push(format!("ISO {v}"));
        }
        parts.join("  ·  ")
    }

    pub fn render_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = self.cursor_id();
        let stage = self.render_stage(id, cx).id("zoom-stage")
            .when(self.viewer_zoom > 1., |d| d.cursor(if self.viewer_drag.is_some() { CursorStyle::ClosedHand } else { CursorStyle::OpenHand }))
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                this.zoom_viewer(f32::from(ev.delta.pixel_delta(px(40.)).y), cx);
                cx.stop_propagation();
            }))
            .on_pinch(cx.listener(|this, ev: &PinchEvent, _, cx| {
                this.zoom_viewer(ev.delta.max(-0.99).ln_1p() / 0.003, cx);
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                if this.viewer_zoom > 1. {
                    this.viewer_drag = Some(ev.position);
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                if let Some(from) = this.viewer_drag.take() {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        let bounds = window.viewport_size();
                        let factor = (this.viewer_zoom - 1.) / 2.;
                        let x = f32::from(bounds.width) * factor;
                        let y = f32::from(bounds.height) * factor;
                        this.viewer_pan = point(
                            px(f32::from(this.viewer_pan.x + ev.position.x - from.x).clamp(-x, x)),
                            px(f32::from(this.viewer_pan.y + ev.position.y - from.y).clamp(-y, y)),
                        );
                        this.viewer_drag = Some(ev.position);
                    }
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| {
                this.viewer_drag = None;
                cx.notify();
            }))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| {
                if this.viewer_drag.take().is_some() {
                    cx.notify();
                }
            }));
        let d = self.detail.clone();
        let pos = self.cursor.map(|c| c + 1).unwrap_or(0);

        // Filmstrip around the cursor.
        let mut strip = div().flex().gap_1p5().justify_center().h(px(64.));
        if let Some(cur) = self.cursor {
            let pane_width = f32::from(window.viewport_size().width) - SIDEBAR_W - INSPECTOR_W - 24.;
            let neighbors = ((pane_width / 66.).floor().max(1.) as usize / 2).min(6);
            let lo = cur.saturating_sub(neighbors);
            let hi = (cur + neighbors + 1).min(self.items.len());
            for ix in lo..hi {
                let g = self.items[ix].clone();
                let t = self.thumbs.get(g.id).or_else(|| self.thumbs.placeholder(g.id, g.thumbhash.as_deref()));
                strip = strip.child(
                    div()
                        .id(("strip", ix))
                        .size(px(60.))
                        .flex_none()
                        .rounded(px(R_SM))
                        .overflow_hidden()
                        .bg(c::raised())
                        .cursor_pointer()
                        .border_2()
                        .border_color(if ix == cur { c::accent() } else { gpui::transparent_black().into() })
                        .when(ix != cur, |s| s.opacity(0.6))
                        .when_some(t, |s, t| s.child(img(ImageSource::Render(t)).size_full().object_fit(ObjectFit::Cover)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.cursor = Some(ix);
                            this.selection = [this.items[ix].id].into();
                            this.reset_viewer_transform();
                            this.refresh_detail();
                            this.load_viewer(cx);
                            cx.notify();
                        })),
                );
            }
        }

        div()
            .id("viewer")
            .absolute()
            .inset_0()
            .bg(c::sunken())
            .flex()
            .flex_col()
            .occlude()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .h(px(52.))
                    .px_4()
                    .bg(c::subtle())
                    .border_b_1()
                    .border_color(c::border())
                    .child(pill("close-viewer", "← Back", false).on_click(cx.listener(|this, _, _, cx| this.close_overlay(cx))))
                    .child(div().text_color(c::text2()).child(format!("{pos} / {}", self.items.len())))
                    .child(chip("zoom-reset", format!("{:.0}%", self.viewer_zoom * 100.), self.viewer_zoom > 1.)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reset_viewer_transform();
                            cx.notify();
                        })))
                    .child(div().flex_1())
                    .when_some(d.clone().filter(|_| self.viewer_info), |b, d| b.child(div().text_color(c::text2()).child(Self::exif_line(&d))))
                    .child(div().flex_1())
                    .when_some(d.clone(), |b, d| {
                        b.child(div().text_color(c::star()).child("★".repeat(d.rating as usize)))
                    })
            )
            .child(stage.px_4())
            .child(div().py_3().child(strip))
            .child(
                div()
                    .flex()
                    .justify_center()
                    .pb_3()
                    .text_size(px(11.))
                    .text_color(c::muted())
                    .child("← → browse   ·   Scroll to zoom   ·   Drag to pan   ·   Esc back"),
            )
    }

    // ------------------------------------------------------------ spree

    pub fn render_spree(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(s) = &self.spree else { return div().into_any_element() };
        let total = s.items.len();
        let cursor = s.spree.cursor as usize;
        let id = s.items.get(cursor).copied();
        let decided = s.spree.decided as usize;
        let current = id.and_then(|i| s.decisions.get(&i).copied());
        let buckets = s.spree.buckets.clone();
        let name = s.spree.name.clone();
        let spree_id = s.spree.id;
        let archived = s.spree.status == SpreeStatus::Completed;
        let editing = self.inline_spree_rename();
        let inline_name = self.prompt.as_ref().filter(|_| editing).map(|p| (p.text.clone(), p.replace_on_type));
        let title = name.clone();
        let flash = s.flash.clone().filter(|f| f.2.elapsed().as_millis() < 450);
        let all_done = decided >= total;
        let stage = self.render_stage(id, cx);

        let mut bucket_row = div().flex().gap_3().justify_center().flex_wrap();
        for b in &buckets {
            let bid = b.id;
            let collection = b.collection_id;
            let group_name = b.name.clone();
            let open_name = if b.saved { b.name.clone() } else { format!("{name} · {}", b.name) };
            let colour = hex(&b.color);
            let chosen = current == Some(Some(bid));
            let key = match b.key.as_str() {
                "left" => "←".to_string(),
                "right" => "→".to_string(),
                "up" => "↑".to_string(),
                k => k.to_uppercase(),
            };
            bucket_row = bucket_row.child(
                div().flex().flex_col().min_w(px(205.))
                    .rounded(px(R_LG))
                    .bg(mix(colour, c::surface(), if chosen { 0.25 } else { 0.10 }))
                    .border_1()
                    .border_color(with_alpha(colour, if chosen { 0.85 } else { 0.35 }))
                    .child(
                        div().id(("bucket", bid as u64)).flex().items_center().gap_2().overflow_hidden()
                            .rounded(px(R_LG)).px_3().h(px(44.))
                            .when(!archived, |d| d.cursor_pointer()
                                .hover(|st| st.bg(mix(colour, c::surface(), 0.32)))
                                .on_click(cx.listener(move |this, _, _, cx| this.spree_decide(Some(bid), cx))))
                            .when(!archived, |d| d.child(badge(key, c::text(), c::scrim())))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(b.name.clone()))
                            .child(div().flex_1())
                            .child(div().text_color(c::text2()).child(b.count.to_string())),
                    )
                    .child(div().flex().items_center().gap_1().px_2().pb_2()
                        .child(chip(("name-bucket", bid as u64), if b.saved { "Rename" } else { "Name & save" }, false)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_prompt(PromptKind::KeepCollection(collection), "Name collection", &group_name, cx);
                            })))
                        .child(chip(("open-bucket", bid as u64), if b.saved { "Open" } else { "Save & open" }, b.saved)
                            .on_click(cx.listener(move |this, _, _, cx| this.open_saved_bucket(collection, open_name.clone(), cx))))),
            );
        }
        bucket_row = bucket_row.when(!archived, |d| d.child(
            div()
                .id("skip")
                .flex()
                .items_center()
                .gap_2()
                .h(px(48.))
                .px_4()
                .rounded(px(PILL))
                .bg(c::raised())
                .border_1()
                .border_color(c::border())
                .cursor_pointer()
                .text_color(c::text2())
                .on_click(cx.listener(|this, _, _, cx| this.spree_decide(None, cx)))
                .child("↓ Skip"),
        ));

        div()
            .id("spree")
            .absolute()
            .inset_0()
            .bg(c::sunken())
            .flex()
            .flex_col()
            .occlude()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .flex_none()
                    .min_h(px(62.))
                    .px_4()
                    .bg(c::subtle())
                    .border_b_1()
                    .border_color(c::border())
                    .child(pill("close-spree", "← Back", false).on_click(cx.listener(|this, _, _, cx| this.close_overlay(cx))))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .when_some(inline_name, |d, (text, selected)| d.child(
                                div().flex().items_center().gap_2()
                                    .child(div().min_w(px(140.)).max_w(px(400.)).truncate().px_2().py_1()
                                        .rounded(px(R_SM)).border_1().border_color(c::accent_text())
                                        .bg(if selected { c::accent_muted() } else { c::inset() }).cursor_text().child(text))
                                    .child(chip("save-spree-name", "Save", true)
                                        .on_click(cx.listener(|this, _, _, cx| this.submit_prompt(cx)))),
                            ))
                            .when(!editing, |d| d.child(
                                div().id("spree-name").truncate().font_weight(FontWeight::SEMIBOLD)
                                    .cursor_text().hover(|d| d.text_color(c::accent_text())).child(title.clone())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_prompt(PromptKind::RenameSpree(spree_id), "Rename spree", &title, cx);
                                    })),
                            ))
                            .child(div().text_size(px(11.)).text_color(c::muted()).child(if archived {
                                format!("Archived · {decided} of {total} sorted")
                            } else {
                                format!("Photo {} of {total} · {decided} sorted", cursor + 1)
                            })),
                    )
                    .child(div().flex_1().px_6().child(progress_bar(decided as f32 / total.max(1) as f32, c::accent())))
                    .when(!archived, |d| d
                        .child(pill("undo", "↶ Undo", false).on_click(cx.listener(|this, _, _, cx| this.spree_undo(cx))))
                        .child(pill("complete", if all_done { "Archive ✓" } else { "Finish & archive" }, all_done)
                            .on_click(cx.listener(|this, _, _, cx| this.complete_spree(cx))),
                        ))
                    .when(archived, |d| d.child(pill("reopen-spree", "Reopen", true)
                        .on_click(cx.listener(move |this, _, _, cx| this.reopen_spree(spree_id, cx))))),
            )
            .child(
                stage.px_6().when_some(flash, |s, (colour, text, started)| {
                    s.child(
                        div().absolute().inset_0().flex().items_center().justify_center().child(
                            div()
                                .px_6()
                                .py_3()
                                .rounded(px(PILL))
                                .bg(colour)
                                .text_color(rgb(0x0a0b0f))
                                .text_size(px(22.))
                                .font_weight(FontWeight::BOLD)
                                .shadow(soft_shadow())
                                .child(text)
                                .with_animation(
                                    SharedString::from(format!("spree-feedback-{started:?}")),
                                    Animation::new(std::time::Duration::from_millis(260)).with_easing(settle),
                                    |badge, t| badge.relative().top(px(14. * (1. - t))),
                                ),
                        ),
                    )
                })
                .when(current.is_some(), |s| {
                    s.child(div().absolute().top(px(12.)).left(px(36.)).px_2p5().py_1().rounded(px(PILL)).bg(c::scrim()).text_size(px(11.)).text_color(c::text2()).child("already sorted: choose again to change"))
                }),
            )
            .child(div().py_4().child(bucket_row))
            .child(
                div()
                    .flex()
                    .justify_center()
                    .pb_3()
                    .text_size(px(11.))
                    .text_color(c::muted())
                    .child(if archived {
                        "← → browse  ·  Draft groups stay here until you save them"
                    } else {
                        "Arrow keys sort  ·  ↓ skip  ·  Backspace undo  ·  Groups stay private until saved"
                    }),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------ menus

    pub fn render_menu(&mut self, kind: MenuKind, pos: Point<Pixels>, cx: &mut Context<Self>) -> impl IntoElement {
        let mut items: Vec<(String, Option<String>, Box<dyn Fn(&mut Self, &mut Context<Self>)>)> = vec![];
        let title: String;
        macro_rules! item {
            ($label:expr, $f:expr) => {
                items.push(($label.to_string(), None, Box::new($f)))
            };
            ($label:expr, $hint:expr, $f:expr) => {
                items.push(($label.to_string(), Some($hint.to_string()), Box::new($f)))
            };
        }
        let add_filter = |f: Filter| {
            move |this: &mut Self, cx: &mut Context<Self>| {
                if !this.filters.contains(&f) {
                    this.filters.push(f.clone());
                }
                this.requery(cx);
            }
        };
        match kind {
            MenuKind::AddFilter => {
                title = "Add filter".into();
                item!("★★★ and up", "rating", add_filter(Filter::MinRating(3)));
                item!("★★★★★ only", "rating", add_filter(Filter::ExactRating(5)));
                item!("Unrated", "rating", add_filter(Filter::ExactRating(0)));
                item!("RAW files", "type", add_filter(Filter::Kind(AssetKind::Raw)));
                item!("JPEG files", "type", add_filter(Filter::Kind(AssetKind::Jpeg)));
                item!("Low light · ISO 1600+", "exposure", add_filter(Filter::Iso { min: Some(1600), max: None }));
                item!("Clean · ISO ≤ 400", "exposure", add_filter(Filter::Iso { min: None, max: Some(400) }));
                item!("Wide open · ≤ f/2.8", "aperture", add_filter(Filter::Aperture { min: None, max: Some(2.8) }));
                item!("Deep focus · ≥ f/8", "aperture", add_filter(Filter::Aperture { min: Some(8.), max: None }));
                item!("Wide · ≤ 35 mm", "focal", add_filter(Filter::Focal { min: None, max: Some(35.) }));
                item!("Portrait · 50–135 mm", "focal", add_filter(Filter::Focal { min: Some(50.), max: Some(135.) }));
                item!("Tele · ≥ 135 mm", "focal", add_filter(Filter::Focal { min: Some(135.), max: None }));
                item!("Slow shutter · ≥ 1/30", "shutter", add_filter(Filter::Shutter { min: Some(1. / 30.), max: None }));
                item!("Has near-duplicates", "", add_filter(Filter::HasDuplicates));
                item!("Monochrome", "colour", add_filter(Filter::Monochrome));
                for (name, hue) in [("Reds", 0.), ("Oranges", 30.), ("Yellows", 55.), ("Greens", 120.), ("Teals", 175.), ("Blues", 215.), ("Purples", 275.), ("Pinks", 325.)] {
                    item!(name, "colour", add_filter(Filter::Hue { hue, tolerance: 22. }));
                }
                if let Some(here) = Some(self.online.clone()) {
                    item!("Available on this computer", "source", add_filter(Filter::OnSources(here)));
                }
                for (cam, n) in self.cat.distinct("camera_model").unwrap_or_default().into_iter().take(8) {
                    item!(cam.clone(), format!("{n}"), add_filter(Filter::Camera(cam.clone())));
                }
                for (lens, n) in self.cat.distinct("lens").unwrap_or_default().into_iter().take(8) {
                    item!(lens.clone(), format!("{n}"), add_filter(Filter::Lens(lens.clone())));
                }
            }
            MenuKind::Sort => {
                title = "Sort by".into();
                for &k in SortKey::ALL {
                    let mark = if k == self.sort { if self.descending { "  ↓" } else { "  ↑" } } else { "" };
                    item!(format!("{}{mark}", k.label()), move |this: &mut Self, cx: &mut Context<Self>| {
                        if this.sort == k {
                            this.descending = !this.descending;
                        } else {
                            this.sort = k;
                            this.descending = matches!(k, SortKey::CaptureTime | SortKey::Added | SortKey::Rating | SortKey::Sharpness | SortKey::FileSize);
                        }
                        this.requery(cx);
                    });
                }
            }
            MenuKind::AddToCollection(ids) => {
                title = format!("{} photo{}", ids.len(), if ids.len() == 1 { "" } else { "s" });
                let i2 = ids.clone();
                item!("Open large", move |this: &mut Self, cx: &mut Context<Self>| this.open_viewer(cx));
                item!("Tag person / thing…", {
                    let i = ids.clone();
                    move |this: &mut Self, cx: &mut Context<Self>| {
                        let pos = this.menu.as_ref().map(|m| m.pos).unwrap_or_default();
                        this.menu = Some(Menu { kind: MenuKind::Tag(i.clone()), pos });
                        cx.notify();
                    }
                });
                item!("＋ New collection…", move |this: &mut Self, cx: &mut Context<Self>| {
                    this.open_prompt(PromptKind::NewCollection { assets: i2.clone() }, "New collection", "", cx)
                });
                for col in self.collections.clone().into_iter().filter(|c| c.kind != CollectionKind::Smart) {
                    let i = ids.clone();
                    item!(format!("Add to {}", col.name), format!("{}", col.count), move |this: &mut Self, _cx: &mut Context<Self>| {
                        let assets = i.clone();
                        this.change_collection(_cx, move |cat| cat.add_to_collection(col.id, &assets));
                    });
                }
                if let View::Collection(cid) = self.view {
                    let i = ids.clone();
                    item!("Remove from this collection", move |this: &mut Self, cx: &mut Context<Self>| {
                        let assets = i.clone();
                        this.change_collection(cx, move |cat| cat.remove_from_collection(cid, &assets));
                    });
                }
                let i = ids.clone();
                item!("Start spree with these photos", move |this: &mut Self, cx: &mut Context<Self>| {
                    let mut query = Query::new().with(Filter::Ids(i.clone()));
                    query.sort = this.sort;
                    query.descending = this.descending;
                    query.collapse_pairs = false;
                    this.start_spree(query, this.view_title(), cx);
                });
                item!("Show in folder", move |this: &mut Self, cx: &mut Context<Self>| {
                    if let Some(f) = this.cursor_id().and_then(|id| this.cat.files_of(id).ok()).and_then(|f| f.into_iter().next()) {
                        cx.reveal_path(std::path::Path::new(&f.abs_path));
                    }
                });
            }
            MenuKind::Tag(ids) => {
                title = "Tag".into();
                for (label, kind) in [("＋ New person…", ThingKind::Person), ("＋ New animal…", ThingKind::Animal), ("＋ New thing / tag…", ThingKind::Custom)] {
                    let i = ids.clone();
                    item!(label, move |this: &mut Self, cx: &mut Context<Self>| {
                        this.open_prompt(PromptKind::NewThing { assets: i.clone(), kind }, "Name", "", cx)
                    });
                }
                for t in self.things.clone() {
                    let i = ids.clone();
                    item!(t.name.clone(), t.kind.label(), move |this: &mut Self, _cx: &mut Context<Self>| {
                        let _ = this.cat.tag(&i, t.id);
                        this.reload_sidebar();
                        this.refresh_detail();
                    });
                }
            }
            MenuKind::SpreeArchive => {
                title = "Spree archive".into();
                for spree in self.sprees.iter().filter(|s| s.status == SpreeStatus::Completed) {
                    let id = spree.id;
                    item!(spree.name.clone(), format!("{}/{}", spree.decided, spree.total),
                        move |this: &mut Self, cx: &mut Context<Self>| this.open_spree(id, cx));
                }
            }
            MenuKind::Source(id) => {
                title = self.sources.iter().find(|s| s.id == id).map(|s| s.name.clone()).unwrap_or_default();
                let folder = FolderRef::root(id.clone());
                let original = folder.clone();
                item!("Explore as folder", move |this: &mut Self, cx: &mut Context<Self>| {
                    this.set_view(View::Folder(original.clone()), cx);
                });
                item!("Add folder to collection…", move |this: &mut Self, cx: &mut Context<Self>| {
                    let pos = this.menu.as_ref().map(|m| m.pos).unwrap_or_default();
                    this.menu = Some(Menu { kind: MenuKind::LinkFolder(folder.clone()), pos });
                    cx.notify();
                });
                let (a, b, c2) = (id.clone(), id.clone(), id.clone());
                item!("Rescan now", move |this: &mut Self, _cx: &mut Context<Self>| this.indexer.send(shoebox_index::Command::Scan(a.clone())));
                item!("Locate folder… (moved / new drive letter)", move |this: &mut Self, cx: &mut Context<Self>| this.relink_source(b.clone(), cx));
                item!("Remove from Shoebox (files are kept)", move |this: &mut Self, cx: &mut Context<Self>| {
                    let id = c2.clone();
                    this.set_view(View::Desktop, cx);
                    this.change_collection(cx, move |cat| cat.remove_source(&id));
                });
            }
            MenuKind::Desktop => {
                title = "Desktop".into();
                item!("Refresh", |this: &mut Self, cx: &mut Context<Self>| {
                    this.indexer.send(shoebox_index::Command::ScanAll);
                    this.reload_sidebar();
                    this.requery(cx);
                });
                item!("Add folder…", |this: &mut Self, cx: &mut Context<Self>| this.add_folder(cx));
                item!("Choose wallpaper…", |this: &mut Self, cx: &mut Context<Self>| this.choose_wallpaper(cx));
                if self.desktop.wallpaper.is_some() {
                    item!("Remove wallpaper", |this: &mut Self, cx: &mut Context<Self>| this.clear_wallpaper(cx));
                }
                item!("Sort by name", |this: &mut Self, _: &mut Context<Self>| this.desktop.arrange(false));
                item!("Sort by photo count", |this: &mut Self, _: &mut Context<Self>| this.desktop.arrange(true));
                item!(if self.desktop.compact { "Large icons" } else { "Compact icons" },
                    |this: &mut Self, _: &mut Context<Self>| this.desktop.toggle_size());
            }
            MenuKind::LinkFolder(folder) => {
                title = "Folder".into();
                let original = folder.clone();
                item!("Explore as folder", move |this: &mut Self, cx: &mut Context<Self>| {
                    this.set_view(View::Folder(original.clone()), cx);
                });
                let f = folder.clone();
                item!("＋ Add to new collection…", move |this: &mut Self, cx: &mut Context<Self>| {
                    this.open_prompt(PromptKind::NewFolderCollection(f.clone()), "New collection", "", cx);
                });
                for col in self.collections.iter().filter(|c| c.kind == CollectionKind::Manual) {
                    let id = col.id;
                    let f = folder.clone();
                    item!(format!("Add to {}", col.name), move |this: &mut Self, cx: &mut Context<Self>| {
                        let folder = f.clone();
                        this.change_collection(cx, move |cat| cat.link_folder(id, &folder));
                    });
                }
            }
            MenuKind::LinkCollection(child) => {
                title = "Include in collection".into();
                for col in self.collections.iter().filter(|c| c.kind == CollectionKind::Manual && c.id != child) {
                    let id = col.id;
                    item!(col.name.clone(), move |this: &mut Self, cx: &mut Context<Self>| {
                        this.change_collection(cx, move |cat| cat.link_collection(id, child));
                    });
                }
            }
            MenuKind::Collection(id) => {
                title = "Collection".into();
                let col = self.collections.iter().find(|c| c.id == id).cloned();
                let name = col.as_ref().map(|c| c.name.clone()).unwrap_or_default();
                if let Some(link) = col.as_ref().and_then(|c| c.drive_link.clone()) {
                    item!("Copy Drive link", move |_this: &mut Self, cx: &mut Context<Self>| cx.write_to_clipboard(ClipboardItem::new_string(link.clone())));
                }
                item!("Rename…", move |this: &mut Self, cx: &mut Context<Self>| this.open_prompt(PromptKind::RenameCollection(id), "Rename collection", &name, cx));
                if col.as_ref().is_some_and(|c| c.kind != CollectionKind::Smart) {
                    item!("Include in another collection…", move |this: &mut Self, cx: &mut Context<Self>| {
                        let pos = this.menu.as_ref().map(|m| m.pos).unwrap_or_default();
                        this.menu = Some(Menu { kind: MenuKind::LinkCollection(id), pos });
                        cx.notify();
                    });
                }
                for link in self.collection_links.iter().filter(|link| link.collection_id == id).cloned() {
                    let name = match link.target {
                        LinkTarget::Folder(f) => self.sources.iter().find(|s| s.id == f.source_id)
                            .map(|s| format!("{}/{}", s.name, f.dir)).unwrap_or(f.dir),
                        LinkTarget::Collection(child) => self.collections.iter().find(|c| c.id == child)
                            .map(|c| c.name.clone()).unwrap_or_else(|| "collection".into()),
                    };
                    item!(format!("Stop including {name}"), move |this: &mut Self, cx: &mut Context<Self>| {
                        this.change_collection(cx, move |cat| cat.unlink(link.id));
                    });
                }
                let source_name = col.as_ref().map(|c| c.name.clone()).unwrap_or_else(|| "Collection".into());
                item!("Start spree on this collection", move |this: &mut Self, cx: &mut Context<Self>| {
                    let mut q = this.cat.collection_query(id).ok().flatten()
                        .unwrap_or_else(|| Query::new().with(Filter::Collection(id)));
                    q.sort = this.sort;
                    q.descending = this.descending;
                    this.start_spree(q, source_name.clone(), cx);
                });
                item!("Delete collection (photos are kept)", move |this: &mut Self, cx: &mut Context<Self>| {
                    if this.view == View::Collection(id) {
                        this.set_view(View::Desktop, cx);
                    }
                    this.change_collection(cx, move |cat| cat.delete_collection(id));
                });
            }
            MenuKind::Spree(id) => {
                title = "Spree".into();
                let sp = self.sprees.iter().find(|s| s.id == id).cloned();
                let name = sp.as_ref().map(|s| s.name.clone()).unwrap_or_default();
                item!("Continue", move |this: &mut Self, cx: &mut Context<Self>| this.open_spree(id, cx));
                if sp.as_ref().is_some_and(|s| s.status == SpreeStatus::Completed) {
                    item!("Reopen", move |this: &mut Self, _cx: &mut Context<Self>| {
                        let _ = this.cat.reopen_spree(id);
                        this.reload_sidebar();
                    });
                }
                item!("Rename…", move |this: &mut Self, cx: &mut Context<Self>| this.open_prompt(PromptKind::RenameSpree(id), "Rename spree", &name, cx));
                item!("Delete spree (kept collections stay)", move |this: &mut Self, cx: &mut Context<Self>| {
                    this.change_collection(cx, move |cat| cat.delete_spree(id));
                });
            }
        }

        let items: Vec<(String, Option<String>, Arc<dyn Fn(&mut Self, &mut Context<Self>)>)> =
            items.into_iter().map(|(l, h, f)| (l, h, Arc::from(f))).collect();
        let mut list = div().id("menu-list").flex().flex_col().max_h(px(420.)).overflow_y_scroll().p_1();
        for (i, (label_text, hint, f)) in items.into_iter().enumerate() {
            list = list.child(
                div()
                    .id(("menu-item", i))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_3()
                    .h(px(30.))
                    .px_2p5()
                    .rounded(px(R_SM))
                    .cursor_pointer()
                    .hover(|s| s.bg(c::tint()))
                    .child(div().flex_1().truncate().child(label_text))
                    .when_some(hint, |d, h| d.child(div().text_size(px(11.)).text_color(c::muted()).child(h)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let before = this.menu.as_ref().map(|m| format!("{:?}", m.kind));
                        f(this, cx);
                        // Close unless the action opened a different menu.
                        if this.menu.as_ref().map(|m| format!("{:?}", m.kind)) == before {
                            this.menu = None;
                        }
                        cx.notify();
                    })),
            );
        }

        div()
            .id("menu-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .on_click(cx.listener(|this, _, _, cx| {
                this.menu = None;
                cx.notify();
            }))
            .child(
                deferred(
                    anchored().position(pos).snap_to_window_with_margin(px(8.)).child(
                        div()
                            .id("menu")
                            .occlude()
                            .w(px(280.))
                            .bg(c::overlay())
                            .border_1()
                            .border_color(c::overlay_edge())
                            .rounded(px(R_LG))
                            .shadow(soft_shadow())
                            .text_size(px(12.5))
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(div().px_3p5().pt_2p5().pb_1().child(label(title)))
                            .child(list),
                    ),
                )
                .with_priority(1),
            )
    }

    // ------------------------------------------------------------ prompt

    pub fn render_prompt(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.prompt.as_ref().expect("prompt");
        div()
            .id("prompt-backdrop")
            .absolute()
            .inset_0()
            .bg(c::backdrop())
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| {
                this.prompt = None;
                cx.notify();
            }))
            .child(
                card()
                    .id("prompt")
                    .bg(c::overlay())
                    .border_color(c::overlay_edge())
                    .w(px(420.))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .shadow(soft_shadow())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(p.title.clone()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h(px(40.))
                            .px_3()
                            .rounded(px(R_MD))
                            .bg(c::inset())
                            .border_1()
                            .border_color(c::accent())
                            .child(div().child(p.text.clone()))
                            .child(div().w(px(1.5)).h(px(18.)).bg(c::accent())),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().text_size(px(11.)).text_color(c::muted()).child("Enter to confirm · Esc to cancel"))
                            .child(pill("prompt-cancel", "Cancel", false).on_click(cx.listener(|this, _, _, cx| {
                                this.prompt = None;
                                cx.notify();
                            })))
                            .child(pill("prompt-ok", "OK", true).on_click(cx.listener(|this, _, window, cx| {
                                let ev = KeyDownEvent {
                                    keystroke: Keystroke::parse("enter").unwrap(),
                                    is_held: false,
                                    prefer_character_input: false,
                                };
                                this.on_key(&ev, window, cx);
                            }))),
                    ),
            )
    }
}
