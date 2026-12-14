# Shoebox roadmap

The single source of truth for what is planned and what is done. Tick boxes in
the same commit as the work. Decisions and their reasons live in
[DECISIONS.md](DECISIONS.md).

Legend: `[x]` done and tested · `[~]` partly done (see note) · `[ ]` not started

## Product goals

A photo indexer and organiser for a working photographer whose daily machine is
a weak Windows laptop. It must also run on macOS and Linux.

- **Photos stay where they are**, on a camera card, a drive or a copied folder.
  Shoebox indexes them; it never imports or moves them unless asked.
- **The UI never blocks.** All indexing and decoding run on background threads.
- **Fast on bad hardware:** quick scans, instant thumbnails and quick high-res viewing.
- **Organisation that fits how she works:** original folders, people and things,
  collections, and swipe-style sorting *sprees*.
- **Easy and visual,** but a workhorse: keyboard-first culling, filtering and sorting.
- **One app binary plus a local catalog** that syncs to the cloud and knows which
  device it is on.

---

## M0 · Setup

- [x] Rust toolchain (Homebrew `rustup`, stable 1.100)
- [x] Cargo workspace: `shoebox-core`, `shoebox-index`, `shoebox-app`
- [x] GPUI window builds on macOS (`runtime_shaders`, `font-kit`)
- [x] Docs: roadmap, architecture, design, decisions, CLAUDE.md
- [x] CI for macOS, Windows and Linux that uploads the Windows `.exe`
  (`.github/workflows/ci.yml`, also runnable by hand). The `.exe` links the C runtime
  statically, so it is a single file with no installer.

## M1 · Core loop (current)

### Sources and devices
- [x] Add a folder or card with a native folder picker. On the command line: `--add-source`.
- [x] Per-device sources. A random `device-id` is stored next to the catalog.
- [x] Online / offline detection: the root folder exists or it doesn't. Polled every 3 s.
- [x] Offline photos keep their metadata and placeholders. The viewer says "original is offline".
- [x] Relink a source ("Locate folder…") for a moved folder or a new drive letter.
- [x] Remove a source. The catalog forgets it; nothing on disk is touched.
- [x] Rescan on demand and at startup. Missing files are pruned.
- [ ] Watch folders for changes (`notify`).
- [ ] Automatic volume identity, so a card is recognised when it reappears under
  another drive letter without a manual relink.

### Indexing (background, low-priority threads)
- [x] Stat-only scan in batched transactions. 400 files are found in about 5 ms.
- [x] Metadata pass that reads only the head and tail of each file: blake3
  content hash, EXIF (kamadak-exif, with a rawler fallback for CR3), and RAW+JPEG
  pairing keys.
- [x] Duplicate copies with the same content hash merge into one asset with several files.
- [x] Thumbnails: JPEG DCT-scaled decode, RAW via the largest embedded preview,
  PNG/TIFF/WebP via `image`.
- [x] **Thumbhash** for every asset, stored in the catalog and synced.
- [x] Analysis: Lab k-means palette, dominant hue, 64-bit dHash and Laplacian sharpness.
- [x] On-screen photos are processed first. The scheduler can be paused, and failed files can be retried.
- [x] `thumbs.db` cache: 384 px grid thumbs, plus lazy 2048 px previews with byte-budget eviction.
- [~] RAW support is tested only with synthetic files that embed JPEGs.
  **Test with real CR3/NEF/ARW files from her camera.**
- [ ] HEIC/HEIF decoding (iPhone photos). These files currently fail with a clear message.

Benchmark (`shoebox --bench-index`, 400 × 6 MP JPEGs, M-series Mac, release build):

| Workers | Metadata done | Thumbnails done | Throughput |
|---|---|---|---|
| 4 | 1.5 s | 3.6 s | 111 photos/s |
| 1 | 1.6 s | 10.6 s | 38 photos/s |

The cache uses about 4.5 KB per photo, but synthetic images compress unusually
well; expect 20–30 KB for real photos.

### Browsing
- [x] Restate-inspired dark GPUI theme with bundled Inter, layered slate surfaces, and rounded toolbars and inspector sections.
- [x] Colourful Shoebox mark, pinned sidebar device card, and one-shot welcome and spree animations.
- [~] Custom title bar on macOS and Windows; Windows runtime verification pending.
- [x] Virtualized masonry. Switch between Rows and Columns; resize with `-` / `+`.
- [x] Thumbhash placeholders, then real thumbnails from a byte-budgeted LRU. GPU textures are released on eviction.
- [x] Badges: rating, colour label, RAW or RAW+J.
- [x] Click, shift-click and cmd-click selection. Arrow-key navigation, Select all.
- [x] Inspector: preview, palette (click it to filter by that colour), rating,
  labels, EXIF stats, tags, collections, and files (click to reveal in the file browser).
- [x] Full-screen viewer:
  - shows the thumb instantly, then the full image;
  - prefetches neighbours;
  - filmstrip and EXIF line;
  - RGB and luma histogram with clipping percentages.
- [x] RAW+JPEG: the grid shows the RAW, and the viewer decodes the JPEG sibling because it is faster.
- [x] Scroll or pinch to zoom the viewer preview; drag to pan, click the zoom percentage to reset.
- [ ] Native-pixel zoom for images larger than the viewer preview.
- [ ] Side-by-side compare mode (2-up).
- [ ] Clipping overlay drawn on the image itself.

### Culling, filtering and sorting
- [x] Ratings 0–5 and colour labels, with keyboard shortcuts.
- [x] Filter chips:
  - rating
  - file type
  - ISO, aperture, focal length and shutter ranges
  - camera and lens
  - colour hue and monochrome
  - near-duplicates
  - "available on this computer"
- [x] Free-text search over:
  - file path, camera and lens
  - people and things
  - collection names
- [x] Sort by capture time, date added, file name, rating, sharpness, colour or size,
  in either direction.
- [ ] Date-range picker in the UI. The core already supports date ranges.
- [ ] "Save filters as a smart collection" button. The core supports smart collections.
- [ ] Full-text search index (FTS5) for very large libraries.

### Organisation
- [x] Desktop shows source folders with unfiled photos; Files shows the full indexed hierarchy, including filed photos.
- [x] Read-only folder collections include descendants. Opening a folder shows immediate subfolders and photos.
- [x] Custom collections include live folders, other custom collections, and individual photos, with per-photo exclusions.
- [x] Existing shoots and sections migrate to collections; no separate shoot interface.
- [x] Aspect-ratio-aware masonry in justified rows or staggered columns.
- [x] Explorer-style folder tiles with photo covers, breadcrumbs, back/forward navigation, and right-click collection actions.
- [x] Square mosaic tiles enlarge on hover. A longer hover previews the photo in the gallery pane, with metadata and histogram in the inspector.
- [x] Outside the hover or full viewer, the inspector shows folder or collection details, including linked names, capture dates and file formats.
- [x] Viewer stays in the gallery pane, with photo details in the inspector and the dock intact.
- [x] Desktop wallpaper selection, refresh, folder marquee selection, session-only icon arrangement, sort and icon-size controls.
- [x] A single-folder collection appears as a photo stack with an Explore as folder context action.
- [x] People and things: person, animal, object, place or custom. Tag, untag and filter.
- [x] Collections: manual and smart (core only). Unnamed spree groups stay private.
- [x] Move to the OS trash after a confirmation. RAW+JPEG siblings and duplicate copies are included.
- [ ] Drag and drop photos onto collections in the sidebar.

### Sprees
- [x] Create a spree from the current photo view, a selection, or a collection.
- [x] One-click start with two groups and a name generated from the view and time.
- [x] Click the spree title or press F2 to rename in place.
- [x] Draft groups are private; use Name & save or Save & open to publish a collection.
- [x] Keys: arrows or number keys to sort, ↓ to skip, ↑ to go back, Backspace or ⌘Z to undo.
- [x] Changing your mind moves the photo between buckets.
- [x] Save and exit at any time. Resuming lands on the next undecided photo.
- [x] Finished sprees move to the archive and can be reviewed or reopened there.
- [x] macOS full-screen hides the app-drawn title bar.
- [ ] Custom bucket editor: names, keys and colours.
- [ ] Trackpad swipe and drag gestures.

## M2 · Develop and file operations
- [ ] Non-destructive basics: exposure, contrast, highlights/shadows, white balance,
  saturation, crop and rotate. Stored in `edits`, previewed on the 2048 px preview.
- [ ] Export of the edited result as JPEG, at a chosen size and quality.
- [ ] Compression:
  - lossless (`oxipng`, JPEG re-optimise);
  - lossy (`mozjpeg`, WebP, AVIF);
  - shows the size before and after.
- [ ] Archive a collection: move it to an archive folder or zip it.
- [ ] Move and reorganise originals on disk, for example into shoot folders.
- [ ] Duplicate review screen to keep the best copy (uses the dHash buckets).

## M3 · Google Drive
- [ ] OAuth desktop flow (loopback + PKCE). Token kept in the OS keychain (`keyring`).
- [ ] Upload a collection to a Drive folder, with resumable uploads and progress.
- [ ] Set "anyone with the link". Store the link on the collection
  (`collections.drive_link`; the "Copy Drive link" menu item is already wired up).

## M4 · Smart features (optional download, off by default)
- [ ] ONNX Runtime (`ort`, DirectML on Windows), running in a low-priority thread that can be paused.
- [ ] MobileCLIP/SigLIP image and text embeddings, used for text search and "find similar".
- [ ] Face detection and embeddings. Faces are clustered into "People" things she can name.

## M5 · Cloud sync
- [ ] Push and pull a change log to the Google Drive `appDataFolder`. Every synced
  row already carries `hlc`, `origin_device` and `deleted`.
- [ ] Last-writer-wins per row by hybrid logical clock. Thumbnails are never synced;
  thumbhashes are.
- [ ] A device list in the UI showing which photos are reachable from here.

## Known gaps and risks
- **Windows builds in CI but has not been run on real hardware yet.** The first
  real test must happen on her laptop. Windows release builds can't be
  cross-compiled from macOS: GPUI's D3D11 shaders need `fxc.exe`, which only runs on Windows.
- The text fields (search, prompts) are minimal: no cursor movement, selection or IME.
- On macOS, `runtime_shaders` adds a little startup time.
- **Thumbnail decoding uses the stored 384 px JPEG.** Very large grid cells on a
  high-DPI screen upscale it slightly.
