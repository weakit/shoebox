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
    let collection = c.create_collection("Keep", CollectionKind::Manual, None).unwrap();
    c.add_to_collection(collection, &[work[1].asset_id]).unwrap();
    let b = c.apply_metadata(work[1].asset_id, &meta("same", 0)).unwrap();
    assert_eq!(a, b);
    assert_eq!(c.stats().unwrap().total, 1);
    assert_eq!(c.files_of(a).unwrap().len(), 2);
    assert_eq!(c.query_ids(&Query::new().with(Filter::Collection(collection))).unwrap(), [a]);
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

/// Files at the given '/'-paths on one source, indexed to the metadata stage.
/// Returns asset ids in path order.
fn seed_paths(c: &Catalog, paths: &[&str]) -> (Source, Vec<AssetId>) {
    let s = c.add_source("Card", "/tmp/card", true).unwrap();
    let files: Vec<_> = paths
        .iter()
        .map(|p| DiscoveredFile {
            rel_path: p.to_string(),
            file_name: p.rsplit('/').next().unwrap().into(),
            ext: "jpg".into(),
            kind: AssetKind::Jpeg,
            size: 1000,
            mtime: 1,
        })
        .collect();
    c.upsert_discovered(&s.id, &files).unwrap();
    let mut ids = vec![];
    for p in paths {
        let id: i64 = c
            .conn()
            .query_row("SELECT asset_id FROM files WHERE rel_path = ?1", [p], |r| r.get(0))
            .unwrap();
        c.apply_metadata(id, &meta(&format!("h-{p}"), ids.len() as i64)).unwrap();
        ids.push(id);
    }
    (s, ids)
}

fn count(c: &Catalog, f: Filter) -> usize {
    c.query_ids(&Query::new().with(f)).unwrap().len()
}

#[test]
fn files_know_their_folder() {
    assert_eq!(dir_of("C/A/x.jpg"), "C/A");
    assert_eq!(dir_of("x.jpg"), "");
    let c = cat();
    let (s, ids) = seed_paths(&c, &["C/A/x.jpg", "top.jpg"]);
    let d = c.asset_detail(ids[0]).unwrap().unwrap();
    assert_eq!(d.files[0].dir, "C/A");
    assert_eq!(c.asset_detail(ids[1]).unwrap().unwrap().files[0].dir, "");
    assert_eq!(c.folder_assets(&FolderRef::root(&s.id)).unwrap().len(), 2);
}

#[test]
fn folder_collections_are_recursive() {
    let c = cat();
    let (s, _) = seed_paths(&c, &["C/A/1.jpg", "C/A/2.jpg", "C/B/3.jpg", "C/4.jpg", "C2/5.jpg", "6.jpg"]);
    let f = |dir: &str, recursive| Filter::Folder { source_id: s.id.clone(), dir: dir.into(), recursive };
    // A photo in C/A belongs to folder A and folder C.
    assert_eq!(count(&c, f("C/A", true)), 2);
    assert_eq!(count(&c, f("C", true)), 4);
    // Explorer view: only what is directly inside.
    assert_eq!(count(&c, f("C", false)), 1);
    assert_eq!(count(&c, f("", false)), 1);
    assert_eq!(count(&c, f("", true)), 6);
    // "C" is not a prefix match for "C2".
    assert_eq!(c.folder_assets(&FolderRef::new(&s.id, "C")).unwrap().len(), 4);
}

#[test]
fn custom_collections_combine_folders_collections_and_photos() {
    let c = cat();
    let (s, ids) = seed_paths(&c, &["C/A/1.jpg", "C/A/2.jpg", "C/B/3.jpg", "C/4.jpg", "D/5.jpg", "D/6.jpg"]);
    let wedding = c.create_collection("Wedding", CollectionKind::Manual, None).unwrap();
    c.link_folder(wedding, &FolderRef::new(&s.id, "C")).unwrap();
    c.rebuild_members().unwrap();
    assert_eq!(count(&c, Filter::Collection(wedding)), 4);

    // Excluding a photo keeps it out even though its folder is included.
    c.remove_from_collection(wedding, &ids[1..2]).unwrap();
    c.rebuild_members().unwrap();
    assert_eq!(count(&c, Filter::Collection(wedding)), 3);
    // Adding it back undoes the exclusion.
    c.add_to_collection(wedding, &ids[1..2]).unwrap();
    c.rebuild_members().unwrap();
    assert_eq!(count(&c, Filter::Collection(wedding)), 4);
    c.remove_from_collection(wedding, &ids[1..2]).unwrap();

    // A collection of collections, plus a single photo.
    let year = c.create_collection("2024", CollectionKind::Manual, None).unwrap();
    c.link_collection(year, wedding).unwrap();
    c.add_to_collection(year, &ids[4..5]).unwrap();
    c.rebuild_members().unwrap();
    assert_eq!(count(&c, Filter::Collection(year)), 4);
    // The child's exclusion applies inside the parent too.
    assert!(!c.query_ids(&Query::new().with(Filter::Collection(year))).unwrap().contains(&ids[1]));

    // No cycles.
    assert!(c.link_collection(wedding, year).is_err());
    assert!(c.link_collection(year, year).is_err());

    // Unsorted = in no collection: the excluded photo and D/6.
    let unsorted = c.query_ids(&Query::new().with(Filter::Unsorted)).unwrap();
    assert_eq!(unsorted.len(), 2);
    assert!(unsorted.contains(&ids[1]) && unsorted.contains(&ids[5]));
    assert_eq!(c.stats().unwrap().unsorted, 2);

    // Links are listed and can be removed.
    let links = c.collection_links().unwrap();
    assert_eq!(links.len(), 2);
    let folder_link = links.iter().find(|l| l.collection_id == wedding).unwrap();
    assert_eq!(folder_link.target, LinkTarget::Folder(FolderRef::new(&s.id, "C")));
    c.unlink(folder_link.id).unwrap();
    c.rebuild_members().unwrap();
    // Without the folder only its own photo rule is left, and that one is an exclusion.
    assert_eq!(count(&c, Filter::Collection(wedding)), 0);
    // Deleting a collection removes it from its parents.
    c.delete_collection(wedding).unwrap();
    c.rebuild_members().unwrap();
    assert_eq!(count(&c, Filter::Collection(year)), 1);
    assert!(c.collection_links().unwrap().is_empty());
}

#[test]
fn folder_tree_counts_unsorted() {
    let c = cat();
    let (s, ids) = seed_paths(&c, &["C/A/1.jpg", "C/A/2.jpg", "C/B/3.jpg", "D/4.jpg"]);
    let col = c.create_collection("Picks", CollectionKind::Manual, None).unwrap();
    c.add_to_collection(col, &ids[0..2]).unwrap();
    let t = c.folder_tree(&s.id).unwrap();
    assert_eq!(t.root().total, 4);
    assert_eq!(t.root().unsorted, 2);
    assert_eq!(t.get("C/A").unwrap().unsorted, 0);
    let visible: Vec<_> = t.children("C", true).iter().map(|n| n.name.clone()).collect();
    assert_eq!(visible, ["B"]);
}

#[test]
fn migrates_v1_shoots_to_collections() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("shoebox.db");
    {
        let conn = rusqlite::Connection::open(&p).unwrap();
        conn.execute_batch(include_str!("schema_v1.sql")).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 1;
             INSERT INTO sources (id, name, device_id, root_path, added_at) VALUES ('s', 'Card', 'dev-a', '/tmp', 0);
             INSERT INTO assets (id, added_at) VALUES (1, 0), (2, 0), (3, 0);
             INSERT INTO files (asset_id, source_id, rel_path, file_name, ext, size, mtime) VALUES
               (1, 's', 'DCIM/100/a.jpg', 'a.jpg', 'jpg', 1, 1),
               (2, 's', 'DCIM/100/b.jpg', 'b.jpg', 'jpg', 1, 1),
               (3, 's', 'c.jpg', 'c.jpg', 'jpg', 1, 1);
             INSERT INTO shoots (id, uid, name, created_at) VALUES (1, 'u-shoot', 'Wedding', 0);
             INSERT INTO sections (id, uid, shoot_id, name) VALUES (1, 'u-sec', 1, 'Ceremony');
             INSERT INTO shoot_assets (shoot_id, asset_id, section_id) VALUES (1, 1, 1), (1, 2, NULL);",
        )
        .unwrap();
    }
    let c = Catalog::open(&p, "dev-a").unwrap();
    let dirs: Vec<String> = c
        .conn()
        .prepare("SELECT dir FROM files ORDER BY asset_id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(dirs, ["DCIM/100", "DCIM/100", ""]);
    let cols = c.collections().unwrap();
    let wedding = cols.iter().find(|x| x.name == "Wedding").unwrap();
    let ceremony = cols.iter().find(|x| x.name == "Wedding › Ceremony").unwrap();
    assert_eq!(wedding.count, 2);
    assert_eq!(ceremony.count, 1);
    assert_eq!(c.collection_links().unwrap()[0].target, LinkTarget::Collection(ceremony.id));
    let has_shoots: i64 = c
        .conn()
        .query_row("SELECT count(*) FROM sqlite_master WHERE name = 'shoots'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(has_shoots, 0);
    drop(c);
    Catalog::open(&p, "dev-a").unwrap(); // opening again is a no-op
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
    assert!(c.collections().unwrap().is_empty());
    c.rebuild_members().unwrap();
    assert!(c.query_ids(&Query::new().with(Filter::Collection(keep_coll))).unwrap().is_empty());
    assert_eq!(c.query_ids(&Query::new().with(Filter::Unsorted)).unwrap(), items);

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
    assert!(c.spree_decide(sp, items[0], Some(keep)).is_err());
    assert!(c.spree_undo(sp).is_err());

    // Promote "Keep", delete spree: Keep survives, Nope goes.
    c.promote_collection(s.buckets[1].collection_id, "Selects").unwrap();
    let saved = c.spree(sp).unwrap().unwrap();
    assert!(saved.buckets[1].saved);
    assert_eq!(saved.buckets[1].name, "Selects");
    c.delete_collection(keep_coll).unwrap();
    assert!(c.collections().unwrap().is_empty());
    assert_eq!(c.spree(sp).unwrap().unwrap().buckets[1].count, 3);
    c.promote_collection(keep_coll, "Selects").unwrap();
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
fn upgrading_from_v2_hides_drafts_without_losing_decisions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shoebox.db");
    let (spree, bucket, asset) = {
        let c = Catalog::open(&path, "dev-a").unwrap();
        let (_, ids) = seed(&c, 2);
        let sp = c.create_spree("Earlier spree", &Query::new(), &NewBucket::swipe_pair()).unwrap();
        let b = c.spree(sp).unwrap().unwrap().buckets[0].clone();
        c.spree_decide(sp, ids[0], Some(b.id)).unwrap();
        c.conn().execute(
            "INSERT INTO collection_members (collection_id, asset_id) VALUES (?1, ?2)",
            rusqlite::params![b.collection_id, ids[0]],
        ).unwrap();
        c.conn().execute_batch("PRAGMA user_version = 2").unwrap();
        (sp, b, ids[0])
    };
    let c = Catalog::open(&path, "dev-a").unwrap();
    let query = Query::new().with(Filter::Collection(bucket.collection_id));
    assert!(c.query_ids(&query).unwrap().is_empty());
    assert_eq!(c.spree(spree).unwrap().unwrap().buckets[0].count, 1);
    c.promote_collection(bucket.collection_id, "Saved group").unwrap();
    assert_eq!(c.query_ids(&query).unwrap(), [asset]);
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
