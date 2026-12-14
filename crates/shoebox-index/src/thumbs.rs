//! `thumbs.db`: local, rebuildable cache of JPEG thumbnails, separate from the
//! synced catalog so it never bloats sync and can be deleted at any time.
//!
//! Sizes:
//! - GRID (384px) is generated for every photo at index time (~25 KB each).
//! - PREVIEW (2048px) is generated lazily the first time a photo is opened in the
//!   viewer, and the oldest previews are evicted past a byte budget, so a weak
//!   laptop's disk does not fill up with 500 KB previews of every photo.

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use shoebox_core::AssetId;
use std::path::Path;

pub const GRID: u32 = 384;
pub const PREVIEW: u32 = 2048;

pub struct ThumbStore {
    conn: Connection,
}

impl ThumbStore {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS thumbs (
                 asset_id   INTEGER NOT NULL,
                 size       INTEGER NOT NULL,
                 w          INTEGER NOT NULL,
                 h          INTEGER NOT NULL,
                 data       BLOB NOT NULL,
                 created_at INTEGER NOT NULL,
                 PRIMARY KEY (asset_id, size)
             );
             CREATE INDEX IF NOT EXISTS thumbs_age ON thumbs(size, created_at);",
        )?;
        Ok(Self { conn })
    }

    pub fn put(&self, asset: AssetId, size: u32, w: u32, h: u32, jpeg: &[u8]) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO thumbs (asset_id, size, w, h, data, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![asset, size, w, h, jpeg, shoebox_core::hlc::now_millis()],
        )?;
        Ok(())
    }

    pub fn get(&self, asset: AssetId, size: u32) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn
            .prepare_cached("SELECT data FROM thumbs WHERE asset_id = ?1 AND size = ?2")?
            .query_row(params![asset, size], |r| r.get(0))
            .optional()?)
    }

    pub fn has(&self, asset: AssetId, size: u32) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached("SELECT 1 FROM thumbs WHERE asset_id = ?1 AND size = ?2")?
            .query_row(params![asset, size], |_| Ok(()))
            .optional()?
            .is_some())
    }

    pub fn remove(&self, asset: AssetId) -> Result<()> {
        self.conn.execute("DELETE FROM thumbs WHERE asset_id = ?1", [asset])?;
        Ok(())
    }

    /// Drop the oldest previews until previews use at most `max_bytes`.
    pub fn evict_previews(&self, max_bytes: u64) -> Result<usize> {
        let total: i64 = self.conn.query_row(
            "SELECT coalesce(sum(length(data)), 0) FROM thumbs WHERE size = ?1",
            [PREVIEW],
            |r| r.get(0),
        )?;
        if (total as u64) <= max_bytes {
            return Ok(0);
        }
        let mut excess = total as u64 - max_bytes;
        let mut st = self
            .conn
            .prepare("SELECT asset_id, length(data) FROM thumbs WHERE size = ?1 ORDER BY created_at, rowid")?;
        let victims: Vec<AssetId> = st
            .query_map([PREVIEW], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?
            .filter_map(|r| r.ok())
            .take_while(|(_, len)| {
                let keep_going = excess > 0;
                excess = excess.saturating_sub(*len as u64);
                keep_going
            })
            .map(|(id, _)| id)
            .collect();
        let tx = self.conn.unchecked_transaction()?;
        for id in &victims {
            tx.execute("DELETE FROM thumbs WHERE asset_id = ?1 AND size = ?2", params![id, PREVIEW])?;
        }
        tx.commit()?;
        Ok(victims.len())
    }

    pub fn bytes_used(&self) -> Result<u64> {
        Ok(self.conn.query_row("SELECT coalesce(sum(length(data)), 0) FROM thumbs", [], |r| r.get::<_, i64>(0))? as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_get_evict() {
        let s = ThumbStore::open_in_memory().unwrap();
        s.put(1, GRID, 10, 10, &[1, 2, 3]).unwrap();
        assert_eq!(s.get(1, GRID).unwrap(), Some(vec![1, 2, 3]));
        assert!(s.get(1, PREVIEW).unwrap().is_none());
        for i in 0..10 {
            s.put(i, PREVIEW, 1, 1, &[0u8; 100]).unwrap();
        }
        assert_eq!(s.evict_previews(450).unwrap(), 6);
        assert!(s.has(1, GRID).unwrap());
        assert!(s.has(9, PREVIEW).unwrap());
    }
}
