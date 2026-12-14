# Architecture

## Crates

| Crate | What it owns | Depends on |
|---|---|---|
| `shoebox-core` | Catalog schema and migrations, domain types, `Query` → SQL, folder trees, collections, sprees, masonry geometry, HLC | `rusqlite` |
| `shoebox-index` | Scanning, metadata, decoding, thumbnails, analysis, background engine, file ops | core, image codecs, `rawler` |
| `shoebox-app` | GPUI window, every screen, image caches, CLI flags (`--bench-index`, `--add-source`, `--data-dir`) | core, index, `gpui` |

Planned crates: `shoebox-cloud` (Drive OAuth, upload, sync) and `shoebox-ml` (ONNX).

`core` and `index` contain no UI code, so they are fast to test (`cargo test -p shoebox-core -p shoebox-index`).

## Files on disk

```
<data dir>/                     %APPDATA%\shoebox\Shoebox\data, ~/Library/Application Support/app.shoebox.Shoebox, ~/.local/share/shoebox
  shoebox.db                    catalog (SQLite, WAL); synced in M5
  thumbs.db                     thumbnail cache; local only, safe to delete
  device-id                     random id for this machine + data dir; never synced
```

**Portable mode:** if a file named `shoebox.portable` sits next to the exe, the data
dir is `./shoebox-data`.

## Threads

```mermaid
flowchart LR
  UI["UI thread (GPUI)"] -- "Command: Scan / Priority(ids) / Pause" --> CO["indexer coordinator"]
  CO -- "Event: Scanning / Indexed(ids) / Stats / Online" --> UI
  CO -- jobs --> W1["worker 1..N (min priority)"]
  W1 -- results --> CO
  CO -- "spawns" --> SC["scanner thread per source"]
  UI -- "background_executor" --> BG["thumb + viewer decode tasks"]
```

- **The coordinator** owns the only long-lived write connection. It plans small
  batches, sends them to the workers, and commits the results.
  - Order of work: first the photos on screen (all stages), then the metadata
    pass for everything, then thumbnails for everything.
- **Workers** run at minimum OS priority. By default there are `min(cores-1, 4)`;
  override with `SHOEBOX_WORKERS`.
- **The UI** polls indexer events every 120 ms. Grid queries run on the background
  executor with their own catalog connection. Small writes (ratings, tags) happen
  inline on the UI connection and take about a millisecond.

## Asset identity

- An **asset** is one photo. Its `content_hash` is blake3 of
  `size || first 64 KB || last 16 KB`. That is cheap on slow SD cards and unique
  in practice, because the head holds EXIF with sub-second timestamps.
- A **file** is one place an asset lives: `(source, rel_path)`. When a second copy
  hashes the same, its file row moves onto the existing asset and the provisional
  asset is deleted.
- **RAW+JPEG pairs** share a `pair_key = lower(dir/stem)@capture_second`.
  - The grid hides the JPEG half (`Query.collapse_pairs`).
  - The viewer prefers the JPEG to display.

## Indexing stages (`assets.stage`)

| Stage | Meaning | Reads |
|---|---|---|
| 0 Discovered | file row exists | stat only |
| 1 Metadata | hash, EXIF, pairing done | head 512 KB + tail 16 KB |
| 3 Analysed | grid thumb, thumbhash, palette, hue, dHash, sharpness | whole file |
| 99 Failed | unreadable; "retry" resets it | |

## Decoding

- **JPEG:** `jpeg-decoder` with DCT scaling to the smallest power-of-two size that
  is at least the target, then a box filter. A full-size decode of an image over
  4 MP uses `zune-jpeg`.
- **RAW:** scan the file for the largest lossy embedded JPEG (works for CR2, CR3,
  NEF, ARW, RAF, ORF and DNG). If there is none, fall back to rawler's preview,
  then to a full develop (slow).
- **Orientation** is applied after decoding. Stored width and height are display
  (oriented) dimensions.

## Caches

- **Thumbhash:** about 25 bytes per asset, in the catalog. Decoded to a tiny
  texture on the UI thread when needed, about 50 µs each.
- **Grid thumbs:** 384 px JPEG (q80) in `thumbs.db`. They are decoded on the
  background executor at the on-screen cell size (with DCT scaling) into a GPU
  texture LRU. The default budget is 160 MB; set it with `SHOEBOX_THUMB_MB`.
  Evicted textures are released with `cx.drop_image`.
- **Viewer previews:** 2048 px JPEG (q85), written the first time a photo is
  opened. Oldest evicted past 1.5 GB. The viewer also keeps the last 6 decoded
  images and prefetches 2 ahead.

## Catalog schema

See [`crates/shoebox-core/src/schema.sql`](../crates/shoebox-core/src/schema.sql).
Every synced table has the columns `hlc` (hybrid logical clock), `origin_device`
and `deleted` (a tombstone).

```mermaid
erDiagram
  sources ||--o{ files : contains
  assets ||--o{ files : "lives in"
  things ||--o{ asset_things : ""
  assets ||--o{ asset_things : ""
  collections ||--o{ collection_items : ""
  collections ||--o{ collection_links : includes
  sprees ||--o{ spree_items : "frozen list"
  sprees ||--o{ spree_buckets : ""
  spree_buckets ||--|| collections : "ephemeral"
  sprees ||--o{ spree_decisions : ""
```

## Queries

Folder collections derive from `files.source_id` and `files.dir`. A folder
collection includes descendants; Files displays its immediate children.
`collection_items` records explicit inclusion and exclusion, `collection_links`
links folders or other collections, and `collection_members` materializes their
union minus exclusions for browsing and Desktop visibility.

`Query { filters: Vec<Filter>, sort, descending, collapse_pairs }` compiles to a
`WHERE` and an `ORDER BY` over `assets a`, with every value bound as a parameter.
Queries serialize to JSON, which is how sprees and smart collections store them.

## Sprees

A spree **freezes** the ids its query returns into `spree_items` (ordered), so
the list does not shift while she sorts.

- **Deciding** writes `spree_decisions` with a monotonic `seq`, updates the
  group's draft membership, and advances to the next undecided photo, wrapping
  around. Draft groups are excluded from the library's `collection_members`
  projection, so they don't hide unfiled photos or appear on Desktop.
- **Undo** pops the highest `seq`.
- **Saving a group** by naming or opening it promotes it into a manual
  collection. A saved group still receives sorting updates while the spree
  is active.
- **Completing** archives the spree without publishing its drafts. Reopening
  must be explicit. Deleting a spree discards drafts and keeps saved collections.
