-- Shoebox catalog schema, version 2.
--
-- Every row that is synced across devices (M5) carries:
--   hlc            hybrid logical clock of the last write (see hlc.rs)
--   origin_device  device id that made the last write
--   deleted        tombstone flag (rows are never hard-deleted while sync is on)
--
-- Local integer primary keys are used for speed; `uid` / `content_hash` are the
-- stable cross-device identities.

CREATE TABLE IF NOT EXISTS devices (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL,
    os            TEXT NOT NULL,
    last_seen     INTEGER NOT NULL,
    hlc           INTEGER NOT NULL DEFAULT 0,
    origin_device TEXT NOT NULL DEFAULT '',
    deleted       INTEGER NOT NULL DEFAULT 0
);

-- A folder, card or drive that photos live on. Bound to the device it was added on.
CREATE TABLE IF NOT EXISTS sources (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL,
    device_id     TEXT NOT NULL,
    root_path     TEXT NOT NULL,
    removable     INTEGER NOT NULL DEFAULT 0,
    added_at      INTEGER NOT NULL,
    last_scan     INTEGER,
    hlc           INTEGER NOT NULL DEFAULT 0,
    origin_device TEXT NOT NULL DEFAULT '',
    deleted       INTEGER NOT NULL DEFAULT 0
);

-- One logical photo, identified by its content hash. May live in several files.
CREATE TABLE IF NOT EXISTS assets (
    id            INTEGER PRIMARY KEY,
    content_hash  TEXT UNIQUE,              -- NULL until the metadata stage has run
    kind          INTEGER NOT NULL DEFAULT 0, -- AssetKind
    file_size     INTEGER NOT NULL DEFAULT 0,
    width         INTEGER,
    height        INTEGER,
    orientation   INTEGER NOT NULL DEFAULT 1,
    taken_at      INTEGER,                  -- unix millis (local camera time treated as UTC)
    camera_make   TEXT,
    camera_model  TEXT,
    lens          TEXT,
    iso           INTEGER,
    aperture      REAL,
    shutter       REAL,                     -- seconds
    focal_length  REAL,                     -- mm
    gps_lat       REAL,
    gps_lon       REAL,
    rating        INTEGER NOT NULL DEFAULT 0, -- 0..5
    flag          INTEGER NOT NULL DEFAULT 0, -- Flag
    color_label   INTEGER NOT NULL DEFAULT 0, -- ColorLabel
    thumbhash     BLOB,                     -- ~25 byte placeholder, synced
    palette       TEXT,                     -- JSON array of "#rrggbb", dominant first
    hue           REAL,                     -- dominant hue 0..360, NULL for greyscale
    phash         INTEGER,                  -- 64-bit dHash for near-duplicate search
    sharpness     REAL,                     -- variance of Laplacian on the grid thumb
    pair_key      TEXT,                     -- RAW+JPEG pairing key (dir + stem + taken_at)
    stage         INTEGER NOT NULL DEFAULT 0, -- IndexStage reached
    added_at      INTEGER NOT NULL,
    hlc           INTEGER NOT NULL DEFAULT 0,
    origin_device TEXT NOT NULL DEFAULT '',
    deleted       INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS assets_taken ON assets(taken_at);
CREATE INDEX IF NOT EXISTS assets_stage ON assets(stage);
CREATE INDEX IF NOT EXISTS assets_pair ON assets(pair_key);
CREATE INDEX IF NOT EXISTS assets_phash ON assets(phash);

-- Where an asset physically lives.
CREATE TABLE IF NOT EXISTS files (
    id            INTEGER PRIMARY KEY,
    asset_id      INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    source_id     TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    rel_path      TEXT NOT NULL,              -- '/'-separated, relative to the source root
    dir           TEXT NOT NULL DEFAULT '',   -- parent folder of rel_path; '' = source root
    file_name     TEXT NOT NULL,
    ext           TEXT NOT NULL,
    size          INTEGER NOT NULL,
    mtime         INTEGER NOT NULL,
    hlc           INTEGER NOT NULL DEFAULT 0,
    origin_device TEXT NOT NULL DEFAULT '',
    deleted       INTEGER NOT NULL DEFAULT 0,
    UNIQUE(source_id, rel_path)
);
CREATE INDEX IF NOT EXISTS files_asset ON files(asset_id);
CREATE INDEX IF NOT EXISTS files_dir ON files(source_id, dir);

-- Things: people, animals, objects, anything she wants to tag.
CREATE TABLE IF NOT EXISTS things (
    id            INTEGER PRIMARY KEY,
    uid           TEXT NOT NULL UNIQUE,
    name          TEXT NOT NULL,
    kind          INTEGER NOT NULL DEFAULT 0, -- ThingKind
    hlc           INTEGER NOT NULL DEFAULT 0,
    origin_device TEXT NOT NULL DEFAULT '',
    deleted       INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS asset_things (
    asset_id      INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    thing_id      INTEGER NOT NULL REFERENCES things(id) ON DELETE CASCADE,
    hlc           INTEGER NOT NULL DEFAULT 0,
    origin_device TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (asset_id, thing_id)
);
CREATE INDEX IF NOT EXISTS asset_things_thing ON asset_things(thing_id);

-- Collections: manual (custom), ephemeral (spree buckets) or smart (saved query).
-- Folder collections are not stored: every folder of every source is one,
-- derived from files.dir. Custom collections combine rules:
--   collection_items   individual photos, included or excluded
--   collection_links   whole folder collections or other collections
-- and their resolved membership is materialised in collection_members.
CREATE TABLE IF NOT EXISTS collections (
    id              INTEGER PRIMARY KEY,
    uid             TEXT NOT NULL UNIQUE,
    name            TEXT NOT NULL,
    kind            INTEGER NOT NULL DEFAULT 0, -- CollectionKind
    query           TEXT,                       -- JSON Query for smart collections
    description     TEXT NOT NULL DEFAULT '',
    drive_folder_id TEXT,
    drive_link      TEXT,
    spree_id        INTEGER REFERENCES sprees(id) ON DELETE SET NULL,
    created_at      INTEGER NOT NULL,
    hlc             INTEGER NOT NULL DEFAULT 0,
    origin_device   TEXT NOT NULL DEFAULT '',
    deleted         INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS collection_items (
    collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    asset_id      INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    added_at      INTEGER NOT NULL,
    excluded      INTEGER NOT NULL DEFAULT 0, -- 1 = keep this photo out even if a link brings it in
    hlc           INTEGER NOT NULL DEFAULT 0,
    origin_device TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (collection_id, asset_id)
);
CREATE INDEX IF NOT EXISTS collection_items_asset ON collection_items(asset_id);

-- A collection includes a whole folder collection (source_id + dir, recursive)
-- or another collection (child_id). Exactly one of the two is set.
CREATE TABLE IF NOT EXISTS collection_links (
    id            INTEGER PRIMARY KEY,
    collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    source_id     TEXT REFERENCES sources(id) ON DELETE CASCADE,
    dir           TEXT,
    child_id      INTEGER REFERENCES collections(id) ON DELETE CASCADE,
    added_at      INTEGER NOT NULL,
    hlc           INTEGER NOT NULL DEFAULT 0,
    origin_device TEXT NOT NULL DEFAULT ''
);
CREATE UNIQUE INDEX IF NOT EXISTS collection_links_unique
    ON collection_links(collection_id, coalesce(source_id, ''), coalesce(dir, ''), coalesce(child_id, 0));
CREATE INDEX IF NOT EXISTS collection_links_child ON collection_links(child_id);

-- Resolved membership of every manual and ephemeral collection. Derived from
-- the two tables above (and files.dir), local only, rebuilt by rebuild_members().
CREATE TABLE IF NOT EXISTS collection_members (
    collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    asset_id      INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    PRIMARY KEY (collection_id, asset_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS collection_members_asset ON collection_members(asset_id);

-- Sprees: a frozen list of photos sorted one-by-one into buckets.
CREATE TABLE IF NOT EXISTS sprees (
    id            INTEGER PRIMARY KEY,
    uid           TEXT NOT NULL UNIQUE,
    name          TEXT NOT NULL,
    query         TEXT NOT NULL,              -- JSON Query the list was frozen from
    status        INTEGER NOT NULL DEFAULT 0, -- SpreeStatus
    cursor        INTEGER NOT NULL DEFAULT 0, -- position of the photo on screen
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    completed_at  INTEGER,
    hlc           INTEGER NOT NULL DEFAULT 0,
    origin_device TEXT NOT NULL DEFAULT '',
    deleted       INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS spree_items (
    spree_id      INTEGER NOT NULL REFERENCES sprees(id) ON DELETE CASCADE,
    position      INTEGER NOT NULL,
    asset_id      INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    PRIMARY KEY (spree_id, position)
);

CREATE TABLE IF NOT EXISTS spree_buckets (
    id            INTEGER PRIMARY KEY,
    spree_id      INTEGER NOT NULL REFERENCES sprees(id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    key           TEXT NOT NULL,              -- keyboard shortcut, e.g. "left", "right", "1"
    color         TEXT NOT NULL,              -- "#rrggbb"
    position      INTEGER NOT NULL,
    collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS spree_decisions (
    spree_id      INTEGER NOT NULL REFERENCES sprees(id) ON DELETE CASCADE,
    asset_id      INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    bucket_id     INTEGER REFERENCES spree_buckets(id) ON DELETE CASCADE, -- NULL = skipped
    decided_at    INTEGER NOT NULL,
    seq           INTEGER NOT NULL,           -- monotonic per spree, for undo
    PRIMARY KEY (spree_id, asset_id)
);

-- Non-destructive develop settings (M2).
CREATE TABLE IF NOT EXISTS edits (
    asset_id      INTEGER PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    data          TEXT NOT NULL,
    hlc           INTEGER NOT NULL DEFAULT 0,
    origin_device TEXT NOT NULL DEFAULT ''
);
