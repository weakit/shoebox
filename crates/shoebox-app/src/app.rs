//! The main window: state, data loading and input handling. Rendering lives in
//! the `ui_*` modules as further `impl ShoeboxApp` blocks.

use crate::images::{self, ThumbCache, ViewerImage};
use crate::paths::Paths;
use gpui::{prelude::*, *};
use shoebox_core::*;
use shoebox_index::{Command, Config, Event, Indexer};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum View {
    Desktop,
    All,
    Unsorted,
    Duplicates,
    Folder(FolderRef),
    Collection(i64),
    Thing(i64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Browse,
    Viewer,
    Spree(i64),
}

/// What a text prompt is for.
#[derive(Clone, Debug)]
pub enum PromptKind {
    NewFolderCollection(FolderRef),
    NewCollection { assets: Vec<AssetId> },
    RenameCollection(i64),
    KeepCollection(i64),
    NewThing { assets: Vec<AssetId>, kind: ThingKind },
    RenameSpree(i64),
}

pub struct TextPrompt {
    pub kind: PromptKind,
    pub title: String,
    pub text: String,
    pub replace_on_type: bool,
}

#[derive(Clone, Debug)]
pub enum MenuKind {
    AddFilter,
    Sort,
    LinkFolder(FolderRef),
    Desktop,
    LinkCollection(i64),
    AddToCollection(Vec<AssetId>),
    Tag(Vec<AssetId>),
    SpreeArchive,
    Source(String),
    Collection(i64),
    Spree(i64),
}

pub struct Menu {
    pub kind: MenuKind,
    pub pos: Point<Pixels>,
}

pub struct SpreeState {
    pub spree: Spree,
    pub items: Vec<AssetId>,
    pub decisions: HashMap<AssetId, Option<i64>>,
    pub flash: Option<(Rgba, String, Instant)>,
}

pub struct HoverPreview {
    pub id: AssetId,
    pub origin: Point<Pixels>,
    pub detail: Option<AssetDetail>,
}

#[derive(Default)]
pub struct ViewSummary {
    pub first_capture: Option<i64>,
    pub last_capture: Option<i64>,
    pub formats: Vec<(AssetKind, usize)>,
}

impl ViewSummary {
    fn from_items(items: &[GridItem]) -> Self {
        let mut summary = Self::default();
        let mut counts = HashMap::new();
        for item in items {
            *counts.entry(item.kind).or_default() += 1;
            if let Some(taken) = item.taken_at {
                summary.first_capture = Some(summary.first_capture.map_or(taken, |first| first.min(taken)));
                summary.last_capture = Some(summary.last_capture.map_or(taken, |last| last.max(taken)));
            }
        }
        summary.formats = counts.into_iter().collect();
        summary.formats.sort_by_key(|(kind, count)| (std::cmp::Reverse(*count), kind.to_i64()));
        summary
    }
}

#[derive(Default)]
struct HistorySwipe {
    offset: f32,
    last: Option<Instant>,
    consumed: bool,
}

impl HistorySwipe {
    /// One navigation at most per scroll burst, including momentum events.
    fn push(&mut self, x: f32, y: f32, now: Instant) -> Option<bool> {
        if x.abs() <= y.abs() * 1.5 {
            return None;
        }
        if self.last.is_none_or(|last| now.duration_since(last) > Duration::from_millis(220)) {
            *self = Self::default();
        }
        self.last = Some(now);
        if self.consumed {
            return None;
        }
        self.offset += x;
        if self.offset.abs() < 75. {
            return None;
        }
        self.consumed = true;
        Some(self.offset < 0.)
    }
}

#[cfg(test)]
mod tests {
    use super::HistorySwipe;
    use std::time::{Duration, Instant};

    #[test]
    fn horizontal_history_ignores_vertical_scroll_and_debounces_momentum() {
        let t = Instant::now();
        let mut swipe = HistorySwipe::default();
        assert_eq!(swipe.push(80., 70., t), None);
        assert_eq!(swipe.push(35., 0., t), None);
        assert_eq!(swipe.push(45., 2., t + Duration::from_millis(30)), Some(false));
        assert_eq!(swipe.push(100., 0., t + Duration::from_millis(90)), None);
        assert_eq!(swipe.push(-80., 0., t + Duration::from_millis(400)), Some(true));
    }
}

pub struct ShoeboxApp {
    pub focus: FocusHandle,
    pub paths: Paths,
    pub cat: Catalog,
    pub indexer: Indexer,

    pub online: Vec<String>,
    pub stats: LibraryStats,
    pub paused: bool,
    pub scanning: HashMap<String, usize>,

    pub sources: Vec<Source>,
    pub source_counts: HashMap<String, u64>,
    pub folders: Vec<FolderTree>,
    pub collections: Vec<Collection>,
    pub collection_links: Vec<CollectionLink>,
    folder_shortcuts: HashMap<FolderRef, i64>,
    pub sprees: Vec<Spree>,
    pub things: Vec<Thing>,

    pub view: View,
    pub back: Vec<View>,
    pub forward: Vec<View>,
    swipe: HistorySwipe,
    pub filters: Vec<Filter>,
    pub search: String,
    pub search_focused: bool,
    pub sort: SortKey,
    pub descending: bool,

    pub items: Vec<GridItem>,
    pub view_summary: ViewSummary,
    pub index_of: HashMap<AssetId, usize>,
    query_gen: u64,
    pub loading: bool,
    needs_requery: bool,
    last_requery: Instant,

    pub selection: HashSet<AssetId>,
    pub cursor: Option<usize>,
    anchor: Option<usize>,
    pub cell: f32,
    pub masonry: Masonry,
    pub rects: Vec<Rect>,
    pub layout_height: f32,
    pub max_tile_height: f32,
    pub layout_key: Option<(Masonry, f32, f32)>,
    pub scroll: ScrollHandle,
    sent_priority: Vec<AssetId>,
    pub detail: Option<AssetDetail>,
    pub show_inspector: bool,

    pub thumbs: ThumbCache,

    pub mode: Mode,
    pub viewer: Option<ViewerImage>,
    viewer_loading: Option<AssetId>,
    viewer_cache: Vec<ViewerImage>,
    pub viewer_info: bool,
    pub hover_photo: Option<AssetId>,
    pub selected_folder: Option<FolderRef>,
    pub desktop: crate::desktop::Desktop,
    pub hover_timer: Option<Task<()>>,
    pub peek: Option<HoverPreview>,
    pub inspector_histogram: Option<(ImageId, Box<images::Histogram>)>,
    pub histogram_pending: Option<ImageId>,
    pub viewer_zoom: f32,
    pub viewer_pan: Point<Pixels>,
    pub viewer_drag: Option<Point<Pixels>>,
    pub spree: Option<SpreeState>,
    pub starting_spree: bool,

    pub menu: Option<Menu>,
    pub prompt: Option<TextPrompt>,
    pub toast: Option<(String, Instant)>,
    _poll: Task<()>,
}

impl ShoeboxApp {
    pub fn new(paths: Paths, window: &mut Window, cx: &mut Context<Self>) -> anyhow::Result<Self> {
        let cat = Catalog::open(&paths.catalog, &paths.device_id)?;
        cat.register_device(&paths.device_name, crate::paths::os_name())?;
        let indexer = Indexer::start(Config {
            catalog: paths.catalog.clone(),
            thumbs: paths.thumbs.clone(),
            device_id: paths.device_id.clone(),
            workers: Config::default_workers(),
        })?;
        indexer.send(Command::ScanAll);

        let focus = cx.focus_handle();
        window.focus(&focus, cx);

        let poll = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(120)).await;
            if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                break;
            }
        });

        let thumbs = ThumbCache::new(paths.thumbs.clone(), thumb_budget_mb());
        let mut app = Self {
            focus,
            cat,
            indexer,
            online: vec![],
            stats: LibraryStats::default(),
            paused: false,
            scanning: HashMap::new(),
            sources: vec![],
            source_counts: HashMap::new(),
            folders: vec![],
            collections: vec![],
            collection_links: vec![],
            folder_shortcuts: HashMap::new(),
            sprees: vec![],
            things: vec![],
            view: View::Desktop,
            back: vec![],
            forward: vec![],
            swipe: HistorySwipe::default(),
            filters: vec![],
            search: String::new(),
            search_focused: false,
            sort: SortKey::CaptureTime,
            descending: true,
            items: vec![],
            view_summary: ViewSummary::default(),
            index_of: HashMap::new(),
            query_gen: 0,
            loading: false,
            needs_requery: false,
            last_requery: Instant::now(),
            selection: HashSet::new(),
            cursor: None,
            anchor: None,
            cell: 168.,
            masonry: Masonry::Rows,
            rects: vec![],
            layout_height: 0.,
            max_tile_height: 0.,
            layout_key: None,
            scroll: ScrollHandle::new(),
            sent_priority: vec![],
            detail: None,
            show_inspector: true,
            thumbs,
            mode: Mode::Browse,
            viewer: None,
            viewer_loading: None,
            viewer_cache: vec![],
            viewer_info: true,
            hover_photo: None,
            selected_folder: None,
            desktop: crate::desktop::Desktop::default(),
            hover_timer: None,
            peek: None,
            inspector_histogram: None,
            histogram_pending: None,
            viewer_zoom: 1.,
            viewer_pan: point(px(0.), px(0.)),
            viewer_drag: None,
            spree: None,
            starting_spree: false,
            menu: None,
            prompt: None,
            toast: None,
            _poll: poll,
            paths,
        };
        app.reload_sidebar();
        app.load_wallpaper(cx);
        app.requery(cx);
        #[cfg(feature = "snapshots")]
        if let Ok(dir) = std::env::var("SHOEBOX_DEMO") {
            crate::demo::start(dir.into(), window, cx);
        }
        Ok(app)
    }

    // ------------------------------------------------------------ data

    pub fn reload_sidebar(&mut self) {
        self.sources = self.cat.sources().unwrap_or_default();
        self.source_counts = self.cat.source_counts().unwrap_or_default();
        self.collections = self.cat.collections().unwrap_or_default();
        self.collection_links = self.cat.collection_links().unwrap_or_default();
        self.folder_shortcuts = crate::desktop::folder_shortcuts(&self.collections, &self.collection_links);
        self.sprees = self.cat.sprees().unwrap_or_default();
        self.things = self.cat.things().unwrap_or_default();
    }

    pub fn current_query(&self) -> Query {
        let mut q = Query::new();
        q.sort = self.sort;
        q.descending = self.descending;
        match &self.view {
            View::All => {}
            View::Desktop => q.filters.push(Filter::Ids(vec![])),
            View::Unsorted => q.filters.push(Filter::Unsorted),
            View::Duplicates => q.filters.push(Filter::HasDuplicates),
            View::Folder(folder) => {
                q.collapse_pairs = false;
                q.filters.push(Filter::Folder {
                    source_id: folder.source_id.clone(),
                    dir: folder.dir.clone(),
                    recursive: false,
                });
            }
            View::Collection(id) => match self.cat.collection_query(*id).ok().flatten() {
                Some(smart) => q.filters.extend(smart.filters),
                None => q.filters.push(Filter::Collection(*id)),
            },
            View::Thing(id) => q.filters.push(Filter::Thing(*id)),
        }
        q.filters.extend(self.filters.iter().cloned());
        let s = self.search.trim();
        if !s.is_empty() {
            q.filters.push(Filter::Text(s.to_string()));
        }
        q
    }

    /// Re-run the grid query on a background thread.
    pub fn requery(&mut self, cx: &mut Context<Self>) {
        self.query_gen += 1;
        let generation = self.query_gen;
        self.loading = true;
        self.needs_requery = false;
        self.last_requery = Instant::now();
        let q = self.current_query();
        let sources = match &self.view {
            View::Folder(folder) => vec![folder.source_id.clone()],
            View::Desktop => self.sources.iter().map(|s| s.id.clone()).collect(),
            _ => vec![],
        };
        let path = self.paths.catalog.clone();
        let dev = self.paths.device_id.clone();
        let task = cx.background_executor().spawn(async move {
            let c = Catalog::open(&path, &dev)?;
            let tree = sources.iter().map(|id| c.folder_tree(id)).collect::<anyhow::Result<Vec<_>>>()?;
            let items = c.query_grid(&q)?;
            let summary = ViewSummary::from_items(&items);
            anyhow::Ok((items, tree, summary))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if generation != this.query_gen {
                    return;
                }
                this.loading = false;
                match result {
                    Ok((items, tree, summary)) => {
                        this.set_items(items);
                        this.folders = tree;
                        this.view_summary = summary;
                    }
                    Err(e) => this.toast(format!("Query failed: {e}")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn set_items(&mut self, items: Vec<GridItem>) {
        let cursor_id = self.cursor.and_then(|i| self.items.get(i)).map(|g| g.id);
        let anchor_id = self.anchor.and_then(|i| self.items.get(i)).map(|g| g.id);
        self.items = items;
        self.layout_key = None;
        self.index_of = self.items.iter().enumerate().map(|(i, g)| (g.id, i)).collect();
        if self.peek.as_ref().is_some_and(|peek| !self.index_of.contains_key(&peek.id)) {
            self.peek = None;
        }
        self.selection.retain(|id| self.index_of.contains_key(id));
        self.cursor = cursor_id.and_then(|id| self.index_of.get(&id).copied());
        self.anchor = anchor_id.and_then(|id| self.index_of.get(&id).copied());
    }

    pub fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        if self.view != view {
            self.back.push(self.view.clone());
            self.forward.clear();
            self.show_view(view, cx);
        }
    }

    pub fn navigate(&mut self, forward: bool, cx: &mut Context<Self>) {
        let (from, to) = if forward { (&mut self.forward, &mut self.back) } else { (&mut self.back, &mut self.forward) };
        if let Some(view) = from.pop() {
            to.push(self.view.clone());
            self.show_view(view, cx);
        }
    }

    pub fn folder_collection(&self, folder: &FolderRef) -> Option<i64> {
        self.folder_shortcuts.get(folder).copied()
    }

    pub fn open_folder(&mut self, folder: FolderRef, cx: &mut Context<Self>) {
        let view = self.folder_collection(&folder).map(View::Collection).unwrap_or(View::Folder(folder));
        self.set_view(view, cx);
    }

    fn show_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        self.selected_folder = None;
        self.desktop.cancel_selection();
        self.hover_photo = None;
        self.peek = None;
        self.folders.clear();
        self.items.clear();
        self.view_summary = ViewSummary::default();
        self.layout_key = None;
        self.index_of.clear();
        self.selection.clear();
        self.cursor = None;
        self.anchor = None;
        self.detail = None;
        self.menu = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.requery(cx);
        cx.notify();
    }

    pub fn refresh_detail(&mut self) {
        self.detail = self.cursor_id().and_then(|id| self.cat.asset_detail(id).ok().flatten());
    }

    /// Changes made from the UI thread: refresh affected rows immediately.
    pub fn refresh_items(&mut self, ids: &[AssetId]) {
        if let Ok(rows) = self.cat.grid_items(ids) {
            for r in rows {
                if let Some(&i) = self.index_of.get(&r.id) {
                    if (self.items[i].width, self.items[i].height) != (r.width, r.height) {
                        self.layout_key = None;
                    }
                    if self.items[i].taken_at != r.taken_at || self.items[i].kind != r.kind {
                        self.needs_requery = true;
                    }
                    self.items[i] = r;
                }
            }
        }
        self.refresh_detail();
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    pub fn change_collection(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&Catalog) -> anyhow::Result<()> + Send + 'static,
    ) {
        let path = self.paths.catalog.clone();
        let device = self.paths.device_id.clone();
        let task = cx.background_executor().spawn(async move {
            let catalog = Catalog::open(&path, &device)?;
            change(&catalog)?;
            catalog.rebuild_members()?;
            anyhow::Ok(())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    this.toast(format!("Could not update collection: {error}"));
                }
                this.reload_sidebar();
                this.refresh_detail();
                this.requery(cx);
                cx.notify();
            });
        }).detach();
    }

    // ------------------------------------------------------------ background tick

    fn tick(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        let mut indexed: Vec<AssetId> = vec![];
        let mut sidebar = false;
        while let Ok(ev) = self.indexer.events().try_recv() {
            changed = true;
            match ev {
                Event::Scanning { source_id, found } => {
                    self.scanning.insert(source_id, found);
                    self.needs_requery = true;
                }
                Event::ScanDone { source_id, stats } => {
                    self.scanning.remove(&source_id);
                    self.needs_requery = true;
                    sidebar = true;
                    if stats.new > 0 {
                        self.toast(format!("Found {} new photos", stats.new));
                    }
                }
                Event::Indexed(ids) => indexed.extend(ids),
                Event::Stats(s) => self.stats = s,
                Event::Online(ids) => {
                    self.online = ids;
                    sidebar = true;
                }
                Event::Error(e) => {
                    log::warn!("{e}");
                    self.toast(e);
                }
            }
        }
        if !indexed.is_empty() {
            let mut unknown = false;
            for id in &indexed {
                self.thumbs.invalidate(*id);
                if !self.index_of.contains_key(id) {
                    unknown = true;
                }
            }
            self.refresh_items(&indexed);
            // Metadata changes sort order (dates arrive), and merges change ids.
            if unknown || self.sort == SortKey::CaptureTime {
                self.needs_requery = true;
            }
        }
        if sidebar {
            self.reload_sidebar();
        }
        if self.needs_requery && self.last_requery.elapsed() > Duration::from_millis(1500) {
            self.requery(cx);
        }
        if let Some((_, t)) = &self.toast {
            if t.elapsed() > Duration::from_secs(4) {
                self.toast = None;
                changed = true;
            }
        }
        if let Some(s) = &mut self.spree {
            if s.flash.as_ref().is_some_and(|f| f.2.elapsed() > Duration::from_millis(450)) {
                s.flash = None;
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    }

    pub fn on_visible(&mut self, visible: &[usize], cx: &mut Context<Self>) {
        let ids: Vec<AssetId> = visible.iter().filter_map(|&i| self.items.get(i))
            .filter(|g| g.stage != IndexStage::Analysed)
            .map(|g| g.id)
            .collect();
        if ids != self.sent_priority {
            self.sent_priority = ids.clone();
            self.indexer.send(Command::Priority(ids));
        }
        self.pump_thumbs(cx);
    }

    pub fn pump_thumbs(&mut self, cx: &mut Context<Self>) {
        let Some((batch, ctx)) = self.thumbs.take_batch(24) else { return };
        let task = cx.background_executor().spawn(async move { ctx.load(batch) });
        cx.spawn(async move |this, cx| {
            let results = task.await;
            this.update(cx, |this, cx| {
                this.thumbs.finish(results);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ------------------------------------------------------------ sources

    pub fn add_folder(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Add to Shoebox".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            this.update(cx, |this, cx| {
                for p in paths {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().into_owned());
                    let removable = is_removable(&p);
                    match this.cat.add_source(&name, &p.to_string_lossy(), removable) {
                        Ok(s) => this.indexer.send(Command::Scan(s.id)),
                        Err(e) => this.toast(format!("Could not add folder: {e}")),
                    }
                }
                this.reload_sidebar();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn relink_source(&mut self, id: String, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Locate folder".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(p) = paths.into_iter().next() else { return };
            this.update(cx, |this, cx| {
                if this.cat.relink_source(&id, &p.to_string_lossy()).is_ok() {
                    this.indexer.send(Command::Scan(id.clone()));
                }
                this.reload_sidebar();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ------------------------------------------------------------ selection

    pub fn cursor_id(&self) -> Option<AssetId> {
        self.cursor.and_then(|i| self.items.get(i)).map(|g| g.id)
    }

    /// Selected ids in grid order; falls back to the cursor.
    pub fn selected_ids(&self) -> Vec<AssetId> {
        if self.selection.is_empty() {
            return self.cursor_id().into_iter().collect();
        }
        let mut v: Vec<(usize, AssetId)> =
            self.selection.iter().filter_map(|id| self.index_of.get(id).map(|i| (*i, *id))).collect();
        v.sort_unstable();
        v.into_iter().map(|x| x.1).collect()
    }

    pub fn click_item(&mut self, ix: usize, mods: Modifiers, count: usize, cx: &mut Context<Self>) {
        self.menu = None;
        self.selected_folder = None;
        self.search_focused = false;
        let Some(id) = self.items.get(ix).map(|g| g.id) else { return };
        if mods.shift {
            let a = self.anchor.or(self.cursor).unwrap_or(ix);
            let (lo, hi) = (a.min(ix), a.max(ix));
            if !(mods.platform || mods.control) {
                self.selection.clear();
            }
            for i in lo..=hi {
                self.selection.insert(self.items[i].id);
            }
        } else if mods.platform || mods.control {
            if !self.selection.remove(&id) {
                self.selection.insert(id);
            }
            self.anchor = Some(ix);
        } else {
            self.selection.clear();
            self.selection.insert(id);
            self.anchor = Some(ix);
        }
        self.cursor = Some(ix);
        self.refresh_detail();
        if count >= 2 {
            self.open_viewer(cx);
        }
        cx.notify();
    }

    fn move_cursor(&mut self, delta: isize, extend: bool, cx: &mut Context<Self>) {
        if self.items.is_empty() {
            return;
        }
        let cur = self.cursor.unwrap_or(0) as isize;
        let next = if self.cursor.is_none() { 0 } else { (cur + delta).clamp(0, self.items.len() as isize - 1) as usize };
        if extend {
            let a = self.anchor.unwrap_or(cur as usize);
            self.selection.clear();
            for i in a.min(next)..=a.max(next) {
                self.selection.insert(self.items[i].id);
            }
        } else {
            self.selection.clear();
            self.selection.insert(self.items[next].id);
            self.anchor = Some(next);
        }
        self.cursor = Some(next);
        self.scroll_to_photo(next);
        self.refresh_detail();
        if self.mode == Mode::Viewer {
            self.reset_viewer_transform();
            self.load_viewer(cx);
        }
        cx.notify();
    }

    // ------------------------------------------------------------ culling

    pub fn rate(&mut self, r: u8, cx: &mut Context<Self>) {
        let ids = self.selected_ids();
        if ids.is_empty() {
            return;
        }
        let _ = self.cat.set_rating(&ids, r);
        self.refresh_items(&ids);
        cx.notify();
    }

    pub fn label(&mut self, l: ColorLabel, cx: &mut Context<Self>) {
        let ids = self.selected_ids();
        if ids.is_empty() {
            return;
        }
        let current = self.detail.as_ref().map(|d| d.color_label);
        let l = if current == Some(l) { ColorLabel::None } else { l };
        let _ = self.cat.set_color_label(&ids, l);
        self.refresh_items(&ids);
        cx.notify();
    }

    pub fn trash_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.selected_ids();
        if ids.is_empty() {
            return;
        }
        let files: Vec<PathBuf> = ids
            .iter()
            .flat_map(|id| self.cat.files_of(*id).unwrap_or_default())
            .filter(|f| self.online.contains(&f.source_id))
            .map(|f| PathBuf::from(f.abs_path))
            .collect();
        let msg = format!("Move {} photo{} to the trash?", ids.len(), if ids.len() == 1 { "" } else { "s" });
        let detail = format!(
            "{} file{} (including RAW+JPEG siblings and copies) will go to the {}. You can restore them from there.",
            files.len(),
            if files.len() == 1 { "" } else { "s" },
            if cfg!(windows) { "Recycle Bin" } else { "Trash" }
        );
        let answer = window.prompt(PromptLevel::Warning, &msg, Some(&detail), &["Move to Trash", "Cancel"], cx);
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let res = shoebox_index::fileops::move_to_trash(&files);
            this.update(cx, |this, cx| {
                match res {
                    Ok(()) => {
                        let _ = this.cat.forget_assets(&ids);
                        this.toast(format!("Moved {} to the trash", ids.len()));
                        this.selection.clear();
                        this.requery(cx);
                        this.reload_sidebar();
                    }
                    Err(e) => this.toast(format!("Could not delete: {e}")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ------------------------------------------------------------ viewer

    pub fn begin_peek(&mut self, id: AssetId, origin: Point<Pixels>, cx: &mut Context<Self>) {
        self.peek = Some(HoverPreview { id, origin, detail: None });
        let path = self.paths.catalog.clone();
        let device = self.paths.device_id.clone();
        let details = cx.background_executor().spawn(async move {
            Catalog::open(&path, &device).and_then(|c| c.asset_detail(id))
        });
        cx.spawn(async move |this, cx| {
            if let Ok(detail) = details.await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(peek) = this.peek.as_mut().filter(|p| p.id == id) {
                        peek.detail = detail;
                        cx.notify();
                    }
                });
            }
        }).detach();
        self.fetch_viewer(id, false, cx);
        cx.notify();
    }

    pub fn peek_image(&self, id: AssetId) -> Option<std::sync::Arc<RenderImage>> {
        self.viewer_cache.iter().find(|v| v.id == id).map(|v| v.image.clone())
    }

    pub fn commit_peek(&mut self, id: AssetId, zoom_delta: f32, cx: &mut Context<Self>) {
        if let Some(&index) = self.index_of.get(&id) {
            self.click_item(index, Modifiers::default(), 2, cx);
            if zoom_delta > 0. {
                self.zoom_viewer(zoom_delta, cx);
            }
        }
    }

    pub fn open_viewer(&mut self, cx: &mut Context<Self>) {
        if self.cursor.is_none() && !self.items.is_empty() {
            self.cursor = Some(0);
        }
        if self.cursor.is_none() {
            return;
        }
        self.hover_photo = None;
        self.peek = None;
        self.reset_viewer_transform();
        self.mode = Mode::Viewer;
        self.refresh_detail();
        self.load_viewer(cx);
        cx.notify();
    }

    pub fn close_overlay(&mut self, cx: &mut Context<Self>) {
        if let Mode::Spree(_) = self.mode {
            self.spree = None;
            self.prompt = None;
            self.change_collection(cx, |_| Ok(()));
        }
        self.mode = Mode::Browse;
        self.viewer = None;
        self.viewer_loading = None;
        if let Some(c) = self.cursor {
            self.scroll_to_photo(c);
        }
        cx.notify();
    }

    /// The asset the full-screen view is showing.
    pub fn viewer_asset(&self) -> Option<AssetId> {
        match &self.mode {
            Mode::Viewer => self.cursor_id(),
            Mode::Spree(_) => self.spree.as_ref().and_then(|s| s.items.get(s.spree.cursor as usize).copied()),
            Mode::Browse => None,
        }
    }

    pub fn load_viewer(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.viewer_asset() else { return };
        if let Some(pos) = self.viewer_cache.iter().position(|v| v.id == id) {
            let v = self.viewer_cache.remove(pos);
            self.viewer = Some(ViewerImage { id: v.id, image: v.image.clone(), histogram: v.histogram.clone(), full: v.full });
            self.viewer_cache.push(v);
        } else if self.viewer.as_ref().is_some_and(|v| v.id != id) {
            self.viewer = None;
        }
        self.fetch_viewer(id, true, cx);
        // Prefetch neighbours so arrowing through a shoot is instant.
        for n in self.viewer_neighbours(id) {
            self.fetch_viewer(n, false, cx);
        }
    }

    fn viewer_neighbours(&self, id: AssetId) -> Vec<AssetId> {
        let list: Vec<AssetId> = match &self.mode {
            Mode::Spree(_) => self.spree.as_ref().map(|s| s.items.clone()).unwrap_or_default(),
            _ => return self.index_of.get(&id).map(|&i| {
                [i + 1, i + 2, i.wrapping_sub(1)].iter().filter_map(|j| self.items.get(*j)).map(|g| g.id).collect()
            }).unwrap_or_default(),
        };
        let i = list.iter().position(|x| *x == id).unwrap_or(0);
        [i + 1, i + 2].iter().filter_map(|j| list.get(*j).copied()).collect()
    }

    pub(crate) fn fetch_viewer(&mut self, id: AssetId, show: bool, cx: &mut Context<Self>) {
        if self.viewer_cache.iter().any(|v| v.id == id) {
            if show && self.viewer.as_ref().map(|v| v.id) != Some(id) {
                self.load_viewer(cx);
            }
            return;
        }
        if show {
            if self.viewer_loading == Some(id) {
                return;
            }
            self.viewer_loading = Some(id);
        }
        let (cat, th, dev, online) =
            (self.paths.catalog.clone(), self.paths.thumbs.clone(), self.paths.device_id.clone(), self.online.clone());
        let max = 2560usize;
        let task = cx
            .background_executor()
            .spawn(async move { images::load_viewer_image(cat, th, dev, online, id, max) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| {
                if this.viewer_loading == Some(id) {
                    this.viewer_loading = None;
                }
                match res {
                    Ok(v) => {
                        if this.viewer_asset() == Some(id) {
                            this.viewer = Some(ViewerImage { id, image: v.image.clone(), histogram: v.histogram.clone(), full: v.full });
                        }
                        this.viewer_cache.push(v);
                        if this.viewer_cache.len() > 6 {
                            let old = this.viewer_cache.remove(0);
                            if this.viewer.as_ref().map(|v| v.id) != Some(old.id) {
                                this.thumbs.evicted.push(old.image);
                            }
                        }
                    }
                    Err(e) if show && this.viewer_asset() == Some(id) => this.toast(format!("{e}")),
                    Err(_) => {}
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ------------------------------------------------------------ sprees

    pub fn start_spree(&mut self, query: Query, label: String, cx: &mut Context<Self>) {
        if self.starting_spree {
            return;
        }
        self.starting_spree = true;
        self.menu = None;
        let name = format!("{label} · {}", crate::theme::fmt_time(shoebox_core::hlc::now_millis()));
        let path = self.paths.catalog.clone();
        let device = self.paths.device_id.clone();
        let task = cx.background_executor().spawn(async move {
            Catalog::open(&path, &device)?.create_spree(&name, &query, &NewBucket::swipe_pair())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.starting_spree = false;
                match result {
                    Ok(id) => {
                        this.reload_sidebar();
                        this.open_spree(id, cx);
                    }
                    Err(error) => this.toast(error.to_string()),
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    pub fn start_visible_spree(&mut self, cx: &mut Context<Self>) {
        let (mut query, label) = if !self.selection.is_empty() {
            (Query::new().with(Filter::Ids(self.selected_ids())), format!("{} selection", self.view_title()))
        } else if self.view == View::Desktop {
            (Query::new().with(Filter::Unsorted), "Unfiled photos".to_owned())
        } else {
            (self.current_query(), self.view_title())
        };
        query.sort = self.sort;
        query.descending = self.descending;
        if !self.selection.is_empty() {
            query.collapse_pairs = false;
        }
        self.start_spree(query, label, cx);
    }

    pub fn inline_spree_rename(&self) -> bool {
        matches!((&self.mode, self.prompt.as_ref().map(|p| &p.kind)),
            (Mode::Spree(open), Some(PromptKind::RenameSpree(edit))) if open == edit)
    }

    pub fn open_spree(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(spree) = self.cat.spree(id).ok().flatten() else { return };
        let items = self.cat.spree_items(id).unwrap_or_default();
        let decisions = self.cat.spree_decisions(id).unwrap_or_default();
        if items.is_empty() {
            self.toast("This spree has no photos");
            return;
        }
        self.spree = Some(SpreeState { spree, items, decisions, flash: None });
        self.mode = Mode::Spree(id);
        self.menu = None;
        self.viewer = None;
        self.load_viewer(cx);
        cx.notify();
    }

    pub fn spree_decide(&mut self, bucket: Option<i64>, cx: &mut Context<Self>) {
        let Some(s) = &mut self.spree else { return };
        let Some(&asset) = s.items.get(s.spree.cursor as usize) else { return };
        let sid = s.spree.id;
        match self.cat.spree_decide(sid, asset, bucket) {
            Ok(_) => {
                let (color, label) = match bucket.and_then(|b| s.spree.buckets.iter().find(|x| x.id == b)) {
                    Some(b) => (crate::theme::hex(&b.color), b.name.clone()),
                    None => (crate::theme::c::muted(), "Skipped".to_string()),
                };
                s.flash = Some((color, label, Instant::now()));
                self.reload_spree(cx);
            }
            Err(e) => self.toast(format!("{e}")),
        }
    }

    pub fn spree_undo(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &self.spree else { return };
        if let Ok(Some(_)) = self.cat.spree_undo(s.spree.id) {
            if let Some(s) = &mut self.spree {
                s.flash = Some((crate::theme::c::text2(), "Undone".into(), Instant::now()));
            }
            self.reload_spree(cx);
        }
    }

    pub fn spree_step(&mut self, delta: i64, cx: &mut Context<Self>) {
        let Some(s) = &mut self.spree else { return };
        let next = (s.spree.cursor + delta).clamp(0, s.items.len() as i64 - 1);
        let _ = self.cat.spree_set_cursor(s.spree.id, next);
        s.spree.cursor = next;
        self.load_viewer(cx);
        cx.notify();
    }

    fn reload_spree(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &mut self.spree else { return };
        if let Ok(Some(sp)) = self.cat.spree(s.spree.id) {
            s.spree = sp;
        }
        s.decisions = self.cat.spree_decisions(s.spree.id).unwrap_or_default();
        self.load_viewer(cx);
        cx.notify();
    }

    pub fn complete_spree(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &self.spree else { return };
        let id = s.spree.id;
        match self.cat.complete_spree(id) {
            Ok(()) => {
                self.toast("Spree archived. Draft groups stay in the spree.");
                self.close_overlay(cx);
                self.reload_sidebar();
            }
            Err(error) => self.toast(error.to_string()),
        }
        cx.notify();
    }

    pub fn reopen_spree(&mut self, id: i64, cx: &mut Context<Self>) {
        match self.cat.reopen_spree(id) {
            Ok(()) => {
                self.reload_sidebar();
                self.open_spree(id, cx);
            }
            Err(error) => self.toast(error.to_string()),
        }
        cx.notify();
    }

    pub fn open_saved_bucket(&mut self, id: i64, name: String, cx: &mut Context<Self>) {
        match self.cat.promote_collection(id, &name) {
            Ok(()) => {
                self.close_overlay(cx);
                self.reload_sidebar();
                self.set_view(View::Collection(id), cx);
            }
            Err(error) => self.toast(error.to_string()),
        }
        cx.notify();
    }

    // ------------------------------------------------------------ prompts

    pub fn open_prompt(&mut self, kind: PromptKind, title: &str, text: &str, cx: &mut Context<Self>) {
        self.menu = None;
        let replace_on_type = matches!((&self.mode, &kind), (Mode::Spree(_), PromptKind::RenameSpree(_)));
        self.prompt = Some(TextPrompt { kind, title: title.into(), text: text.into(), replace_on_type });
        cx.notify();
    }

    pub(crate) fn submit_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.prompt.take() else { return };
        let name = p.text.trim().to_string();
        if name.is_empty() {
            cx.notify();
            return;
        }
        let res = self.apply_prompt(p.kind, &name, cx);
        if let Err(e) = res {
            self.toast(format!("{e}"));
        }
        self.reload_sidebar();
        self.refresh_detail();
        self.requery(cx);
        cx.notify();
    }

    fn apply_prompt(&mut self, kind: PromptKind, name: &str, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let name = name.to_string();
        {
            match kind {
                PromptKind::NewFolderCollection(folder) => {
                    self.change_collection(cx, move |catalog| {
                        let id = catalog.create_collection(&name, CollectionKind::Manual, None)?;
                        catalog.link_folder(id, &folder)
                    });
                }
                PromptKind::NewCollection { assets } => {
                    self.change_collection(cx, move |catalog| {
                        let id = catalog.create_collection(&name, CollectionKind::Manual, None)?;
                        catalog.add_to_collection(id, &assets)
                    });
                }
                PromptKind::RenameCollection(id) => self.cat.rename_collection(id, &name)?,
                PromptKind::KeepCollection(id) => {
                    self.cat.promote_collection(id, &name)?;
                    self.reload_spree(cx);
                }
                PromptKind::NewThing { assets, kind } => {
                    let id = self.cat.create_thing(&name, kind)?;
                    self.cat.tag(&assets, id)?;
                }
                PromptKind::RenameSpree(id) => {
                    self.cat.rename_spree(id, &name)?;
                    self.reload_spree(cx);
                }
            }
            Ok(())
        }
    }

    // ------------------------------------------------------------ keyboard

    pub fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let key = ks.key.as_str();
        let m = ks.modifiers;
        let cmd = m.platform || m.control;

        // Text entry first.
        if let Some(p) = &mut self.prompt {
            match key {
                "escape" => self.prompt = None,
                "enter" => self.submit_prompt(cx),
                "a" if cmd => p.replace_on_type = true,
                "backspace" if cmd || p.replace_on_type => {
                    p.text.clear();
                    p.replace_on_type = false;
                }
                "backspace" => {
                    p.text.pop();
                }
                _ => {
                    if let Some(ch) = ks.key_char.as_ref().filter(|_| !cmd) {
                        if p.replace_on_type {
                            p.text.clear();
                            p.replace_on_type = false;
                        }
                        p.text.push_str(ch);
                    }
                }
            }
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if self.search_focused {
            let before = self.search.clone();
            match key {
                "escape" => {
                    self.search_focused = false;
                    if !self.search.is_empty() {
                        self.search.clear();
                    }
                }
                "enter" | "down" => self.search_focused = false,
                "backspace" if cmd => self.search.clear(),
                "backspace" => {
                    self.search.pop();
                }
                _ => {
                    if let Some(ch) = ks.key_char.as_ref().filter(|_| !cmd) {
                        self.search.push_str(ch);
                    }
                }
            }
            if before != self.search {
                self.requery(cx);
            }
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if self.menu.is_some() && key == "escape" {
            self.menu = None;
            cx.notify();
            return;
        }
        if self.peek.is_some() && key == "escape" {
            self.peek = None;
            cx.notify();
            return;
        }

        match self.mode.clone() {
            Mode::Spree(_) => self.on_spree_key(key, cmd, window, cx),
            Mode::Viewer => self.on_viewer_key(key, m, window, cx),
            Mode::Browse => self.on_browse_key(key, m, window, cx),
        }
    }

    fn culling_key(&mut self, key: &str, cmd: bool, cx: &mut Context<Self>) -> bool {
        if cmd {
            return false;
        }
        match key {
            "0" | "1" | "2" | "3" | "4" | "5" => self.rate(key.parse().unwrap(), cx),
            "6" => self.label(ColorLabel::Red, cx),
            "7" => self.label(ColorLabel::Yellow, cx),
            "8" => self.label(ColorLabel::Green, cx),
            "9" => self.label(ColorLabel::Blue, cx),
            _ => return false,
        }
        true
    }

    fn on_browse_key(&mut self, key: &str, m: Modifiers, window: &mut Window, cx: &mut Context<Self>) {
        let cmd = m.platform || m.control;
        if m.alt && matches!(key, "left" | "right") {
            self.navigate(key == "right", cx);
            return;
        }
        if self.view == View::Desktop && self.desktop_key(key, m, window, cx) {
            return;
        }
        if self.culling_key(key, cmd, cx) {
            return;
        }
        match key {
            "left" => self.move_cursor(-1, m.shift, cx),
            "right" => self.move_cursor(1, m.shift, cx),
            "up" | "down" => {
                let dir = if key == "up" { layout::Dir::Up } else { layout::Dir::Down };
                if let Some(current) = self.cursor {
                    if let Some(next) = layout::neighbor(&self.rects, current, dir) {
                        self.move_cursor(next as isize - current as isize, m.shift, cx);
                    }
                } else {
                    self.move_cursor(0, m.shift, cx);
                }
            }
            "home" => self.move_cursor(-(self.items.len() as isize), m.shift, cx),
            "end" => self.move_cursor(self.items.len() as isize, m.shift, cx),
            "enter" | "space" => {
                if let Some(folder) = self.selected_folder.clone() {
                    self.open_folder(folder, cx);
                } else {
                    self.open_viewer(cx);
                }
            }
            "a" if cmd => {
                self.selection = self.items.iter().map(|g| g.id).collect();
                cx.notify();
            }
            "f" if cmd => {
                self.search_focused = true;
                cx.notify();
            }
            "/" => {
                self.search_focused = true;
                cx.notify();
            }
            "escape" => {
                if !self.selection.is_empty() {
                    self.selection.clear();
                } else if !self.filters.is_empty() || !self.search.is_empty() {
                    self.filters.clear();
                    self.search.clear();
                    self.requery(cx);
                }
                cx.notify();
            }
            "i" => {
                self.show_inspector = !self.show_inspector;
                cx.notify();
            }
            "=" | "+" => self.zoom_grid(1.2, cx),
            "-" => self.zoom_grid(1.0 / 1.2, cx),
            "backspace" | "delete" => self.trash_selected(window, cx),
            "n" if cmd => {
                let ids = self.selected_ids();
                self.open_prompt(PromptKind::NewCollection { assets: ids }, "New collection", "", cx);
            }
            _ => {}
        }
    }

    pub fn zoom_grid(&mut self, f: f32, cx: &mut Context<Self>) {
        self.cell = (self.cell * f).clamp(96., 420.);
        cx.notify();
    }

    pub fn reset_viewer_transform(&mut self) {
        self.viewer_zoom = 1.;
        self.viewer_pan = point(px(0.), px(0.));
        self.viewer_drag = None;
    }

    pub fn zoom_viewer(&mut self, delta: f32, cx: &mut Context<Self>) {
        let previous = self.viewer_zoom;
        self.viewer_zoom = (self.viewer_zoom * (delta * 0.003).exp()).clamp(1., 8.);
        if self.viewer_zoom == 1. {
            self.reset_viewer_transform();
        } else if self.viewer_zoom < previous {
            let ratio = (self.viewer_zoom - 1.) / (previous - 1.);
            self.viewer_pan = point(self.viewer_pan.x * ratio, self.viewer_pan.y * ratio);
        }
        cx.notify();
    }

    pub fn browse_scroll(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        if self.mode != Mode::Browse || self.menu.is_some() || self.prompt.is_some() {
            return;
        }
        let delta = ev.delta.pixel_delta(px(28.));
        if let Some(forward) = self.swipe.push(delta.x.into(), delta.y.into(), Instant::now()) {
            self.navigate(forward, cx);
        }
    }

    fn scroll_to_photo(&self, index: usize) {
        if let Some(rect) = self.rects.get(index) {
            let height = f32::from(self.scroll.bounds().size.height);
            let top = -f32::from(self.scroll.offset().y);
            if rect.y < top || rect.bottom() > top + height {
                let target = (rect.cy() - height / 2.).clamp(0., (self.layout_height - height).max(0.));
                self.scroll.set_offset(point(px(0.), px(-target)));
            }
        }
    }

    fn on_viewer_key(&mut self, key: &str, m: Modifiers, _window: &mut Window, cx: &mut Context<Self>) {
        let cmd = m.platform || m.control;
        if self.culling_key(key, cmd, cx) {
            return;
        }
        match key {
            "left" | "up" => self.move_cursor(-1, false, cx),
            "right" | "down" | "space" => self.move_cursor(1, false, cx),
            "escape" | "enter" => self.close_overlay(cx),
            "i" => {
                self.viewer_info = !self.viewer_info;
                cx.notify();
            }
            _ => {}
        }
    }

    fn on_spree_key(&mut self, key: &str, cmd: bool, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &self.spree else { return };
        if key == "f2" {
            let (id, name) = (s.spree.id, s.spree.name.clone());
            self.open_prompt(PromptKind::RenameSpree(id), "Rename spree", &name, cx);
            return;
        }
        if s.spree.status == SpreeStatus::Completed {
            match key {
                "left" | "up" => self.spree_step(-1, cx),
                "right" | "down" => self.spree_step(1, cx),
                "escape" => self.close_overlay(cx),
                _ => {}
            }
            return;
        }
        if (key == "z" && cmd) || key == "backspace" {
            self.spree_undo(cx);
            return;
        }
        let bucket = s.spree.buckets.iter().find(|b| b.key == key).map(|b| b.id);
        match (bucket, key) {
            (Some(b), _) => self.spree_decide(Some(b), cx),
            (None, "down") | (None, "s") => self.spree_decide(None, cx),
            (None, "up") => self.spree_step(-1, cx),
            (None, "escape") => self.close_overlay(cx),
            _ => {}
        }
    }
}

fn thumb_budget_mb() -> usize {
    std::env::var("SHOEBOX_THUMB_MB").ok().and_then(|v| v.parse().ok()).unwrap_or(160)
}

/// Heuristic: things under /Volumes, /media, /run/media or a non-system drive letter.
fn is_removable(p: &std::path::Path) -> bool {
    let s = p.to_string_lossy();
    if cfg!(windows) {
        !s.to_ascii_uppercase().starts_with("C:")
    } else {
        s.starts_with("/Volumes/") || s.starts_with("/media/") || s.starts_with("/run/media/")
    }
}

