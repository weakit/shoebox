//! End-to-end: index a folder of generated JPEGs with the real engine.

use shoebox_core::{Catalog, IndexStage, Query};
use shoebox_index::{decode, Command, Config, Event, Indexer, Rgb8, ThumbStore};
use std::time::{Duration, Instant};

fn write_jpeg(path: &std::path::Path, w: usize, h: usize, seed: u8) {
    let mut d = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            d.extend_from_slice(&[(x as u8).wrapping_add(seed), (y as u8).wrapping_mul(2), seed]);
        }
    }
    let jpg = decode::encode_jpeg(&Rgb8::new(w, h, d), 85).unwrap();
    std::fs::write(path, jpg).unwrap();
}

#[test]
fn indexes_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let photos = dir.path().join("card/DCIM/100TEST");
    std::fs::create_dir_all(&photos).unwrap();
    for i in 0..12u8 {
        write_jpeg(&photos.join(format!("IMG_{i:04}.JPG")), 1200, 800, i * 20);
    }
    // A duplicate in another folder and a junk file.
    std::fs::copy(photos.join("IMG_0001.JPG"), dir.path().join("card/copy.jpg")).unwrap();
    std::fs::write(dir.path().join("card/notes.txt"), "hi").unwrap();

    let db = dir.path().join("shoebox.db");
    let th = dir.path().join("thumbs.db");
    let cat = Catalog::open(&db, "dev").unwrap();
    let src = cat.add_source("Card", dir.path().join("card").to_str().unwrap(), true).unwrap();

    let idx = Indexer::start(Config { catalog: db.clone(), thumbs: th.clone(), device_id: "dev".into(), workers: 2 }).unwrap();
    idx.send(Command::ScanAll);
    let start = Instant::now();
    let mut scanned = false;
    loop {
        assert!(start.elapsed() < Duration::from_secs(60), "indexing timed out");
        match idx.events().recv_timeout(Duration::from_secs(5)) {
            Ok(Event::ScanDone { source_id, stats }) => {
                assert_eq!(source_id, src.id);
                assert_eq!(stats.new, 13);
                scanned = true;
            }
            Ok(Event::Stats(s)) if scanned && s.pending_metadata == 0 && s.pending_thumbs == 0 => {
                assert_eq!(s.failed, 0);
                break;
            }
            _ => {}
        }
    }
    drop(idx);

    let grid = cat.query_grid(&Query::new()).unwrap();
    assert_eq!(grid.len(), 12, "duplicate merged into one asset");
    let store = ThumbStore::open(&th).unwrap();
    for g in &grid {
        assert_eq!(g.stage, IndexStage::Analysed);
        assert!(g.thumbhash.as_ref().is_some_and(|t| t.len() > 5));
        assert_eq!((g.width, g.height), (Some(1200), Some(800)));
        let jpg = store.get(g.id, 384).unwrap().expect("grid thumb");
        let d = decode::jpeg_fit(&jpg, 1000).unwrap();
        assert_eq!((d.image.w, d.image.h), (384, 256));
    }
    let dup = grid.iter().find(|g| cat.files_of(g.id).unwrap().len() == 2);
    assert!(dup.is_some(), "copy.jpg merged with IMG_0001");
}
