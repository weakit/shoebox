use crate::catalog::cluster_by_time;
use crate::*;

fn cat() -> Catalog {
    let c = Catalog::open_in_memory("dev-a").unwrap();
    c.register_device("Test", "test").unwrap();
    c
}

fn file(name: &str, kind: AssetKind) -> DiscoveredFile {
    DiscoveredFile {
        rel_path: format!("DCIM/{name}"),
        file_name: name.into(),
        ext: name.rsplit('.').next().unwrap().into(),
        kind,
        size: 1000,
        mtime: 1,
    }
}

fn meta(hash: &str, taken: i64) -> ExtractedMeta {
    ExtractedMeta {
        content_hash: hash.into(),
        taken_at: Some(taken),
        camera_model: Some("X100V".into()),
        orientation: 1,
        ..Default::default()
    }
}

/// Seed `n` JPEGs with metadata; returns their ids in capture order.
fn seed(c: &Catalog, n: usize) -> (Source, Vec<AssetId>) {
    let s = c.add_source("Card", "/tmp/card", true).unwrap();
    let files: Vec<_> = (0..n).map(|i| file(&format!("IMG_{i:04}.JPG"), AssetKind::Jpeg)).collect();
    c.upsert_discovered(&s.id, &files).unwrap();
    let online = vec![(s.id.clone(), std::path::PathBuf::from("/tmp/card"))];
    let work = c.pending(IndexStage::Discovered, &online, &[], 10_000).unwrap();
    let mut ids = vec![];
    for w in work {
        let i: i64 = w.rel_path[9..13].parse().unwrap();
        let id = c.apply_metadata(w.asset_id, &meta(&format!("h{i}"), i * 1000)).unwrap();
        ids.push((i, id));
    }
    ids.sort();
    (s, ids.into_iter().map(|x| x.1).collect())
}

#[test]
fn schema_migrates_twice() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("shoebox.db");
    Catalog::open(&p, "d").unwrap();
    Catalog::open(&p, "d").unwrap();
}

#[test]
fn upsert_is_idempotent_and_detects_changes() {
    let c = cat();
    let s = c.add_source("Card", "/tmp/card", true).unwrap();
    let f = vec![file("A.JPG", AssetKind::Jpeg), file("B.CR3", AssetKind::Raw)];
    assert_eq!(c.upsert_discovered(&s.id, &f).unwrap().new, 2);
    assert_eq!(c.upsert_discovered(&s.id, &f).unwrap().unchanged, 2);
    let mut f2 = f.clone();
    f2[0].size = 2000;
    assert_eq!(c.upsert_discovered(&s.id, &f2).unwrap().changed, 1);
    assert_eq!(c.stats().unwrap().total, 2);
}

#[test]
fn duplicate_content_merges_into_one_asset() {
    let c = cat();
    let s1 = c.add_source("Card", "/card", true).unwrap();
    let s2 = c.add_source("Backup", "/backup", false).unwrap();
    c.upsert_discovered(&s1.id, &[file("A.JPG", AssetKind::Jpeg)]).unwrap();
    c.upsert_discovered(&s2.id, &[file("A.JPG", AssetKind::Jpeg)]).unwrap();
    let online = vec![(s1.id.clone(), "/card".into()), (s2.id.clone(), "/backup".into())];
    let work = c.pending(IndexStage::Discovered, &online, &[], 10).unwrap();
    assert_eq!(work.len(), 2);
    let a = c.apply_metadata(work[0].asset_id, &meta("same", 0)).unwrap();
    let b = c.apply_metadata(work[1].asset_id, &meta("same", 0)).unwrap();
    assert_eq!(a, b);
    assert_eq!(c.stats().unwrap().total, 1);
    assert_eq!(c.files_of(a).unwrap().len(), 2);
}

#[test]
fn removed_source_hides_its_photos() {
    let c = cat();
    let (s, ids) = seed(&c, 3);
    assert_eq!(c.query_ids(&Query::new()).unwrap().len(), 3);
    c.remove_source(&s.id).unwrap();
    assert!(c.query_ids(&Query::new()).unwrap().is_empty());
    let _ = ids;
}

#[test]
fn pending_respects_priority_and_online() {
    let c = cat();
    let s = c.add_source("Card", "/card", true).unwrap();
    let files: Vec<_> = (0..5).map(|i| file(&format!("{i}.JPG"), AssetKind::Jpeg)).collect();
    c.upsert_discovered(&s.id, &files).unwrap();
    let all = c.pending(IndexStage::Discovered, &[(s.id.clone(), "/card".into())], &[], 10).unwrap();
    let want = all.last().unwrap().asset_id;
    let first = c.pending(IndexStage::Discovered, &[(s.id.clone(), "/card".into())], &[want], 1).unwrap();
    assert_eq!(first[0].asset_id, want);
    assert!(c.pending(IndexStage::Discovered, &[], &[], 10).unwrap().is_empty());
}

#[test]
fn query_filters_and_sorts() {
    let c = cat();
    let (_s, ids) = seed(&c, 10);
    c.set_rating(&ids[0..3], 4).unwrap();
    c.set_flag(&ids[5..6], Flag::Pick).unwrap();
    assert_eq!(c.query_ids(&Query::new().with(Filter::MinRating(4))).unwrap().len(), 3);
    assert_eq!(c.query_ids(&Query::new().with(Filter::Flag(Flag::Pick))).unwrap(), vec![ids[5]]);
    let range = Filter::DateRange { from: Some(2000), to: Some(4000) };
    assert_eq!(c.query_ids(&Query::new().with(range)).unwrap(), ids[2..5].to_vec());
    let mut q = Query::new();
    q.descending = true;
    assert_eq!(c.query_ids(&q).unwrap()[0], ids[9]);
    assert_eq!(c.query_ids(&Query::new().with(Filter::Text("IMG_0007".into()))).unwrap(), vec![ids[7]]);
    assert_eq!(c.query_ids(&Query::new().with(Filter::Camera("X100V".into()))).unwrap().len(), 10);
}

#[test]
fn query_json_roundtrip() {
    let q = Query::new().with(Filter::Iso { min: Some(100), max: None }).with(Filter::Text("dog".into()));
    assert_eq!(Query::from_json(&q.to_json()).unwrap(), q);
}

#[test]
fn raw_jpeg_pairs_collapse() {
    let c = cat();
    let s = c.add_source("Card", "/card", true).unwrap();
    c.upsert_discovered(&s.id, &[file("A.JPG", AssetKind::Jpeg), file("A.CR3", AssetKind::Raw)]).unwrap();
    let online = vec![(s.id.clone(), "/card".into())];
    for w in c.pending(IndexStage::Discovered, &online, &[], 10).unwrap() {
        let mut m = meta(&format!("h{}", w.asset_id), 0);
        m.pair_key = Some("DCIM/A@0".into());
        c.apply_metadata(w.asset_id, &m).unwrap();
    }
    let grid = c.query_grid(&Query::new()).unwrap();
    assert_eq!(grid.len(), 1);
    assert_eq!(grid[0].kind, AssetKind::Raw);
    assert!(grid[0].paired);
    let mut q = Query::new();
    q.collapse_pairs = false;
    assert_eq!(c.query_grid(&q).unwrap().len(), 2);
    // Display prefers the JPEG sibling.
    let (path, kind) = c.display_path(grid[0].id, &[s.id.clone()]).unwrap().unwrap();
    assert_eq!(kind, AssetKind::Jpeg);
    assert!(path.ends_with("DCIM/A.JPG"));
}

#[test]
fn thumbhash_and_analysis_stored() {
    let c = cat();
    let (_s, ids) = seed(&c, 1);
    let a = Analysis {
        thumbhash: vec![1, 2, 3, 4],
        palette: vec!["#ff0000".into()],
        hue: Some(0.0),
        phash: u64::MAX,
        sharpness: 12.5,
        width: Some(10),
        height: Some(20),
    };
    c.apply_analysis(ids[0], &a).unwrap();
    let g = &c.grid_items(&ids).unwrap()[0];
    assert_eq!(g.thumbhash.as_deref(), Some(&[1u8, 2, 3, 4][..]));
    assert_eq!(g.stage, IndexStage::Analysed);
    let d = c.asset_detail(ids[0]).unwrap().unwrap();
    assert_eq!(d.palette, vec!["#ff0000".to_string()]);
    assert_eq!(d.width, Some(10));
    assert_eq!(c.query_ids(&Query::new().with(Filter::Hue { hue: 350.0, tolerance: 15.0 })).unwrap().len(), 1);
}

#[test]
fn shoots_sections_and_suggestions() {
    let c = cat();
    let (_s, ids) = seed(&c, 6);
    // Two bursts: 0..3 at 0-2s, then move 3..6 far away in time.
    for (i, id) in ids.iter().enumerate().skip(3) {
        c.conn().execute("UPDATE assets SET taken_at = ?2 WHERE id = ?1", rusqlite::params![id, 10_000_000 + i as i64]).unwrap();
    }
    let sug = c.suggest_shoots(3_600_000, 2).unwrap();
    assert_eq!(sug.len(), 2);
    let shoot = c.create_shoot_from("Wedding", &sug[1].asset_ids).unwrap();
    let sec = c.create_section(shoot, "Ceremony").unwrap();
    c.set_section(sec, &ids[0..2]).unwrap();
    let shoots = c.shoots().unwrap();
    assert_eq!(shoots[0].count, 3);
    assert_eq!(shoots[0].sections[0].count, 2);
    assert_eq!(c.query_ids(&Query::new().with(Filter::Section(sec))).unwrap().len(), 2);
    assert_eq!(c.query_ids(&Query::new().with(Filter::Unsorted)).unwrap().len(), 3);
    assert_eq!(c.suggest_shoots(3_600_000, 2).unwrap().len(), 1);
    assert_eq!(c.query_ids(&Query::new().with(Filter::Text("wedd".into()))).unwrap().len(), 3);
}

#[test]
fn things_tagging() {
    let c = cat();
    let (_s, ids) = seed(&c, 3);
    let dog = c.create_thing("Biscuit", ThingKind::Animal).unwrap();
    assert_eq!(c.create_thing("biscuit", ThingKind::Animal).unwrap(), dog);
    c.tag(&ids[..2], dog).unwrap();
    assert_eq!(c.things().unwrap()[0].count, 2);
    assert_eq!(c.query_ids(&Query::new().with(Filter::Thing(dog))).unwrap().len(), 2);
    assert_eq!(c.query_ids(&Query::new().with(Filter::Text("bisc".into()))).unwrap().len(), 2);
    c.untag(&ids[..1], dog).unwrap();
    assert_eq!(c.things_of(ids[1]).unwrap()[0].name, "Biscuit");
}

#[test]
fn spree_lifecycle() {
    let c = cat();
    let (_s, ids) = seed(&c, 5);
    let sp = c.create_spree("Cull", &Query::new(), &NewBucket::swipe_pair()).unwrap();
    let s = c.spree(sp).unwrap().unwrap();
    assert_eq!((s.total, s.decided, s.cursor), (5, 0, 0));
    let (nope, keep) = (s.buckets[0].id, s.buckets[1].id);
    let items = c.spree_items(sp).unwrap();
    assert_eq!(items, ids);

    assert_eq!(c.spree_decide(sp, items[0], Some(keep)).unwrap(), 1);
    assert_eq!(c.spree_decide(sp, items[1], Some(nope)).unwrap(), 2);
    assert_eq!(c.spree_decide(sp, items[2], None).unwrap(), 3); // skip
    let s = c.spree(sp).unwrap().unwrap();
    assert_eq!(s.decided, 3);
    assert_eq!(s.buckets[1].count, 1);
    let keep_coll = s.buckets[1].collection_id;
    assert_eq!(c.query_ids(&Query::new().with(Filter::Collection(keep_coll))).unwrap(), vec![items[0]]);

    // Undo puts the cursor back and empties the bucket.
    assert_eq!(c.spree_undo(sp).unwrap(), Some(items[2]));
    assert_eq!(c.spree(sp).unwrap().unwrap().cursor, 2);
    // Change of mind: re-decide item 0 into nope.
    c.spree_decide(sp, items[0], Some(nope)).unwrap();
    assert!(c.query_ids(&Query::new().with(Filter::Collection(keep_coll))).unwrap().is_empty());

    // Resume from a fresh connection state: cursor persisted.
    let cur = c.spree(sp).unwrap().unwrap().cursor;
    assert_eq!(cur, 2);
    for &a in &items[2..] {
        c.spree_decide(sp, a, Some(keep)).unwrap();
    }
    c.complete_spree(sp).unwrap();
    let s = c.spree(sp).unwrap().unwrap();
    assert_eq!(s.status, SpreeStatus::Completed);
    assert_eq!(s.decided, 5);

    // Promote "Keep", delete spree: Keep survives, Nope goes.
    c.promote_collection(s.buckets[1].collection_id, "Selects").unwrap();
    c.delete_spree(sp).unwrap();
    let cols = c.collections().unwrap();
    assert_eq!(cols.len(), 1);
    assert_eq!(cols[0].name, "Selects");
    assert_eq!(cols[0].kind, CollectionKind::Manual);
    assert_eq!(cols[0].count, 3);
}

#[test]
fn spree_decide_wraps_to_earlier_undecided() {
    let c = cat();
    let (_s, _ids) = seed(&c, 3);
    let sp = c.create_spree("x", &Query::new(), &NewBucket::swipe_pair()).unwrap();
    let items = c.spree_items(sp).unwrap();
    let b = c.spree(sp).unwrap().unwrap().buckets[0].id;
    c.spree_decide(sp, items[1], Some(b)).unwrap();
    assert_eq!(c.spree_decide(sp, items[2], Some(b)).unwrap(), 0);
}

#[test]
fn collections_and_drive_link() {
    let c = cat();
    let (_s, ids) = seed(&c, 4);
    let col = c.create_collection("Client picks", CollectionKind::Manual, None).unwrap();
    c.add_to_collection(col, &ids[..3]).unwrap();
    c.add_to_collection(col, &ids[..3]).unwrap();
    c.remove_from_collection(col, &ids[..1]).unwrap();
    c.set_drive_link(col, "folder123", "https://drive.google.com/drive/folders/folder123").unwrap();
    let all = c.collections().unwrap();
    assert_eq!(all[0].count, 2);
    assert!(all[0].drive_link.as_deref().unwrap().contains("folder123"));
    let smart = c
        .create_collection("4 stars", CollectionKind::Smart, Some(&Query::new().with(Filter::MinRating(4))))
        .unwrap();
    assert_eq!(c.collection_query(smart).unwrap().unwrap().filters, vec![Filter::MinRating(4)]);
}

#[test]
fn forget_assets_hides_them() {
    let c = cat();
    let (_s, ids) = seed(&c, 3);
    c.forget_assets(&ids[..1]).unwrap();
    assert_eq!(c.query_ids(&Query::new()).unwrap().len(), 2);
    assert_eq!(c.stats().unwrap().total, 2);
}

#[test]
fn cluster_splits_on_gaps() {
    let rows: Vec<(i64, i64, String)> =
        vec![(1, 0, "A".into()), (2, 10, "A".into()), (3, 1000, "B".into()), (4, 1005, "B".into()), (5, 5000, "".into())];
    let s = cluster_by_time(&rows, 100, 2);
    assert_eq!(s.len(), 2);
    assert_eq!(s[0].asset_ids, vec![3, 4]);
    assert_eq!(s[1].asset_ids, vec![1, 2]);
}
