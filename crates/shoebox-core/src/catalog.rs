//! The catalog: one SQLite file (`shoebox.db`) holding everything about the
//! library except pixels. Open one `Catalog` per thread (WAL allows concurrent
//! readers alongside a single writer).

use crate::hlc::{now_millis, Hlc};
use crate::model::*;
use crate::folders::FolderTree;
use crate::query::{collapse_pairs_clause, folder_prefix, Query};
use anyhow::{anyhow, Context, Result};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const SCHEMA_VERSION: i64 = 3;
const SCHEMA: &str = include_str!("schema.sql");

static HLC: OnceLock<Hlc> = OnceLock::new();

fn hlc() -> &'static Hlc {
    HLC.get_or_init(|| Hlc::new(0))
}

pub struct Catalog {
    conn: Connection,
    device_id: String,
}

/// A file found by the scanner, relative to its source root.
#[derive(Debug, Clone)]
pub struct DiscoveredFile {
    pub rel_path: String,
    pub file_name: String,
    pub ext: String,
    pub kind: AssetKind,
    pub size: u64,
    pub mtime: i64,
}

/// A unit of indexer work: an asset plus a readable path to one of its files.
#[derive(Debug, Clone)]
pub struct Work {
    pub asset_id: AssetId,
    pub kind: AssetKind,
    pub path: PathBuf,
    pub rel_path: String,
    pub size: u64,
    pub orientation: u8,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UpsertStats {
    pub new: usize,
    pub changed: usize,
    pub unchanged: usize,
}

impl Catalog {
    pub fn open(path: &Path, device_id: &str) -> Result<Self> {
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        Self::init(conn, device_id)
    }

    pub fn open_in_memory(device_id: &str) -> Result<Self> {
        Self::init(Connection::open_in_memory()?, device_id)
    }

    fn init(conn: Connection, device_id: &str) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -16000;",
        )?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < SCHEMA_VERSION {
            let tx = conn.unchecked_transaction()?;
            if version == 1 {
                migrate_v1_columns(&tx)?;
            }
            tx.execute_batch(SCHEMA)?;
            if version == 1 {
                migrate_v1_shoots(&tx)?;
            }
            tx.execute(
                "DELETE FROM collection_members WHERE collection_id IN (SELECT id FROM collections WHERE kind = ?1)",
                [CollectionKind::Ephemeral.to_i64()],
            )?;
            tx.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}"))?;
            tx.commit()?;
        } else if version > SCHEMA_VERSION {
            return Err(anyhow!(
                "catalog schema v{version} is newer than this build (v{SCHEMA_VERSION}); please update Shoebox"
            ));
        }
        // Seed the clock past anything already written so local writes stay ordered.
        let max: i64 = conn.query_row(
            "SELECT max(coalesce((SELECT max(hlc) FROM assets),0), coalesce((SELECT max(hlc) FROM collections),0), coalesce((SELECT max(hlc) FROM sprees),0))",
            [],
            |r| r.get(0),
        )?;
        hlc().observe(max);
        Ok(Self { conn, device_id: device_id.to_string() })
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    fn stamp(&self) -> (i64, &str) {
        (hlc().tick(), self.device_id.as_str())
    }

    // ------------------------------------------------------------------ devices

    pub fn register_device(&self, name: &str, os: &str) -> Result<()> {
        let (h, d) = self.stamp();
        self.conn.execute(
            "INSERT INTO devices (id, name, os, last_seen, hlc, origin_device) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET name = ?2, os = ?3, last_seen = ?4, hlc = ?5, origin_device = ?6",
            params![self.device_id, name, os, now_millis(), h, d],
        )?;
        Ok(())
    }

    pub fn devices(&self) -> Result<Vec<Device>> {
        let mut st = self.conn.prepare(
            "SELECT id, name, os, last_seen FROM devices WHERE deleted = 0 ORDER BY last_seen DESC",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Device { id: r.get(0)?, name: r.get(1)?, os: r.get(2)?, last_seen: r.get(3)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ------------------------------------------------------------------ sources

    pub fn add_source(&self, name: &str, root_path: &str, removable: bool) -> Result<Source> {
        // Re-adding the same folder on the same device revives the old source.
        if let Some(existing) = self
            .conn
            .query_row(
                "SELECT id FROM sources WHERE device_id = ?1 AND root_path = ?2",
                params![self.device_id, root_path],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            let (h, d) = self.stamp();
            self.conn.execute(
                "UPDATE sources SET deleted = 0, name = ?2, hlc = ?3, origin_device = ?4 WHERE id = ?1",
                params![existing, name, h, d],
            )?;
            return self.source(&existing)?.ok_or_else(|| anyhow!("source vanished"));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let (h, d) = self.stamp();
        self.conn.execute(
            "INSERT INTO sources (id, name, device_id, root_path, removable, added_at, hlc, origin_device)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![id, name, self.device_id, root_path, removable, now_millis(), h, d],
        )?;
        self.source(&id)?.ok_or_else(|| anyhow!("source vanished"))
    }

    fn row_source(r: &Row) -> rusqlite::Result<Source> {
        Ok(Source {
            id: r.get(0)?,
            name: r.get(1)?,
            device_id: r.get(2)?,
            root_path: r.get(3)?,
            removable: r.get(4)?,
            added_at: r.get(5)?,
            last_scan: r.get(6)?,
        })
    }

    pub fn source(&self, id: &str) -> Result<Option<Source>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, name, device_id, root_path, removable, added_at, last_scan FROM sources WHERE id = ?1",
                [id],
                Self::row_source,
            )
            .optional()?)
    }

    pub fn sources(&self) -> Result<Vec<Source>> {
        let mut st = self.conn.prepare(
            "SELECT id, name, device_id, root_path, removable, added_at, last_scan FROM sources
             WHERE deleted = 0 ORDER BY name COLLATE NOCASE",
        )?;
        let rows = st.query_map([], Self::row_source)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn source_counts(&self) -> Result<HashMap<String, u64>> {
        let mut st = self.conn.prepare(
            "SELECT source_id, count(DISTINCT asset_id) FROM files WHERE deleted = 0 GROUP BY source_id",
        )?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Point a source at a new root (drive letter changed, folder moved).
    pub fn relink_source(&self, id: &str, new_root: &str) -> Result<()> {
        let (h, d) = self.stamp();
        self.conn.execute(
            "UPDATE sources SET root_path = ?2, device_id = ?3, hlc = ?4, origin_device = ?3 WHERE id = ?1",
            params![id, new_root, d, h],
        )?;
        Ok(())
    }

    pub fn rename_source(&self, id: &str, name: &str) -> Result<()> {
        let (h, d) = self.stamp();
        self.conn.execute(
            "UPDATE sources SET name = ?2, hlc = ?3, origin_device = ?4 WHERE id = ?1",
            params![id, name, h, d],
        )?;
        Ok(())
    }

    /// Forget a source. Photos only on this source disappear from the library;
    /// nothing on disk is touched.
    pub fn remove_source(&self, id: &str) -> Result<()> {
        let (h, d) = self.stamp();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE sources SET deleted = 1, hlc = ?2, origin_device = ?3 WHERE id = ?1",
            params![id, h, d],
        )?;
        tx.execute(
            "UPDATE files SET deleted = 1, hlc = ?2, origin_device = ?3 WHERE source_id = ?1",
            params![id, h, d],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn mark_scanned(&self, id: &str) -> Result<()> {
        self.conn.execute("UPDATE sources SET last_scan = ?2 WHERE id = ?1", params![id, now_millis()])?;
        Ok(())
    }

    // ------------------------------------------------------------------ indexing

    /// Insert or refresh a batch of scanned files in one transaction.
    pub fn upsert_discovered(&self, source_id: &str, files: &[DiscoveredFile]) -> Result<UpsertStats> {
        let mut stats = UpsertStats::default();
        let (h, d) = self.stamp();
        let now = now_millis();
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut find = tx.prepare_cached(
                "SELECT id, asset_id, size, mtime, deleted FROM files WHERE source_id = ?1 AND rel_path = ?2",
            )?;
            let mut ins_asset = tx.prepare_cached(
                "INSERT INTO assets (kind, file_size, added_at, hlc, origin_device) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            let mut ins_file = tx.prepare_cached(
                "INSERT INTO files (asset_id, source_id, rel_path, dir, file_name, ext, size, mtime, hlc, origin_device)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            let mut touch_file = tx.prepare_cached(
                "UPDATE files SET size = ?2, mtime = ?3, deleted = 0, hlc = ?4, origin_device = ?5 WHERE id = ?1",
            )?;
            let mut reset_asset = tx.prepare_cached(
                "UPDATE assets SET stage = 0, file_size = ?2, deleted = 0 WHERE id = ?1",
            )?;
            let mut undelete = tx.prepare_cached("UPDATE files SET deleted = 0 WHERE id = ?1")?;

            for f in files {
                let existing = find
                    .query_row(params![source_id, f.rel_path], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, i64>(1)?,
                            r.get::<_, i64>(2)?,
                            r.get::<_, i64>(3)?,
                            r.get::<_, bool>(4)?,
                        ))
                    })
                    .optional()?;
                match existing {
                    Some((fid, aid, size, mtime, deleted)) => {
                        if size as u64 == f.size && mtime == f.mtime {
                            if deleted {
                                undelete.execute([fid])?;
                            }
                            stats.unchanged += 1;
                        } else {
                            touch_file.execute(params![fid, f.size as i64, f.mtime, h, d])?;
                            reset_asset.execute(params![aid, f.size as i64])?;
                            stats.changed += 1;
                        }
                    }
                    None => {
                        ins_asset.execute(params![f.kind.to_i64(), f.size as i64, now, h, d])?;
                        let aid = tx.last_insert_rowid();
                        ins_file.execute(params![
                            aid,
                            source_id,
                            f.rel_path,
                            dir_of(&f.rel_path),
                            f.file_name,
                            f.ext,
                            f.size as i64,
                            f.mtime,
                            h,
                            d
                        ])?;
                        stats.new += 1;
                    }
                }
            }
        }
        tx.commit()?;
        Ok(stats)
    }

    /// After a full scan, mark files that no longer exist as deleted.
    pub fn prune_missing(&self, source_id: &str, seen: &std::collections::HashSet<String>) -> Result<usize> {
        let mut st = self
            .conn
            .prepare("SELECT id, rel_path FROM files WHERE source_id = ?1 AND deleted = 0")?;
        let gone: Vec<i64> = st
            .query_map([source_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .filter_map(|r| r.ok())
            .filter(|(_, p)| !seen.contains(p))
            .map(|(id, _)| id)
            .collect();
        let (h, d) = self.stamp();
        let tx = self.conn.unchecked_transaction()?;
        for id in &gone {
            tx.execute(
                "UPDATE files SET deleted = 1, hlc = ?2, origin_device = ?3 WHERE id = ?1",
                params![id, h, d],
            )?;
        }
        tx.commit()?;
        Ok(gone.len())
    }

    /// Fetch assets waiting at `stage` that have a file on an online source.
    /// `priority` ids (e.g. what is on screen) are returned first.
    pub fn pending(
        &self,
        stage: IndexStage,
        online: &[(String, PathBuf)],
        priority: &[AssetId],
        limit: usize,
    ) -> Result<Vec<Work>> {
        if online.is_empty() {
            return Ok(vec![]);
        }
        let roots: HashMap<&str, &PathBuf> = online.iter().map(|(id, p)| (id.as_str(), p)).collect();
        let src_list = online.iter().map(|(id, _)| format!("'{}'", id.replace('\'', "''"))).collect::<Vec<_>>().join(",");
        let prio_list = priority.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
        let prio_order = if priority.is_empty() {
            String::new()
        } else {
            format!("(a.id IN ({prio_list})) DESC, ")
        };
        let sql = format!(
            "SELECT a.id, a.kind, f.source_id, f.rel_path, f.size, a.orientation
             FROM assets a JOIN files f ON f.asset_id = a.id
             WHERE a.stage = ?1 AND a.deleted = 0 AND f.deleted = 0 AND f.source_id IN ({src_list})
             GROUP BY a.id
             ORDER BY {prio_order}a.id DESC
             LIMIT ?2"
        );
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(params![stage.to_i64(), limit as i64], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, kind, src, rel, size, orient) = row?;
            if let Some(root) = roots.get(src.as_str()) {
                out.push(Work {
                    asset_id: id,
                    kind: AssetKind::from_i64(kind),
                    path: root.join(&rel),
                    rel_path: rel,
                    size: size as u64,
                    orientation: orient as u8,
                });
            }
        }
        Ok(out)
    }

    /// Store metadata. If another asset already has this content hash (same photo
    /// in two places), the file is merged into it and the provisional asset is
    /// dropped. Returns the surviving asset id.
    pub fn apply_metadata(&self, asset_id: AssetId, m: &ExtractedMeta) -> Result<AssetId> {
        let (h, d) = self.stamp();
        let tx = self.conn.unchecked_transaction()?;
        let other: Option<i64> = tx
            .query_row(
                "SELECT id FROM assets WHERE content_hash = ?1 AND id != ?2",
                params![m.content_hash, asset_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(keep) = other {
            tx.execute("UPDATE files SET asset_id = ?1 WHERE asset_id = ?2", params![keep, asset_id])?;
            tx.execute(
                "INSERT INTO collection_items (collection_id, asset_id, added_at, excluded, hlc, origin_device)
                 SELECT collection_id, ?1, added_at, excluded, hlc, origin_device FROM collection_items WHERE asset_id = ?2
                 ON CONFLICT(collection_id, asset_id) DO UPDATE SET
                    excluded = collection_items.excluded OR excluded.excluded",
                params![keep, asset_id],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO collection_members (collection_id, asset_id)
                 SELECT collection_id, ?1 FROM collection_members WHERE asset_id = ?2",
                params![keep, asset_id],
            )?;
            tx.execute(
                "DELETE FROM collection_members WHERE asset_id = ?1 AND collection_id IN (
                    SELECT collection_id FROM collection_items WHERE asset_id = ?1 AND excluded = 1)",
                [keep],
            )?;
            tx.execute("UPDATE assets SET deleted = 0 WHERE id = ?1", [keep])?;
            tx.execute("DELETE FROM assets WHERE id = ?1", [asset_id])?;
            tx.commit()?;
            return Ok(keep);
        }
        tx.execute(
            "UPDATE assets SET content_hash = ?2, width = coalesce(?3, width), height = coalesce(?4, height),
               orientation = ?5, taken_at = ?6, camera_make = ?7, camera_model = ?8, lens = ?9, iso = ?10,
               aperture = ?11, shutter = ?12, focal_length = ?13, gps_lat = ?14, gps_lon = ?15,
               pair_key = ?16, stage = ?17, hlc = ?18, origin_device = ?19
             WHERE id = ?1",
            params![
                asset_id,
                m.content_hash,
                m.width,
                m.height,
                m.orientation as i64,
                m.taken_at,
                m.camera_make,
                m.camera_model,
                m.lens,
                m.iso,
                m.aperture,
                m.shutter,
                m.focal_length,
                m.gps.map(|g| g.0),
                m.gps.map(|g| g.1),
                m.pair_key,
                IndexStage::Metadata.to_i64(),
                h,
                d
            ],
        )?;
        tx.commit()?;
        Ok(asset_id)
    }

    pub fn apply_analysis(&self, asset_id: AssetId, a: &Analysis) -> Result<()> {
        let palette = serde_json::to_string(&a.palette)?;
        self.conn.execute(
            "UPDATE assets SET thumbhash = ?2, palette = ?3, hue = ?4, phash = ?5, sharpness = ?6,
               width = coalesce(width, ?7), height = coalesce(height, ?8), stage = ?9
             WHERE id = ?1",
            params![
                asset_id,
                a.thumbhash,
                palette,
                a.hue,
                a.phash as i64,
                a.sharpness,
                a.width,
                a.height,
                IndexStage::Analysed.to_i64()
            ],
        )?;
        Ok(())
    }

    pub fn mark_failed(&self, asset_id: AssetId) -> Result<()> {
        self.conn.execute(
            "UPDATE assets SET stage = ?2 WHERE id = ?1",
            params![asset_id, IndexStage::Failed.to_i64()],
        )?;
        Ok(())
    }

    /// Queue failed assets for another attempt.
    pub fn retry_failed(&self) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE assets SET stage = CASE WHEN content_hash IS NULL THEN 0 ELSE 1 END WHERE stage = ?1",
            [IndexStage::Failed.to_i64()],
        )?)
    }

    pub fn stats(&self) -> Result<LibraryStats> {
        let visible = "a.deleted = 0 AND EXISTS (SELECT 1 FROM files f WHERE f.asset_id = a.id AND f.deleted = 0)";
        Ok(self.conn.query_row(
            &format!(
                "SELECT count(*),
                    sum(a.stage = 0), sum(a.stage = 1), sum(a.stage = 2), sum(a.stage = 99),
                    sum(NOT EXISTS (SELECT 1 FROM collection_members m WHERE m.asset_id = a.id)),
                    sum(a.flag = 1), sum(a.flag = 2)
                 FROM assets a WHERE {visible} AND {}",
                collapse_pairs_clause()
            ),
            [],
            |r| {
                let g = |i| r.get::<_, Option<i64>>(i).map(|v| v.unwrap_or(0) as u64);
                Ok(LibraryStats {
                    total: g(0)?,
                    pending_metadata: g(1)?,
                    pending_thumbs: g(2)?,
                    pending_analysis: g(3)?,
                    failed: g(4)?,
                    unsorted: g(5)?,
                    picks: g(6)?,
                    rejects: g(7)?,
                })
            },
        )?)
    }

    // ------------------------------------------------------------------ browsing

    fn visible_clause() -> &'static str {
        "EXISTS (SELECT 1 FROM files f0 WHERE f0.asset_id = a.id AND f0.deleted = 0)"
    }

    pub fn query_ids(&self, q: &Query) -> Result<Vec<AssetId>> {
        let c = q.compile();
        let sql = format!(
            "SELECT a.id FROM assets a WHERE {} AND {} ORDER BY {}",
            c.where_sql,
            Self::visible_clause(),
            c.order_sql
        );
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(params_from_iter(c.params.iter()), |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn query_grid(&self, q: &Query) -> Result<Vec<GridItem>> {
        let c = q.compile();
        let sql = format!(
            "SELECT a.id, a.kind, a.width, a.height, a.orientation, a.rating, a.flag, a.color_label,
                    a.thumbhash, a.taken_at, a.stage,
                    (a.pair_key IS NOT NULL AND EXISTS (SELECT 1 FROM assets p WHERE p.pair_key = a.pair_key
                        AND p.id != a.id AND p.deleted = 0))
             FROM assets a WHERE {} AND {} ORDER BY {}",
            c.where_sql,
            Self::visible_clause(),
            c.order_sql
        );
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(params_from_iter(c.params.iter()), Self::row_grid)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn grid_items(&self, ids: &[AssetId]) -> Result<Vec<GridItem>> {
        let mut st = self.conn.prepare_cached(
            "SELECT a.id, a.kind, a.width, a.height, a.orientation, a.rating, a.flag, a.color_label,
                    a.thumbhash, a.taken_at, a.stage,
                    (a.pair_key IS NOT NULL AND EXISTS (SELECT 1 FROM assets p WHERE p.pair_key = a.pair_key
                        AND p.id != a.id AND p.deleted = 0))
             FROM assets a WHERE a.id = ?1",
        )?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(item) = st.query_row([id], Self::row_grid).optional()? {
                out.push(item);
            }
        }
        Ok(out)
    }

    fn row_grid(r: &Row) -> rusqlite::Result<GridItem> {
        Ok(GridItem {
            id: r.get(0)?,
            kind: AssetKind::from_i64(r.get(1)?),
            width: r.get(2)?,
            height: r.get(3)?,
            orientation: r.get::<_, i64>(4)? as u8,
            rating: r.get::<_, i64>(5)? as u8,
            flag: Flag::from_i64(r.get(6)?),
            color_label: ColorLabel::from_i64(r.get(7)?),
            thumbhash: r.get(8)?,
            taken_at: r.get(9)?,
            stage: IndexStage::from_i64(r.get(10)?),
            paired: r.get(11)?,
        })
    }

    pub fn asset_detail(&self, id: AssetId) -> Result<Option<AssetDetail>> {
        let base = self
            .conn
            .query_row(
                "SELECT id, content_hash, kind, file_size, width, height, orientation, taken_at, camera_make,
                        camera_model, lens, iso, aperture, shutter, focal_length, gps_lat, gps_lon, rating, flag,
                        color_label, palette, hue, sharpness, stage
                 FROM assets WHERE id = ?1",
                [id],
                |r| {
                    let palette: Option<String> = r.get(20)?;
                    let lat: Option<f64> = r.get(15)?;
                    let lon: Option<f64> = r.get(16)?;
                    Ok(AssetDetail {
                        id: r.get(0)?,
                        content_hash: r.get(1)?,
                        kind: AssetKind::from_i64(r.get(2)?),
                        file_size: r.get::<_, i64>(3)? as u64,
                        width: r.get(4)?,
                        height: r.get(5)?,
                        orientation: r.get::<_, i64>(6)? as u8,
                        taken_at: r.get(7)?,
                        camera_make: r.get(8)?,
                        camera_model: r.get(9)?,
                        lens: r.get(10)?,
                        iso: r.get(11)?,
                        aperture: r.get(12)?,
                        shutter: r.get(13)?,
                        focal_length: r.get(14)?,
                        gps: lat.zip(lon),
                        rating: r.get::<_, i64>(17)? as u8,
                        flag: Flag::from_i64(r.get(18)?),
                        color_label: ColorLabel::from_i64(r.get(19)?),
                        palette: palette.and_then(|p| serde_json::from_str(&p).ok()).unwrap_or_default(),
                        hue: r.get(21)?,
                        sharpness: r.get(22)?,
                        stage: IndexStage::from_i64(r.get(23)?),
                        ..Default::default()
                    })
                },
            )
            .optional()?;
        let Some(mut d) = base else { return Ok(None) };
        d.files = self.files_of(id)?;
        d.things = self.things_of(id)?;
        {
            let mut st = self.conn.prepare_cached(
                "SELECT c.id, c.name FROM collection_members m JOIN collections c ON c.id = m.collection_id
                 WHERE m.asset_id = ?1 AND c.deleted = 0 ORDER BY c.kind, c.name COLLATE NOCASE",
            )?;
            d.collections =
                st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        }
        Ok(Some(d))
    }

    pub fn files_of(&self, id: AssetId) -> Result<Vec<FileLocation>> {
        let mut st = self.conn.prepare_cached(
            "SELECT f.id, f.source_id, f.rel_path, f.file_name, f.size, s.root_path, f.dir
             FROM files f JOIN sources s ON s.id = f.source_id
             WHERE f.asset_id = ?1 AND f.deleted = 0 AND s.deleted = 0",
        )?;
        let rows = st.query_map([id], |r| {
            let root: String = r.get(5)?;
            let rel: String = r.get(2)?;
            Ok(FileLocation {
                file_id: r.get(0)?,
                source_id: r.get(1)?,
                abs_path: Path::new(&root).join(&rel).to_string_lossy().into_owned(),
                rel_path: rel,
                dir: r.get(6)?,
                file_name: r.get(3)?,
                size: r.get::<_, i64>(4)? as u64,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Best file to *display* for an asset on this machine. For a RAW with a JPEG
    /// sibling the JPEG is preferred: it decodes an order of magnitude faster.
    pub fn display_path(&self, id: AssetId, online: &[String]) -> Result<Option<(PathBuf, AssetKind)>> {
        let kind: Option<i64> =
            self.conn.query_row("SELECT kind FROM assets WHERE id = ?1", [id], |r| r.get(0)).optional()?;
        let Some(kind) = kind.map(AssetKind::from_i64) else { return Ok(None) };
        let mut candidates: Vec<(AssetId, AssetKind)> = vec![];
        if kind == AssetKind::Raw {
            let mut st = self.conn.prepare_cached(
                "SELECT p.id FROM assets a JOIN assets p ON p.pair_key = a.pair_key AND p.id != a.id
                 WHERE a.id = ?1 AND p.kind = ?2 AND p.deleted = 0",
            )?;
            for pid in st.query_map(params![id, AssetKind::Jpeg.to_i64()], |r| r.get::<_, i64>(0))? {
                candidates.push((pid?, AssetKind::Jpeg));
            }
        }
        candidates.push((id, kind));
        for (aid, k) in candidates {
            for f in self.files_of(aid)? {
                if online.iter().any(|s| s == &f.source_id) {
                    return Ok(Some((PathBuf::from(f.abs_path), k)));
                }
            }
        }
        Ok(None)
    }

    /// Distinct values for filter pickers.
    pub fn distinct(&self, column: &str) -> Result<Vec<(String, u64)>> {
        let col = match column {
            "camera_model" | "lens" | "camera_make" => column,
            _ => return Err(anyhow!("unsupported column {column}")),
        };
        let mut st = self.conn.prepare(&format!(
            "SELECT {col}, count(*) FROM assets WHERE {col} IS NOT NULL AND deleted = 0
             GROUP BY {col} ORDER BY count(*) DESC"
        ))?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ------------------------------------------------------------------ culling

    fn update_assets(&self, ids: &[AssetId], set: &str, value: i64) -> Result<()> {
        let (h, d) = self.stamp();
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut st = tx.prepare(&format!(
                "UPDATE assets SET {set} = ?2, hlc = ?3, origin_device = ?4 WHERE id = ?1"
            ))?;
            for id in ids {
                st.execute(params![id, value, h, d])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_rating(&self, ids: &[AssetId], rating: u8) -> Result<()> {
        self.update_assets(ids, "rating", rating.min(5) as i64)
    }

    pub fn set_flag(&self, ids: &[AssetId], flag: Flag) -> Result<()> {
        self.update_assets(ids, "flag", flag.to_i64())
    }

    pub fn set_color_label(&self, ids: &[AssetId], label: ColorLabel) -> Result<()> {
        self.update_assets(ids, "color_label", label.to_i64())
    }

    /// Called after the original files were moved to the OS trash.
    pub fn forget_assets(&self, ids: &[AssetId]) -> Result<()> {
        let (h, d) = self.stamp();
        let tx = self.conn.unchecked_transaction()?;
        for id in ids {
            tx.execute(
                "UPDATE assets SET deleted = 1, hlc = ?2, origin_device = ?3 WHERE id = ?1",
                params![id, h, d],
            )?;
            tx.execute(
                "UPDATE files SET deleted = 1, hlc = ?2, origin_device = ?3 WHERE asset_id = ?1",
                params![id, h, d],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    // ------------------------------------------------------------------ things

    pub fn create_thing(&self, name: &str, kind: ThingKind) -> Result<i64> {
        if let Some(id) = self
            .conn
            .query_row(
                "SELECT id FROM things WHERE name = ?1 COLLATE NOCASE AND deleted = 0",
                [name],
                |r| r.get(0),
            )
            .optional()?
        {
            return Ok(id);
        }
        let (h, d) = self.stamp();
        self.conn.execute(
            "INSERT INTO things (uid, name, kind, hlc, origin_device) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![uuid::Uuid::new_v4().to_string(), name, kind.to_i64(), h, d],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn things(&self) -> Result<Vec<Thing>> {
        let mut st = self.conn.prepare(
            "SELECT t.id, t.name, t.kind, count(at.asset_id) FROM things t
             LEFT JOIN asset_things at ON at.thing_id = t.id
             WHERE t.deleted = 0 GROUP BY t.id ORDER BY t.kind, t.name COLLATE NOCASE",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Thing {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: ThingKind::from_i64(r.get(2)?),
                count: r.get::<_, i64>(3)? as u32,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn things_of(&self, asset: AssetId) -> Result<Vec<Thing>> {
        let mut st = self.conn.prepare_cached(
            "SELECT t.id, t.name, t.kind FROM asset_things at JOIN things t ON t.id = at.thing_id
             WHERE at.asset_id = ?1 AND t.deleted = 0 ORDER BY t.name",
        )?;
        let rows = st.query_map([asset], |r| {
            Ok(Thing { id: r.get(0)?, name: r.get(1)?, kind: ThingKind::from_i64(r.get(2)?), count: 0 })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn tag(&self, ids: &[AssetId], thing: i64) -> Result<()> {
        let (h, d) = self.stamp();
        let tx = self.conn.unchecked_transaction()?;
        for id in ids {
            tx.execute(
                "INSERT OR IGNORE INTO asset_things (asset_id, thing_id, hlc, origin_device) VALUES (?1, ?2, ?3, ?4)",
                params![id, thing, h, d],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn untag(&self, ids: &[AssetId], thing: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for id in ids {
            tx.execute("DELETE FROM asset_things WHERE asset_id = ?1 AND thing_id = ?2", params![id, thing])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_thing(&self, id: i64) -> Result<()> {
        let (h, d) = self.stamp();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("UPDATE things SET deleted = 1, hlc = ?2, origin_device = ?3 WHERE id = ?1", params![id, h, d])?;
        tx.execute("DELETE FROM asset_things WHERE thing_id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    // ------------------------------------------------------------------ collections

    pub fn create_collection(&self, name: &str, kind: CollectionKind, query: Option<&Query>) -> Result<i64> {
        let (h, d) = self.stamp();
        self.conn.execute(
            "INSERT INTO collections (uid, name, kind, query, created_at, hlc, origin_device)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                uuid::Uuid::new_v4().to_string(),
                name,
                kind.to_i64(),
                query.map(|q| q.to_json()),
                now_millis(),
                h,
                d
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn collections(&self) -> Result<Vec<Collection>> {
        let mut st = self.conn.prepare(
            "SELECT c.id, c.uid, c.name, c.kind, c.description, c.drive_link, c.spree_id, c.created_at,
                    (SELECT count(*) FROM collection_members m JOIN assets a ON a.id = m.asset_id
                       WHERE m.collection_id = c.id AND a.deleted = 0),
                    (SELECT m.asset_id FROM collection_members m JOIN assets a ON a.id = m.asset_id
                       WHERE m.collection_id = c.id AND a.deleted = 0
                       ORDER BY a.rating DESC, a.taken_at DESC LIMIT 1)
             FROM collections c WHERE c.deleted = 0 AND c.kind != ?1 ORDER BY c.kind, c.name COLLATE NOCASE",
        )?;
        let rows = st.query_map([CollectionKind::Ephemeral.to_i64()], |r| {
            Ok(Collection {
                id: r.get(0)?,
                uid: r.get(1)?,
                name: r.get(2)?,
                kind: CollectionKind::from_i64(r.get(3)?),
                description: r.get(4)?,
                drive_link: r.get(5)?,
                spree_id: r.get(6)?,
                created_at: r.get(7)?,
                count: r.get::<_, i64>(8)? as u32,
                cover: r.get(9)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn collection_query(&self, id: i64) -> Result<Option<Query>> {
        let q: Option<String> =
            self.conn.query_row("SELECT query FROM collections WHERE id = ?1", [id], |r| r.get(0))?;
        q.map(|s| Query::from_json(&s)).transpose()
    }

    pub fn add_to_collection(&self, id: i64, ids: &[AssetId]) -> Result<()> {
        let (h, d) = self.stamp();
        let now = now_millis();
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut st = tx.prepare(
                "INSERT INTO collection_items (collection_id, asset_id, added_at, excluded, hlc, origin_device)
                 VALUES (?1, ?2, ?3, 0, ?4, ?5)
                 ON CONFLICT(collection_id, asset_id) DO UPDATE SET excluded = 0, hlc = ?4, origin_device = ?5",
            )?;
            // Membership of this collection is immediate; parents catch up on rebuild_members.
            let mut mem = tx.prepare(
                "INSERT OR IGNORE INTO collection_members (collection_id, asset_id)
                 SELECT id, ?2 FROM collections WHERE id = ?1 AND kind = ?3 AND deleted = 0",
            )?;
            for a in ids {
                st.execute(params![id, a, now, h, d])?;
                mem.execute(params![id, a, CollectionKind::Manual.to_i64()])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Take photos out of a collection. They are recorded as excluded, so a
    /// folder or collection the collection includes does not bring them back.
    pub fn remove_from_collection(&self, id: i64, ids: &[AssetId]) -> Result<()> {
        let (h, d) = self.stamp();
        let now = now_millis();
        let tx = self.conn.unchecked_transaction()?;
        for a in ids {
            tx.execute(
                "INSERT INTO collection_items (collection_id, asset_id, added_at, excluded, hlc, origin_device)
                 VALUES (?1, ?2, ?3, 1, ?4, ?5)
                 ON CONFLICT(collection_id, asset_id) DO UPDATE SET excluded = 1, hlc = ?4, origin_device = ?5",
                params![id, a, now, h, d],
            )?;
            tx.execute("DELETE FROM collection_members WHERE collection_id = ?1 AND asset_id = ?2", params![id, a])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Include a whole folder collection (recursively) in a custom collection.
    pub fn link_folder(&self, id: i64, folder: &FolderRef) -> Result<()> {
        let (h, d) = self.stamp();
        self.conn.execute(
            "INSERT OR IGNORE INTO collection_links (collection_id, source_id, dir, added_at, hlc, origin_device)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, folder.source_id, folder.dir, now_millis(), h, d],
        )?;
        Ok(())
    }

    /// Include collection `child` in collection `id`. Refused if it would make a cycle.
    pub fn link_collection(&self, id: i64, child: i64) -> Result<()> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, rusqlite::TransactionBehavior::Immediate)?;
        if id == child || self.collection_descendants(child)?.contains(&id) {
            return Err(anyhow!("a collection can't contain itself"));
        }
        let (h, d) = self.stamp();
        tx.execute(
            "INSERT OR IGNORE INTO collection_links (collection_id, child_id, added_at, hlc, origin_device)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, child, now_millis(), h, d],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn unlink(&self, link_id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM collection_links WHERE id = ?1", [link_id])?;
        Ok(())
    }

    /// Every link of every live collection.
    pub fn collection_links(&self) -> Result<Vec<CollectionLink>> {
        let mut st = self.conn.prepare(
            "SELECT l.id, l.collection_id, l.source_id, l.dir, l.child_id FROM collection_links l
             JOIN collections c ON c.id = l.collection_id
             LEFT JOIN collections k ON k.id = l.child_id
             WHERE c.deleted = 0 AND c.kind != ?1
               AND (l.child_id IS NULL OR (k.deleted = 0 AND k.kind != ?1))
             ORDER BY l.added_at, l.id",
        )?;
        let rows = st.query_map([CollectionKind::Ephemeral.to_i64()], |r| {
            let source: Option<String> = r.get(2)?;
            let dir: Option<String> = r.get(3)?;
            let child: Option<i64> = r.get(4)?;
            Ok(CollectionLink {
                id: r.get(0)?,
                collection_id: r.get(1)?,
                target: match child {
                    Some(c) => LinkTarget::Collection(c),
                    None => LinkTarget::Folder(FolderRef::new(source.unwrap_or_default(), dir.unwrap_or_default())),
                },
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Collections reachable from `id` through links (not including `id`).
    fn collection_descendants(&self, id: i64) -> Result<HashSet<i64>> {
        let mut st = self.conn.prepare(
            "WITH RECURSIVE d(id) AS (
                SELECT child_id FROM collection_links WHERE collection_id = ?1 AND child_id IS NOT NULL
                UNION SELECT l.child_id FROM collection_links l JOIN d ON l.collection_id = d.id
                      WHERE l.child_id IS NOT NULL)
             SELECT id FROM d",
        )?;
        let rows = st.query_map([id], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Recompute `collection_members` for every custom and spree collection:
    /// (photos added ∪ included folders ∪ included collections) − excluded photos.
    /// Run after collection rules change and after scans (folders gain photos).
    /// Heavy for big libraries: call it off the UI thread.
    pub fn rebuild_members(&self) -> Result<usize> {
        // Keep the input snapshot and replacement atomic with respect to scans and edits.
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, rusqlite::TransactionBehavior::Immediate)?;
        let cols: Vec<i64> = {
            let mut st = self.conn.prepare("SELECT id FROM collections WHERE deleted = 0 AND kind = ?1")?;
            let rows = st.query_map([CollectionKind::Manual.to_i64()], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut included: HashMap<i64, Vec<AssetId>> = HashMap::new();
        let mut excluded: HashMap<i64, HashSet<AssetId>> = HashMap::new();
        {
            let mut st = self.conn.prepare(
                "SELECT ci.collection_id, ci.asset_id, ci.excluded FROM collection_items ci
                 JOIN assets a ON a.id = ci.asset_id WHERE a.deleted = 0",
            )?;
            let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, bool>(2)?)))?;
            for row in rows {
                let (c, a, ex) = row?;
                if ex {
                    excluded.entry(c).or_default().insert(a);
                } else {
                    included.entry(c).or_default().push(a);
                }
            }
        }
        let mut links: HashMap<i64, Vec<LinkTarget>> = HashMap::new();
        for l in self.collection_links()? {
            links.entry(l.collection_id).or_default().push(l.target);
        }

        let mut folder_cache: HashMap<FolderRef, Vec<AssetId>> = HashMap::new();
        let mut memo: HashMap<i64, HashSet<AssetId>> = HashMap::new();
        let mut stack: Vec<i64> = vec![];
        for &c in &cols {
            self.resolve(c, &included, &excluded, &links, &mut folder_cache, &mut memo, &mut stack)?;
        }

        tx.execute("DELETE FROM collection_members", [])?;
        let mut n = 0;
        {
            let mut ins = tx.prepare("INSERT INTO collection_members (collection_id, asset_id) VALUES (?1, ?2)")?;
            for &c in &cols {
                for a in memo.get(&c).into_iter().flatten() {
                    ins.execute(params![c, a])?;
                    n += 1;
                }
            }
        }
        tx.commit()?;
        Ok(n)
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve(
        &self,
        id: i64,
        included: &HashMap<i64, Vec<AssetId>>,
        excluded: &HashMap<i64, HashSet<AssetId>>,
        links: &HashMap<i64, Vec<LinkTarget>>,
        folders: &mut HashMap<FolderRef, Vec<AssetId>>,
        memo: &mut HashMap<i64, HashSet<AssetId>>,
        stack: &mut Vec<i64>,
    ) -> Result<HashSet<AssetId>> {
        if let Some(m) = memo.get(&id) {
            return Ok(m.clone());
        }
        if stack.contains(&id) {
            return Ok(HashSet::new()); // cycle (link_collection refuses these; be safe)
        }
        stack.push(id);
        let mut set: HashSet<AssetId> = included.get(&id).into_iter().flatten().copied().collect();
        for t in links.get(&id).into_iter().flatten() {
            match t {
                LinkTarget::Folder(f) => {
                    if !folders.contains_key(f) {
                        let ids = self.folder_assets(f)?;
                        folders.insert(f.clone(), ids);
                    }
                    set.extend(folders[f].iter().copied());
                }
                LinkTarget::Collection(c) => {
                    let child = self.resolve(*c, included, excluded, links, folders, memo, stack)?;
                    set.extend(child);
                }
            }
        }
        if let Some(ex) = excluded.get(&id) {
            set.retain(|a| !ex.contains(a));
        }
        stack.pop();
        memo.insert(id, set.clone());
        Ok(set)
    }

    /// Every live photo in a folder collection, recursively.
    pub fn folder_assets(&self, f: &FolderRef) -> Result<Vec<AssetId>> {
        // ?2 is always bound; for the root it matches every dir.
        let dir_match = if f.dir.is_empty() { "?2 = ''".to_string() } else { folder_prefix("f.dir", "?2") };
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT DISTINCT f.asset_id FROM files f JOIN assets a ON a.id = f.asset_id
             WHERE f.deleted = 0 AND a.deleted = 0 AND f.source_id = ?1 AND {dir_match}"
        ))?;
        let rows = st.query_map(params![f.source_id, f.dir], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The folder collections of a source with recursive and not-yet-sorted
    /// counts and cover photos (newest first). Reads every file row of the
    /// source: call it off the UI thread.
    pub fn folder_tree(&self, source_id: &str) -> Result<FolderTree> {
        let mut st = self.conn.prepare(
            "SELECT f.dir, a.id, EXISTS (SELECT 1 FROM collection_members m WHERE m.asset_id = a.id)
             FROM files f JOIN assets a ON a.id = f.asset_id
             WHERE f.source_id = ?1 AND f.deleted = 0 AND a.deleted = 0
             ORDER BY a.taken_at IS NULL, a.taken_at DESC, a.id DESC",
        )?;
        let rows: Vec<(String, AssetId, bool)> = st
            .query_map([source_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut tree = FolderTree::build(source_id, rows);
        let covers: HashSet<AssetId> =
            tree.nodes.iter().flat_map(|n| n.covers.iter().chain(&n.unsorted_covers).copied()).collect();
        let mut st = self.conn.prepare_cached("SELECT thumbhash FROM assets WHERE id = ?1")?;
        for id in covers {
            if let Some(h) = st.query_row([id], |r| r.get::<_, Option<Vec<u8>>>(0)).optional()?.flatten() {
                tree.hashes.insert(id, h);
            }
        }
        Ok(tree)
    }

    pub fn rename_collection(&self, id: i64, name: &str) -> Result<()> {
        let (h, d) = self.stamp();
        self.conn.execute(
            "UPDATE collections SET name = ?2, hlc = ?3, origin_device = ?4 WHERE id = ?1",
            params![id, name, h, d],
        )?;
        Ok(())
    }

    /// Keep an ephemeral (spree bucket) collection as a regular one.
    pub fn promote_collection(&self, id: i64, name: &str) -> Result<()> {
        let (h, d) = self.stamp();
        let tx = self.conn.unchecked_transaction()?;
        let updated = tx.execute(
            "UPDATE collections SET kind = ?2, name = ?3, hlc = ?4, origin_device = ?5 WHERE id = ?1 AND deleted = 0",
            params![id, CollectionKind::Manual.to_i64(), name, h, d],
        )?;
        if updated == 0 {
            return Err(anyhow!("collection no longer exists"));
        }
        tx.execute("UPDATE spree_buckets SET name = ?2 WHERE collection_id = ?1", params![id, name])?;
        tx.execute(
            "INSERT OR IGNORE INTO collection_members (collection_id, asset_id)
             SELECT collection_id, asset_id FROM collection_items WHERE collection_id = ?1 AND excluded = 0",
            [id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_collection(&self, id: i64) -> Result<()> {
        let (h, d) = self.stamp();
        let tx = self.conn.unchecked_transaction()?;
        let spree_bucket: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM spree_buckets WHERE collection_id = ?1)",
            [id], |r| r.get(0),
        )?;
        tx.execute(
            "UPDATE collections SET deleted = NOT ?4, kind = CASE WHEN ?4 THEN ?5 ELSE kind END,
                    hlc = ?2, origin_device = ?3 WHERE id = ?1",
            params![id, h, d, spree_bucket, CollectionKind::Ephemeral.to_i64()],
        )?;
        tx.execute("DELETE FROM collection_items WHERE collection_id = ?1", [id])?;
        tx.execute("DELETE FROM collection_links WHERE collection_id = ?1 OR child_id = ?1", [id])?;
        tx.execute("DELETE FROM collection_members WHERE collection_id = ?1", [id])?;
        if spree_bucket {
            tx.execute(
                "INSERT INTO collection_items (collection_id, asset_id, added_at, hlc, origin_device)
                 SELECT ?1, d.asset_id, d.decided_at, ?2, ?3 FROM spree_decisions d
                 JOIN spree_buckets b ON b.id = d.bucket_id WHERE b.collection_id = ?1",
                params![id, h, d],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_drive_link(&self, id: i64, folder_id: &str, link: &str) -> Result<()> {
        let (h, d) = self.stamp();
        self.conn.execute(
            "UPDATE collections SET drive_folder_id = ?2, drive_link = ?3, hlc = ?4, origin_device = ?5 WHERE id = ?1",
            params![id, folder_id, link, h, d],
        )?;
        Ok(())
    }

    // ------------------------------------------------------------------ sprees

    /// Freeze the photos matching `query` into a new spree with the given buckets.
    /// Each bucket is backed by an ephemeral collection that fills as she sorts.
    pub fn create_spree(&self, name: &str, query: &Query, buckets: &[NewBucket]) -> Result<i64> {
        if buckets.is_empty() {
            return Err(anyhow!("a spree needs at least one bucket"));
        }
        let ids = self.query_ids(query)?;
        if ids.is_empty() {
            return Err(anyhow!("No photos match this spree"));
        }
        let (h, d) = self.stamp();
        let now = now_millis();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO sprees (uid, name, query, created_at, updated_at, hlc, origin_device)
             VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6)",
            params![uuid::Uuid::new_v4().to_string(), name, query.to_json(), now, h, d],
        )?;
        let spree_id = tx.last_insert_rowid();
        {
            let mut st = tx.prepare("INSERT INTO spree_items (spree_id, position, asset_id) VALUES (?1, ?2, ?3)")?;
            for (i, a) in ids.iter().enumerate() {
                st.execute(params![spree_id, i as i64, a])?;
            }
        }
        for (i, b) in buckets.iter().enumerate() {
            tx.execute(
                "INSERT INTO collections (uid, name, kind, spree_id, created_at, hlc, origin_device)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    uuid::Uuid::new_v4().to_string(),
                    format!("{name} · {}", b.name),
                    CollectionKind::Ephemeral.to_i64(),
                    spree_id,
                    now,
                    h,
                    d
                ],
            )?;
            let cid = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO spree_buckets (spree_id, name, key, color, position, collection_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![spree_id, b.name, b.key, b.color, i as i64, cid],
            )?;
        }
        tx.commit()?;
        Ok(spree_id)
    }

    pub fn sprees(&self) -> Result<Vec<Spree>> {
        let ids: Vec<i64> = {
            let mut st = self.conn.prepare("SELECT id FROM sprees WHERE deleted = 0 ORDER BY status, updated_at DESC")?;
            let rows = st.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        ids.into_iter().filter_map(|id| self.spree(id).transpose()).collect()
    }

    pub fn spree(&self, id: i64) -> Result<Option<Spree>> {
        let base = self
            .conn
            .query_row(
                "SELECT s.id, s.uid, s.name, s.status, s.cursor, s.created_at, s.updated_at,
                        (SELECT count(*) FROM spree_items i WHERE i.spree_id = s.id),
                        (SELECT count(*) FROM spree_decisions d WHERE d.spree_id = s.id)
                 FROM sprees s WHERE s.id = ?1 AND s.deleted = 0",
                [id],
                |r| {
                    Ok(Spree {
                        id: r.get(0)?,
                        uid: r.get(1)?,
                        name: r.get(2)?,
                        status: SpreeStatus::from_i64(r.get(3)?),
                        cursor: r.get(4)?,
                        created_at: r.get(5)?,
                        updated_at: r.get(6)?,
                        total: r.get::<_, i64>(7)? as u32,
                        decided: r.get::<_, i64>(8)? as u32,
                        buckets: vec![],
                    })
                },
            )
            .optional()?;
        let Some(mut s) = base else { return Ok(None) };
        let mut st = self.conn.prepare_cached(
            "SELECT b.id, CASE WHEN c.kind = ?2 AND c.deleted = 0 THEN c.name ELSE b.name END,
                    b.key, b.color, b.position, b.collection_id,
                    (SELECT count(*) FROM spree_decisions d WHERE d.bucket_id = b.id),
                    c.kind = ?2 AND c.deleted = 0
             FROM spree_buckets b JOIN collections c ON c.id = b.collection_id WHERE b.spree_id = ?1 ORDER BY b.position",
        )?;
        s.buckets = st
            .query_map(params![id, CollectionKind::Manual.to_i64()], |r| {
                Ok(SpreeBucket {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    key: r.get(2)?,
                    color: r.get(3)?,
                    position: r.get(4)?,
                    collection_id: r.get(5)?,
                    count: r.get::<_, i64>(6)? as u32,
                    saved: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some(s))
    }

    pub fn spree_items(&self, id: i64) -> Result<Vec<AssetId>> {
        let mut st = self
            .conn
            .prepare_cached("SELECT asset_id FROM spree_items WHERE spree_id = ?1 ORDER BY position")?;
        let rows = st.query_map([id], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// asset -> bucket (None = skipped). Undecided assets are absent.
    pub fn spree_decisions(&self, id: i64) -> Result<HashMap<AssetId, Option<i64>>> {
        let mut st = self
            .conn
            .prepare_cached("SELECT asset_id, bucket_id FROM spree_decisions WHERE spree_id = ?1")?;
        let rows = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Put `asset` into `bucket` (or skip it with `None`) and move the cursor to
    /// the next undecided photo. Re-deciding replaces the earlier choice.
    /// Returns the new cursor position.
    pub fn spree_decide(&self, spree_id: i64, asset: AssetId, bucket: Option<i64>) -> Result<i64> {
        let now = now_millis();
        let tx = self.conn.unchecked_transaction()?;
        Self::require_active_spree(&tx, spree_id)?;
        if let Some(id) = bucket {
            let valid: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM spree_buckets WHERE id = ?1 AND spree_id = ?2)",
                params![id, spree_id], |row| row.get(0),
            )?;
            if !valid {
                return Err(anyhow!("bucket does not belong to this spree"));
            }
        }
        // Remove from whichever bucket collection held it before.
        for table in ["collection_items", "collection_members"] {
            tx.execute(
                &format!(
                    "DELETE FROM {table} WHERE asset_id = ?2 AND collection_id IN
                       (SELECT collection_id FROM spree_buckets WHERE spree_id = ?1)"
                ),
                params![spree_id, asset],
            )?;
        }
        let seq: i64 = tx.query_row(
            "SELECT coalesce(max(seq), 0) + 1 FROM spree_decisions WHERE spree_id = ?1",
            [spree_id],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT INTO spree_decisions (spree_id, asset_id, bucket_id, decided_at, seq) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(spree_id, asset_id) DO UPDATE SET bucket_id = ?3, decided_at = ?4, seq = ?5",
            params![spree_id, asset, bucket, now, seq],
        )?;
        if let Some(b) = bucket {
            let (h, d) = self.stamp();
            tx.execute(
                "INSERT OR IGNORE INTO collection_items (collection_id, asset_id, added_at, hlc, origin_device)
                 SELECT collection_id, ?2, ?3, ?4, ?5 FROM spree_buckets WHERE id = ?1",
                params![b, asset, now, h, d],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO collection_members (collection_id, asset_id)
                 SELECT b.collection_id, ?2 FROM spree_buckets b JOIN collections c ON c.id = b.collection_id
                 WHERE b.id = ?1 AND c.kind = ?3 AND c.deleted = 0",
                params![b, asset, CollectionKind::Manual.to_i64()],
            )?;
        }
        let pos: i64 = tx.query_row(
            "SELECT position FROM spree_items WHERE spree_id = ?1 AND asset_id = ?2",
            params![spree_id, asset],
            |r| r.get(0),
        )?;
        let next = Self::next_undecided(&tx, spree_id, pos)?;
        tx.execute(
            "UPDATE sprees SET cursor = ?2, updated_at = ?3 WHERE id = ?1",
            params![spree_id, next, now],
        )?;
        tx.commit()?;
        Ok(next)
    }

    /// First undecided position after `pos`, wrapping to the start; if everything
    /// is decided, stays just past `pos` (clamped to the last item).
    fn next_undecided(conn: &Connection, spree_id: i64, pos: i64) -> Result<i64> {
        let q = "SELECT i.position FROM spree_items i
                 WHERE i.spree_id = ?1 AND i.position {op} ?2
                   AND NOT EXISTS (SELECT 1 FROM spree_decisions d WHERE d.spree_id = i.spree_id AND d.asset_id = i.asset_id)
                 ORDER BY i.position LIMIT 1";
        if let Some(p) = conn
            .query_row(&q.replace("{op}", ">"), params![spree_id, pos], |r| r.get(0))
            .optional()?
        {
            return Ok(p);
        }
        if let Some(p) = conn
            .query_row(&q.replace("{op}", ">="), params![spree_id, 0], |r| r.get(0))
            .optional()?
        {
            return Ok(p);
        }
        let total: i64 =
            conn.query_row("SELECT count(*) FROM spree_items WHERE spree_id = ?1", [spree_id], |r| r.get(0))?;
        Ok((pos + 1).min((total - 1).max(0)))
    }

    /// Undo the most recent decision. Returns the asset that was undone, and puts
    /// the cursor back on it.
    pub fn spree_undo(&self, spree_id: i64) -> Result<Option<AssetId>> {
        let tx = self.conn.unchecked_transaction()?;
        Self::require_active_spree(&tx, spree_id)?;
        let last: Option<(AssetId, Option<i64>)> = tx
            .query_row(
                "SELECT asset_id, bucket_id FROM spree_decisions WHERE spree_id = ?1 ORDER BY seq DESC LIMIT 1",
                [spree_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((asset, bucket)) = last else { return Ok(None) };
        tx.execute("DELETE FROM spree_decisions WHERE spree_id = ?1 AND asset_id = ?2", params![spree_id, asset])?;
        if let Some(b) = bucket {
            for table in ["collection_items", "collection_members"] {
                tx.execute(
                    &format!(
                        "DELETE FROM {table} WHERE asset_id = ?2 AND collection_id =
                           (SELECT collection_id FROM spree_buckets WHERE id = ?1)"
                    ),
                    params![b, asset],
                )?;
            }
        }
        tx.execute(
            "UPDATE sprees SET cursor = (SELECT position FROM spree_items WHERE spree_id = ?1 AND asset_id = ?2),
               updated_at = ?3, status = ?4 WHERE id = ?1",
            params![spree_id, asset, now_millis(), SpreeStatus::Active.to_i64()],
        )?;
        tx.commit()?;
        Ok(Some(asset))
    }

    pub fn spree_set_cursor(&self, spree_id: i64, pos: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE sprees SET cursor = ?2, updated_at = ?3 WHERE id = ?1",
            params![spree_id, pos.max(0), now_millis()],
        )?;
        Ok(())
    }

    fn require_active_spree(conn: &Connection, id: i64) -> Result<()> {
        let active: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM sprees WHERE id = ?1 AND status = ?2 AND deleted = 0)",
            params![id, SpreeStatus::Active.to_i64()], |row| row.get(0),
        )?;
        if !active {
            return Err(anyhow!("Reopen this archived spree before sorting"));
        }
        Ok(())
    }

    pub fn complete_spree(&self, spree_id: i64) -> Result<()> {
        let (h, d) = self.stamp();
        let now = now_millis();
        self.conn.execute(
            "UPDATE sprees SET status = ?2, completed_at = ?3, updated_at = ?3, hlc = ?4, origin_device = ?5 WHERE id = ?1",
            params![spree_id, SpreeStatus::Completed.to_i64(), now, h, d],
        )?;
        Ok(())
    }

    pub fn reopen_spree(&self, spree_id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE sprees SET status = ?2, completed_at = NULL, updated_at = ?3 WHERE id = ?1",
            params![spree_id, SpreeStatus::Active.to_i64(), now_millis()],
        )?;
        Ok(())
    }

    pub fn rename_spree(&self, spree_id: i64, name: &str) -> Result<()> {
        let (h, d) = self.stamp();
        self.conn.execute(
            "UPDATE sprees SET name = ?2, hlc = ?3, origin_device = ?4 WHERE id = ?1",
            params![spree_id, name, h, d],
        )?;
        Ok(())
    }

    /// Delete a spree. Bucket collections that were promoted to regular
    /// collections survive; ephemeral ones go with it.
    pub fn delete_spree(&self, spree_id: i64) -> Result<()> {
        let (h, d) = self.stamp();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE collections SET deleted = 1, hlc = ?2, origin_device = ?3 WHERE spree_id = ?1 AND kind = ?4",
            params![spree_id, h, d, CollectionKind::Ephemeral.to_i64()],
        )?;
        for table in ["collection_items", "collection_members"] {
            tx.execute(
                &format!(
                    "DELETE FROM {table} WHERE collection_id IN
                       (SELECT id FROM collections WHERE spree_id = ?1 AND kind = ?2)"
                ),
                params![spree_id, CollectionKind::Ephemeral.to_i64()],
            )?;
        }
        tx.execute(
            "DELETE FROM collection_links WHERE child_id IN
               (SELECT id FROM collections WHERE spree_id = ?1 AND kind = ?2)",
            params![spree_id, CollectionKind::Ephemeral.to_i64()],
        )?;
        tx.execute("UPDATE collections SET spree_id = NULL WHERE spree_id = ?1", [spree_id])?;
        tx.execute("DELETE FROM spree_buckets WHERE spree_id = ?1", [spree_id])?;
        tx.execute("UPDATE sprees SET deleted = 1, hlc = ?2, origin_device = ?3 WHERE id = ?1", params![spree_id, h, d])?;
        tx.commit()?;
        Ok(())
    }
}

/// Parent folder of a '/'-separated relative path ('' for the source root).
pub fn dir_of(rel_path: &str) -> &str {
    rel_path.rsplit_once('/').map(|x| x.0).unwrap_or("")
}

/// v1 → v2, before the v2 schema runs: new columns on existing tables.
fn migrate_v1_columns(tx: &Connection) -> Result<()> {
    tx.execute_batch(
        "ALTER TABLE files ADD COLUMN dir TEXT NOT NULL DEFAULT '';
         UPDATE files SET dir = CASE WHEN instr(rel_path, '/') = 0 THEN ''
                                     ELSE substr(rel_path, 1, length(rel_path) - length(file_name) - 1) END;
         ALTER TABLE collection_items ADD COLUMN excluded INTEGER NOT NULL DEFAULT 0;",
    )?;
    Ok(())
}

/// v1 → v2, after the v2 schema runs: shoots become custom collections and
/// their sections become collections inside them. Then the shoot tables go.
fn migrate_v1_shoots(tx: &Connection) -> Result<()> {
    tx.execute_batch(
        "INSERT INTO collections (uid, name, kind, description, created_at, hlc, origin_device)
           SELECT uid, name, 0, trim(client || ' ' || notes), created_at, hlc, origin_device
           FROM shoots WHERE deleted = 0;
         INSERT OR IGNORE INTO collection_items (collection_id, asset_id, added_at, hlc, origin_device)
           SELECT c.id, sa.asset_id, s.created_at, sa.hlc, sa.origin_device
           FROM shoot_assets sa JOIN shoots s ON s.id = sa.shoot_id JOIN collections c ON c.uid = s.uid
           WHERE s.deleted = 0;
         INSERT INTO collections (uid, name, kind, created_at, hlc, origin_device)
           SELECT se.uid, s.name || ' › ' || se.name, 0, s.created_at, se.hlc, se.origin_device
           FROM sections se JOIN shoots s ON s.id = se.shoot_id WHERE se.deleted = 0 AND s.deleted = 0;
         INSERT OR IGNORE INTO collection_items (collection_id, asset_id, added_at, hlc, origin_device)
           SELECT c.id, sa.asset_id, 0, sa.hlc, sa.origin_device
           FROM shoot_assets sa JOIN sections se ON se.id = sa.section_id JOIN collections c ON c.uid = se.uid
           WHERE se.deleted = 0;
         INSERT INTO collection_links (collection_id, child_id, added_at, hlc, origin_device)
           SELECT pc.id, cc.id, 0, se.hlc, se.origin_device
           FROM sections se JOIN shoots s ON s.id = se.shoot_id
           JOIN collections pc ON pc.uid = s.uid JOIN collections cc ON cc.uid = se.uid
           WHERE se.deleted = 0 AND s.deleted = 0;
         INSERT INTO collection_members (collection_id, asset_id)
           SELECT ci.collection_id, ci.asset_id FROM collection_items ci
           JOIN collections c ON c.id = ci.collection_id
           WHERE c.deleted = 0 AND c.kind != 2 AND ci.excluded = 0;
         DROP TABLE shoot_assets;
         DROP TABLE sections;
         DROP TABLE shoots;",
    )?;
    Ok(())
}
