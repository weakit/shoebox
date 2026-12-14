# Decisions

A short log of choices that shape the code. Newest last.

### 2026-12-14 · GPUI 0.3 from crates.io, not Electron or Tauri
It is native and GPU-accelerated, and uses DirectX on Windows, so it is light on a
weak laptop. Version 0.3 needs `gpui_platform` for `application()`.

- **macOS:**
  - `runtime_shaders` avoids needing Xcode's Metal toolchain.
  - `font-kit` is required, or no text renders.
- **No `gpui-component`:** it is a heavy dependency, and we want full control of the look.
  The trade-off is minimal text fields for now.

### 2026-12-14 · One SQLite catalog plus a separate thumbnail DB
`shoebox.db` holds the facts and will be synced. `thumbs.db` is a rebuildable
cache, so sync stays small and the cache can be deleted when disk runs low. WAL
mode lets UI reads run alongside indexer writes.

### 2026-12-14 · Content hash of head + tail, not the whole file
Hashing 30 MB RAWs on an SD card would take minutes. Size, the first 64 KB and the
last 16 KB identify photos in practice, and they give cross-device identity for
sync and duplicate merging.

### 2026-12-14 · Two indexing passes, with the visible photos first
- The metadata pass reads about 0.5 MB per file, so dates, cameras and sorting work
  for a whole card in seconds.
- The thumbnail pass reads whole files.
- Photos on screen jump the queue for both passes.

### 2026-12-14 · Grid thumbnails at index time, previews lazily
At 384 px a thumb is about 25 KB. A 2048 px preview of every photo would be about
500 KB each, which is 5 GB per 10k photos and too much for her disk. Previews are
made on first view and evicted past a budget.

### 2026-12-14 · RAW: embedded JPEG preview, never develop
Every camera embeds a near-full-size JPEG. Extracting it is about 50× faster than
demosaicing, and it matches what she saw on the camera. A full develop is only the
last fallback.

### 2026-12-14 · Thumbhash for every asset, in the synced catalog
The user asked for this. Placeholders are instant, so the grid never shows blank
cells while scrolling fast. Photos from offline sources or other devices still show
something meaningful even without a thumbnail cached.

### 2026-12-14 · Sprees freeze their list; buckets are ephemeral collections
- Freezing means the list does not move under her while she sorts. She can leave
  and resume days later.
- Buckets as real collections means sorting results are usable at once: filter by
  them, keep them, and later upload them to Drive.

### 2026-12-14 · Cloud sync to Google Drive appDataFolder (M5)
The user chose this. It reuses the Google sign-in needed for collection uploads,
and there is no server to run. Rows already carry an HLC, `origin_device` and
tombstones, ready for last-writer-wins merging.

### 2026-12-14 · Local ML is an optional download (M4)
The user chose this. It keeps the base app small and fast on the weak laptop.

### 2026-12-14 · Dev snapshots via `render_to_image`
Screen capture is not available in the development environment. The `snapshots`
feature uses GPUI's offscreen renderer to save PNGs of scripted states
(`SHOEBOX_DEMO=<dir>`). It is not part of release builds.

### Folders and collections replace shoots
A folder collection is a read-only reference to a source and relative directory.
It includes descendant photos and survives source relinking. Files shows the
actual hierarchy; Desktop only shows source folders with unfiled photos. Custom
membership is the union of explicit photos, linked folders and linked
collections, minus explicit exclusions. The v1 migration preserves shoots and
sections as collections. Neither including nor excluding photos changes originals.

### Dark theme based on Restate's public Web UI
Use its dark slate palette and blue accent instead of approximating the look
with near-black and violet. Keep the translucent look optional: opaque fills
and simple shadows preserve the visual hierarchy without backdrop blur.

### 2026-12-14 · Windows builds come from CI, with a static C runtime
GPUI's D3D11 renderer compiles its HLSL shaders with `fxc.exe` at build time, and
that only runs on Windows, so the `.exe` is built on a GitHub Actions Windows runner.
`.cargo/config.toml` sets `+crt-static` for MSVC, so the exe does not need the
Visual C++ Redistributable: it is one file to send.
