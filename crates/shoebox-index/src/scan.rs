//! Walking a source folder. Only `stat` calls here: no file contents are read,
//! so the grid can fill within seconds even for a big card.

use anyhow::Result;
use shoebox_core::{AssetKind, Catalog, DiscoveredFile, UpsertStats};
use std::collections::HashSet;
use std::path::Path;
use std::time::UNIX_EPOCH;

const BATCH: usize = 500;

/// Walk `root`, upserting supported image files into the catalog in batches.
/// `progress(found)` is called after each batch. Returns aggregate stats.
pub fn scan_source(
    cat: &Catalog,
    source_id: &str,
    root: &Path,
    mut progress: impl FnMut(usize),
    cancelled: impl Fn() -> bool,
) -> Result<UpsertStats> {
    let mut total = UpsertStats::default();
    let mut seen: HashSet<String> = HashSet::new();
    let mut batch: Vec<DiscoveredFile> = Vec::with_capacity(BATCH);
    let flush = |batch: &mut Vec<DiscoveredFile>, total: &mut UpsertStats| -> Result<()> {
        if batch.is_empty() {
            return Ok(());
        }
        let s = cat.upsert_discovered(source_id, batch)?;
        total.new += s.new;
        total.changed += s.changed;
        total.unchanged += s.unchanged;
        batch.clear();
        Ok(())
    };

    let walker = walkdir::WalkDir::new(root).follow_links(false).into_iter().filter_entry(|e| {
        // Skip hidden folders, OS junk and our own trash/caches.
        let name = e.file_name().to_string_lossy();
        e.depth() == 0
            || !(name.starts_with('.')
                || name == "$RECYCLE.BIN"
                || name == "System Volume Information"
                || name.eq_ignore_ascii_case("@eaDir"))
    });
    for entry in walker {
        if cancelled() {
            break;
        }
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let Some(kind) = AssetKind::from_ext(ext) else { continue };
        let Ok(md) = entry.metadata() else { continue };
        if md.len() < 1024 {
            continue; // broken / placeholder files
        }
        let rel = match path.strip_prefix(root) {
            Ok(r) => r.to_string_lossy().replace('\\', "/"),
            Err(_) => continue,
        };
        let mtime = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        seen.insert(rel.clone());
        batch.push(DiscoveredFile {
            file_name: entry.file_name().to_string_lossy().into_owned(),
            ext: ext.to_ascii_lowercase(),
            rel_path: rel,
            kind,
            size: md.len(),
            mtime,
        });
        if batch.len() >= BATCH {
            flush(&mut batch, &mut total)?;
            progress(seen.len());
        }
    }
    flush(&mut batch, &mut total)?;
    progress(seen.len());
    if !cancelled() {
        cat.prune_missing(source_id, &seen)?;
        if !cat.collection_links()?.is_empty() {
            cat.rebuild_members()?;
        }
        cat.mark_scanned(source_id)?;
    }
    Ok(total)
}
