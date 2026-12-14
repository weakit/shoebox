//! Desktop-only interaction state. Icon positions never change source paths.

use crate::{app::ShoeboxApp, images};
use gpui::{prelude::*, *};
use shoebox_core::{Collection, CollectionLink, FolderRef, LinkTarget, Rect};
use std::{collections::{HashMap, HashSet}, path::Path, sync::Arc};

#[derive(Default)]
pub struct Desktop {
    pub wallpaper: Option<Arc<RenderImage>>,
    wallpaper_revision: u64,
    pub compact: bool,
    pub by_count: bool,
    pub scroll: ScrollHandle,
    pub selected: HashSet<FolderRef>,
    pub tiles: Vec<(FolderRef, Rect)>,
    positions: HashMap<FolderRef, (f32, f32)>,
    gesture: Option<Gesture>,
    pub marquee: Option<Rect>,
    pub moved: bool,
}

enum Gesture {
    Select { start: (f32, f32), previous: HashSet<FolderRef> },
    Move { start: (f32, f32), icons: Vec<(FolderRef, Rect)> },
}

impl Desktop {
    pub fn arrange(&mut self, by_count: bool) {
        self.by_count = by_count;
        self.positions.clear();
    }

    pub fn toggle_size(&mut self) {
        self.compact = !self.compact;
        self.positions.clear();
    }

    pub fn cancel_selection(&mut self) {
        self.selected.clear();
        self.finish();
        self.moved = false;
    }

    pub fn tile(&self, folder: &FolderRef, index: usize, width: f32) -> Rect {
        let (w, h) = if self.compact { (116., 112.) } else { (142., 128.) };
        let columns = ((width - 12.) / (w + 8.)).floor().max(1.) as usize;
        let (x, y) = self.positions.get(folder).copied().unwrap_or((
            6. + (index % columns) as f32 * (w + 8.),
            6. + (index / columns) as f32 * (h + 8.),
        ));
        Rect { x: x.clamp(0., (width - w).max(0.)), y, w, h }
    }

    fn local(&self, position: Point<Pixels>) -> (f32, f32) {
        let origin = self.scroll.bounds().origin + self.scroll.offset();
        (f32::from(position.x - origin.x), f32::from(position.y - origin.y))
    }

    pub fn begin_selection(&mut self, ev: &MouseDownEvent) {
        let previous = if ev.modifiers.shift || ev.modifiers.platform || ev.modifiers.control {
            self.selected.clone()
        } else {
            self.selected.clear();
            HashSet::new()
        };
        self.moved = false;
        self.gesture = Some(Gesture::Select { start: self.local(ev.position), previous });
    }

    pub fn begin_move(&mut self, folder: &FolderRef, ev: &MouseDownEvent, anchor: Option<&FolderRef>) {
        if ev.modifiers.shift {
            if let (Some(a), Some(b)) = (
                anchor.and_then(|f| self.tiles.iter().position(|(id, _)| id == f)),
                self.tiles.iter().position(|(id, _)| id == folder),
            ) {
                self.selected.extend(self.tiles[a.min(b)..=a.max(b)].iter().map(|(id, _)| id.clone()));
            } else {
                self.selected.insert(folder.clone());
            }
        } else if ev.modifiers.platform || ev.modifiers.control {
            if !self.selected.remove(folder) {
                self.selected.insert(folder.clone());
            }
        } else if !self.selected.contains(folder) {
            self.selected = HashSet::from([folder.clone()]);
        }
        self.moved = false;
        self.gesture = Some(Gesture::Move {
            start: self.local(ev.position),
            icons: self.tiles.iter().filter(|(id, _)| self.selected.contains(id)).cloned().collect(),
        });
    }

    pub fn motion(&mut self, ev: &MouseMoveEvent) -> bool {
        if ev.pressed_button != Some(MouseButton::Left) {
            return self.finish();
        }
        let (x, y) = self.local(ev.position);
        let Some(gesture) = &self.gesture else { return false };
        let (sx, sy) = match gesture { Gesture::Select { start, .. } | Gesture::Move { start, .. } => *start };
        if !self.moved && (x - sx).hypot(y - sy) < 4. {
            return false;
        }
        self.moved = true;
        match gesture {
            Gesture::Select { previous, .. } => {
                let rect = Rect { x: x.min(sx), y: y.min(sy), w: (x - sx).abs(), h: (y - sy).abs() };
                self.selected.clone_from(previous);
                self.selected.extend(self.tiles.iter().filter(|(_, tile)| overlaps(rect, *tile)).map(|(id, _)| id.clone()));
                self.marquee = Some(rect);
            }
            Gesture::Move { icons, .. } => {
                let size = self.scroll.bounds().size;
                let width = f32::from(size.width);
                let bottom = f32::from(size.height - self.scroll.offset().y);
                for (id, tile) in icons {
                    self.positions.insert(id.clone(), (
                        (tile.x + x - sx).clamp(0., (width - tile.w).max(0.)),
                        (tile.y + y - sy).clamp(0., (bottom - tile.h).max(0.)),
                    ));
                }
            }
        }
        true
    }

    pub fn finish(&mut self) -> bool {
        self.marquee = None;
        self.gesture.take().is_some()
    }
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

pub fn folder_shortcuts(collections: &[Collection], links: &[CollectionLink]) -> HashMap<FolderRef, i64> {
    let mut single = HashMap::new();
    for link in links {
        single.entry(link.collection_id)
            .and_modify(|target| *target = None)
            .or_insert(match &link.target {
                LinkTarget::Folder(folder) => Some(folder),
                LinkTarget::Collection(_) => None,
            });
    }
    let mut shortcuts = HashMap::new();
    for col in collections {
        if let Some(Some(folder)) = single.get(&col.id) {
            shortcuts.entry((*folder).clone()).or_insert(col.id);
        }
    }
    shortcuts
}

impl ShoeboxApp {
    pub fn desktop_key(&mut self, key: &str, mods: Modifiers, window: &Window, cx: &mut Context<Self>) -> bool {
        match key {
            "a" if mods.control || mods.platform => {
                self.desktop.selected = self.desktop.tiles.iter().map(|(id, _)| id.clone()).collect();
            }
            "escape" => {
                self.desktop.cancel_selection();
                self.selected_folder = None;
            }
            "enter" | "space" => {
                let first = self.desktop.tiles.iter().find(|(id, _)| self.desktop.selected.contains(id));
                if let Some((folder, _)) = first {
                    self.open_folder(folder.clone(), cx);
                }
            }
            "f5" => {
                self.indexer.send(shoebox_index::Command::ScanAll);
                self.reload_sidebar();
                self.requery(cx);
            }
            "f10" if mods.shift => {
                let kind = self.selected_folder.clone()
                    .map(crate::app::MenuKind::LinkFolder)
                    .unwrap_or(crate::app::MenuKind::Desktop);
                self.menu = Some(crate::app::Menu { kind, pos: window.mouse_position() });
            }
            "left" | "right" | "up" | "down" => {
                let current = self.selected_folder.as_ref()
                    .and_then(|f| self.desktop.tiles.iter().find(|(id, _)| id == f));
                let next = if let Some((_, rect)) = current {
                    self.desktop.tiles.iter().filter_map(|entry| {
                        let x = entry.1.cx() - rect.cx();
                        let y = entry.1.cy() - rect.cy();
                        let (along, across) = match key {
                            "left" => (-x, y), "right" => (x, y), "up" => (-y, x), _ => (y, x),
                        };
                        (along > 1.).then_some((along + 2. * across.abs(), entry))
                    }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, entry)| entry)
                } else {
                    self.desktop.tiles.first()
                };
                if let Some((id, _)) = next {
                    if !mods.shift {
                        self.desktop.selected.clear();
                    }
                    self.desktop.selected.insert(id.clone());
                    self.selected_folder = Some(id.clone());
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub fn load_wallpaper(&mut self, cx: &mut Context<Self>) {
        let path = self.paths.data_dir.join("desktop-wallpaper.jpg");
        let task = cx.background_executor().spawn(async move { wallpaper_image(&path).ok() });
        cx.spawn(async move |this, cx| {
            let image = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.desktop.wallpaper_revision == 0 {
                    this.desktop.wallpaper = image;
                    cx.notify();
                }
            });
        }).detach();
    }

    pub fn choose_wallpaper(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true, directories: false, multiple: false, prompt: Some("Choose a desktop wallpaper".into()),
        });
        let target = self.paths.data_dir.join("desktop-wallpaper.jpg");
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picker.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let result = cx.background_executor().spawn(async move {
                let image = decode_wallpaper(&path)?;
                std::fs::write(target, shoebox_index::decode::encode_jpeg(&image, 88)?)?;
                anyhow::Ok(images::render_image(&image))
            }).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(image) => this.replace_wallpaper(Some(image)),
                    Err(error) => this.toast(format!("Could not open wallpaper: {error}")),
                }
                cx.notify();
            });
        }).detach();
    }

    pub fn clear_wallpaper(&mut self, cx: &mut Context<Self>) {
        let path = self.paths.data_dir.join("desktop-wallpaper.jpg");
        let task = cx.background_executor().spawn(async move {
            match std::fs::remove_file(path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                result => result,
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => this.replace_wallpaper(None),
                    Err(error) => this.toast(format!("Could not remove wallpaper: {error}")),
                }
                cx.notify();
            });
        }).detach();
    }

    fn replace_wallpaper(&mut self, image: Option<Arc<RenderImage>>) {
        self.desktop.wallpaper_revision += 1;
        if let Some(old) = std::mem::replace(&mut self.desktop.wallpaper, image) {
            self.thumbs.evicted.push(old);
        }
    }
}

fn decode_wallpaper(path: &Path) -> anyhow::Result<shoebox_index::Rgb8> {
    let rgb = image::ImageReader::open(path)?.with_guessed_format()?.decode()?.thumbnail(2048, 2048).into_rgb8();
    Ok(shoebox_index::Rgb8::new(rgb.width() as usize, rgb.height() as usize, rgb.into_raw()))
}

fn wallpaper_image(path: &Path) -> anyhow::Result<Arc<RenderImage>> {
    Ok(images::render_image(&decode_wallpaper(path)?))
}

#[cfg(test)]
mod tests {
    use super::{folder_shortcuts, overlaps, Desktop};
    use shoebox_core::{Collection, CollectionKind, CollectionLink, FolderRef, LinkTarget, Rect};

    fn collection(id: i64) -> Collection {
        Collection {
            id, uid: id.to_string(), name: format!("Collection {id}"), kind: CollectionKind::Manual,
            description: String::new(), drive_link: None, spree_id: None, created_at: 0, count: 0, cover: None,
        }
    }

    #[test]
    fn shortcut_requires_exactly_one_folder_link() {
        let a = FolderRef::new("source", "A");
        let b = FolderRef::new("source", "B");
        let link = |id, collection_id, target| CollectionLink { id, collection_id, target };
        let links = [
            link(1, 1, LinkTarget::Folder(a.clone())),
            link(2, 2, LinkTarget::Folder(b.clone())),
            link(3, 2, LinkTarget::Collection(1)),
            link(4, 3, LinkTarget::Folder(b.clone())),
            link(5, 3, LinkTarget::Folder(a.clone())),
        ];
        let shortcuts = folder_shortcuts(&[collection(1), collection(2), collection(3)], &links);
        assert_eq!(shortcuts.get(&a), Some(&1));
        assert!(!shortcuts.contains_key(&b));
    }

    #[test]
    fn marquee_selects_intersecting_icons_and_sort_resets_manual_positions() {
        let mut desktop = Desktop::default();
        let a = FolderRef::new("source", "A");
        let initial = desktop.tile(&a, 0, 800.);
        desktop.positions.insert(a.clone(), (400., 30.));
        let moved = desktop.tile(&a, 0, 800.);
        assert_eq!(moved.x, 400.);
        let marquee = Rect { x: 360., y: 10., w: 90., h: 60. };
        assert!(overlaps(marquee, moved));
        assert!(!overlaps(marquee, initial));
        desktop.arrange(true);
        assert_eq!(desktop.tile(&a, 0, 800.), initial);
    }
}
