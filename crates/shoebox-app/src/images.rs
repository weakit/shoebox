//! GPU-ready images: grid thumbnails (byte-budgeted LRU), thumbhash
//! placeholders, and full-screen viewer images. All decoding happens on
//! background threads; the UI thread only swaps finished `RenderImage`s in.

use gpui::RenderImage;
use parking_lot::Mutex;
use shoebox_core::{AssetId, Catalog};
use shoebox_index::{decode, thumbs, Rgb8, ThumbStore};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

pub fn render_image(img: &Rgb8) -> Arc<RenderImage> {
    rgba_bgra_image(img.w as u32, img.h as u32, img.to_bgra())
}

pub type Histogram = [[u32; 256]; 4];

/// Count RGB and luma bins from an already-decoded GPUI thumbnail (BGRA).
pub fn thumbnail_histogram(image: &RenderImage) -> Histogram {
    let mut histogram = [[0; 256]; 4];
    for pixel in image.as_bytes(0).unwrap_or_default().chunks_exact(4) {
        let (r, g, b) = (pixel[2] as usize, pixel[1] as usize, pixel[0] as usize);
        histogram[0][r] += 1;
        histogram[1][g] += 1;
        histogram[2][b] += 1;
        histogram[3][(299 * r + 587 * g + 114 * b) / 1000] += 1;
    }
    histogram
}

fn rgba_bgra_image(w: u32, h: u32, bgra: Vec<u8>) -> Arc<RenderImage> {
    let buf = image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(w, h, bgra).expect("buffer size");
    Arc::new(RenderImage::new([image::Frame::new(buf)]))
}

#[cfg(test)]
mod tests {
    use super::{render_image, thumbnail_histogram};
    use shoebox_index::Rgb8;

    #[test]
    fn histogram_reads_bgra_in_rgb_order() {
        let rgb = Rgb8::new(2, 1, vec![255, 0, 0, 0, 0, 255]);
        assert_eq!(thumbnail_histogram(&render_image(&rgb)), rgb.histogram());
    }
}

/// Thumbhash -> small blurred RenderImage.
pub fn thumbhash_image(hash: &[u8]) -> Option<Arc<RenderImage>> {
    let (w, h, mut rgba) = shoebox_index::analyze::thumbhash_to_rgba(hash)?;
    for px in rgba.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    Some(rgba_bgra_image(w as u32, h as u32, rgba))
}

struct Entry {
    image: Arc<RenderImage>,
    bytes: usize,
    tick: u64,
}

pub struct ThumbCache {
    store: Arc<Mutex<Option<ThumbStore>>>,
    store_path: PathBuf,
    entries: HashMap<AssetId, Entry>,
    hashes: HashMap<AssetId, Arc<RenderImage>>,
    total: usize,
    budget: usize,
    tick: u64,
    queue: Vec<AssetId>,
    queued: HashSet<AssetId>,
    /// Asked for but not in thumbs.db yet (still indexing).
    missing: HashSet<AssetId>,
    pub inflight: bool,
    /// Decode size for grid thumbs, in physical pixels.
    pub target_px: usize,
    /// Evicted images whose GPU textures must be released.
    pub evicted: Vec<Arc<RenderImage>>,
}

impl ThumbCache {
    pub fn new(store_path: PathBuf, budget_mb: usize) -> Self {
        Self {
            store: Arc::new(Mutex::new(None)),
            store_path,
            entries: HashMap::new(),
            hashes: HashMap::new(),
            total: 0,
            budget: budget_mb * 1024 * 1024,
            tick: 0,
            queue: vec![],
            queued: HashSet::new(),
            missing: HashSet::new(),
            inflight: false,
            target_px: 256,
            evicted: vec![],
        }
    }

    /// Cached thumb, or None (and the id is queued for loading).
    pub fn get(&mut self, id: AssetId) -> Option<Arc<RenderImage>> {
        self.tick += 1;
        if let Some(e) = self.entries.get_mut(&id) {
            e.tick = self.tick;
            return Some(e.image.clone());
        }
        if !self.missing.contains(&id) && self.queued.insert(id) {
            self.queue.push(id);
        }
        None
    }

    pub fn placeholder(&mut self, id: AssetId, hash: Option<&[u8]>) -> Option<Arc<RenderImage>> {
        if let Some(i) = self.hashes.get(&id) {
            return Some(i.clone());
        }
        let img = thumbhash_image(hash?)?;
        if self.hashes.len() > 6000 {
            // Tiny images; a crude reset is fine.
            self.evicted.extend(self.hashes.drain().map(|(_, v)| v));
        }
        self.hashes.insert(id, img.clone());
        Some(img)
    }

    /// The thumbnail for this asset changed on disk (re-indexed).
    pub fn invalidate(&mut self, id: AssetId) {
        self.missing.remove(&id);
        if let Some(e) = self.entries.remove(&id) {
            self.total -= e.bytes;
            self.evicted.push(e.image);
        }
        if let Some(h) = self.hashes.remove(&id) {
            self.evicted.push(h);
        }
    }

    /// Change decode size (cell size or display scale changed): drop everything.
    pub fn set_target(&mut self, px: usize) {
        if px == self.target_px {
            return;
        }
        self.target_px = px;
        self.evicted.extend(self.entries.drain().map(|(_, e)| e.image));
        self.total = 0;
    }

    /// Take up to `n` queued ids to load, most recently requested first.
    pub fn take_batch(&mut self, n: usize) -> Option<(Vec<AssetId>, LoadCtx)> {
        if self.inflight || self.queue.is_empty() {
            return None;
        }
        let split = self.queue.len().saturating_sub(n);
        let batch: Vec<AssetId> = self.queue.drain(split..).rev().collect();
        // Requests for things scrolled far away are stale; drop them.
        if self.queue.len() > 400 {
            let keep = self.queue.split_off(self.queue.len() - 200);
            for id in self.queue.drain(..) {
                self.queued.remove(&id);
            }
            self.queue = keep;
        }
        self.inflight = true;
        Some((batch, LoadCtx { store: self.store.clone(), path: self.store_path.clone(), target: self.target_px }))
    }

    pub fn finish(&mut self, results: Vec<(AssetId, Option<Arc<RenderImage>>)>) {
        self.inflight = false;
        for (id, img) in results {
            self.queued.remove(&id);
            match img {
                Some(image) => {
                    let bytes = image.size(0).width.0 as usize * image.size(0).height.0 as usize * 4;
                    self.tick += 1;
                    self.total += bytes;
                    if let Some(old) = self.entries.insert(id, Entry { image, bytes, tick: self.tick }) {
                        self.total -= old.bytes;
                        self.evicted.push(old.image);
                    }
                }
                None => {
                    self.missing.insert(id);
                }
            }
        }
        self.evict();
    }

    fn evict(&mut self) {
        if self.total <= self.budget {
            return;
        }
        let mut by_age: Vec<(u64, AssetId)> = self.entries.iter().map(|(id, e)| (e.tick, *id)).collect();
        by_age.sort_unstable();
        for (_, id) in by_age {
            if self.total <= self.budget * 8 / 10 {
                break;
            }
            if let Some(e) = self.entries.remove(&id) {
                self.total -= e.bytes;
                self.evicted.push(e.image);
            }
        }
    }

    pub fn mem_mb(&self) -> usize {
        self.total / (1024 * 1024)
    }
}

pub struct LoadCtx {
    store: Arc<Mutex<Option<ThumbStore>>>,
    path: PathBuf,
    target: usize,
}

impl LoadCtx {
    /// Runs on a background thread.
    pub fn load(self, ids: Vec<AssetId>) -> Vec<(AssetId, Option<Arc<RenderImage>>)> {
        let mut guard = self.store.lock();
        if guard.is_none() {
            *guard = ThumbStore::open(&self.path).ok();
        }
        let Some(store) = guard.as_ref() else {
            return ids.into_iter().map(|id| (id, None)).collect();
        };
        ids.into_iter()
            .map(|id| {
                let img = store
                    .get(id, thumbs::GRID)
                    .ok()
                    .flatten()
                    .and_then(|jpg| decode::jpeg_fit(&jpg, self.target).ok())
                    .map(|d| render_image(&d.image));
                (id, img)
            })
            .collect()
    }
}

/// A full-screen image for the viewer, plus its histogram.
pub struct ViewerImage {
    pub id: AssetId,
    pub image: Arc<RenderImage>,
    pub histogram: Arc<[[u32; 256]; 4]>,
    pub full: bool,
}

/// Load the best display image for `id` at up to `max` px. Runs on a background
/// thread. Order: cached 2048 preview, else decode the original (and cache a
/// preview for next time).
pub fn load_viewer_image(
    catalog: PathBuf,
    thumbs_path: PathBuf,
    device_id: String,
    online: Vec<String>,
    id: AssetId,
    max: usize,
) -> anyhow::Result<ViewerImage> {
    let store = ThumbStore::open(&thumbs_path)?;
    let mk = |img: Rgb8, full: bool| {
        let small = img.resize_fit(256);
        ViewerImage { id, histogram: Arc::new(small.histogram()), image: render_image(&img), full }
    };
    if max <= thumbs::PREVIEW as usize {
        if let Some(jpg) = store.get(id, thumbs::PREVIEW)? {
            let d = decode::jpeg_fit(&jpg, max)?;
            return Ok(mk(d.image, true));
        }
    }
    let cat = Catalog::open(&catalog, &device_id)?;
    let orientation = cat.asset_detail(id)?.map(|d| d.orientation).unwrap_or(1);
    let (path, kind) = cat
        .display_path(id, &online)?
        .ok_or_else(|| anyhow::anyhow!("original is offline"))?;
    let o = shoebox_index::decode_oriented(&path, kind, orientation, max.max(thumbs::PREVIEW as usize), None)?;
    // Cache a preview so the next visit is instant (and works offline).
    let preview = o.image.resize_fit(thumbs::PREVIEW as usize);
    if let Ok(jpg) = decode::encode_jpeg(&preview, 85) {
        let _ = store.put(id, thumbs::PREVIEW, preview.w as u32, preview.h as u32, &jpg);
        let _ = store.evict_previews(1536 * 1024 * 1024);
    }
    Ok(mk(o.image.resize_fit(max), true))
}
