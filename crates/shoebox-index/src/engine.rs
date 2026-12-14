//! The background indexer. One coordinator thread owns the write connection
//! and hands small batches of work to N low-priority worker threads. The UI
//! never waits on it: it sends [`Command`]s and polls [`Event`]s.
//!
//! Scheduling, per batch:
//! 1. Photos on screen (the priority list) get *full* processing first.
//! 2. Then every undiscovered photo gets the cheap *metadata* pass (reads ~0.5 MB
//!    per file), so dates, cameras and sorting work for the whole card quickly.
//! 3. Then everything else gets thumbnails + analysis (reads the whole file).

use crate::{analyze, decode, image_buf::Rgb8, meta, scan, thumbs};
use anyhow::Result;
use crossbeam_channel::{bounded, unbounded, Receiver, RecvTimeoutError, Sender};
use shoebox_core::{
    Analysis, AssetId, AssetKind, Catalog, ExtractedMeta, IndexStage, LibraryStats, UpsertStats, Work,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Config {
    pub catalog: PathBuf,
    pub thumbs: PathBuf,
    pub device_id: String,
    pub workers: usize,
}

impl Config {
    /// Leave a core for the UI, and cap at 4 so a laptop stays cool and quiet.
    pub fn default_workers() -> usize {
        if let Some(n) = std::env::var("SHOEBOX_WORKERS").ok().and_then(|v| v.parse().ok()) {
            return std::cmp::max(1, n);
        }
        num_cpus::get().saturating_sub(1).clamp(1, 4)
    }
}

#[derive(Debug)]
pub enum Command {
    ScanAll,
    Scan(String),
    /// Assets currently visible; processed before anything else.
    Priority(Vec<AssetId>),
    SetPaused(bool),
    RetryFailed,
    Shutdown,
}

#[derive(Debug, Clone)]
pub enum Event {
    Scanning { source_id: String, found: usize },
    ScanDone { source_id: String, stats: UpsertStats },
    /// These assets changed (metadata, thumbnail or merge).
    Indexed(Vec<AssetId>),
    Stats(LibraryStats),
    /// Source ids whose roots are reachable on this device right now.
    Online(Vec<String>),
    Error(String),
}

pub struct Indexer {
    tx: Sender<Command>,
    rx: Receiver<Event>,
    thread: Option<JoinHandle<()>>,
}

impl Indexer {
    pub fn start(cfg: Config) -> Result<Self> {
        // Open once here so configuration errors surface to the caller.
        let cat = Catalog::open(&cfg.catalog, &cfg.device_id)?;
        let store = thumbs::ThumbStore::open(&cfg.thumbs)?;
        let (tx, cmd_rx) = unbounded();
        let (ev_tx, rx) = unbounded();
        let thread = std::thread::Builder::new()
            .name("shoebox-indexer".into())
            .spawn(move || Coordinator::new(cfg, cat, store, cmd_rx, ev_tx).run())?;
        Ok(Self { tx, rx, thread: Some(thread) })
    }

    pub fn send(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
    }

    pub fn events(&self) -> &Receiver<Event> {
        &self.rx
    }
}

impl Drop for Indexer {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Sources of this device whose root folder currently exists.
pub fn online_sources(cat: &Catalog) -> Vec<(String, PathBuf)> {
    cat.sources()
        .unwrap_or_default()
        .into_iter()
        .filter(|s| s.device_id == cat.device_id())
        .map(|s| (s.id, PathBuf::from(s.root_path)))
        .filter(|(_, p)| p.is_dir())
        .collect()
}

enum Job {
    Meta(Work),
    Full(Work, IndexStage),
}

enum JobResult {
    Meta { id: AssetId, meta: ExtractedMeta },
    Full { id: AssetId, meta: Option<ExtractedMeta>, jpeg: Vec<u8>, w: u32, h: u32, analysis: Analysis },
    Failed { id: AssetId, error: String },
}

struct Coordinator {
    cfg: Config,
    cat: Catalog,
    store: thumbs::ThumbStore,
    cmd_rx: Receiver<Command>,
    ev_tx: Sender<Event>,
    job_tx: Option<Sender<Job>>,
    res_rx: Receiver<JobResult>,
    workers: Vec<JoinHandle<()>>,
    priority: Vec<AssetId>,
    paused: bool,
    online: Vec<(String, PathBuf)>,
    online_checked: Instant,
    scans: Vec<(String, Arc<AtomicBool>, JoinHandle<()>)>,
    shutdown: bool,
    last_stats: Instant,
}

impl Coordinator {
    fn new(cfg: Config, cat: Catalog, store: thumbs::ThumbStore, cmd_rx: Receiver<Command>, ev_tx: Sender<Event>) -> Self {
        let n = cfg.workers.max(1);
        let (job_tx, job_rx) = bounded::<Job>(n * 4);
        let (res_tx, res_rx) = unbounded();
        let workers = (0..n)
            .map(|i| {
                let job_rx = job_rx.clone();
                let res_tx = res_tx.clone();
                std::thread::Builder::new()
                    .name(format!("shoebox-worker-{i}"))
                    .spawn(move || {
                        // Background work must never make the UI stutter.
                        let _ = thread_priority::set_current_thread_priority(thread_priority::ThreadPriority::Min);
                        while let Ok(job) = job_rx.recv() {
                            let _ = res_tx.send(process(job));
                        }
                    })
                    .expect("spawn worker")
            })
            .collect();
        Self {
            cfg,
            cat,
            store,
            cmd_rx,
            ev_tx,
            job_tx: Some(job_tx),
            res_rx,
            workers,
            priority: vec![],
            paused: false,
            online: vec![],
            online_checked: Instant::now() - Duration::from_secs(60),
            scans: vec![],
            shutdown: false,
            last_stats: Instant::now() - Duration::from_secs(60),
        }
    }

    fn emit(&self, e: Event) {
        let _ = self.ev_tx.send(e);
    }

    fn run(mut self) {
        self.refresh_online(true);
        while !self.shutdown {
            self.drain_commands(Duration::ZERO);
            if self.shutdown {
                break;
            }
            self.refresh_online(false);
            self.reap_scans();
            let did_work = if self.paused { false } else { self.run_batch() };
            if self.last_stats.elapsed() > Duration::from_millis(700) {
                self.send_stats();
            }
            if !did_work {
                self.send_stats();
                self.drain_commands(Duration::from_millis(800));
            }
        }
        for (_, cancel, _) in &self.scans {
            cancel.store(true, Ordering::Relaxed);
        }
        for (_, _, h) in self.scans.drain(..) {
            let _ = h.join();
        }
        self.job_tx.take(); // closes the channel; workers exit
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }

    fn send_stats(&mut self) {
        if let Ok(s) = self.cat.stats() {
            self.emit(Event::Stats(s));
        }
        self.last_stats = Instant::now();
    }

    fn drain_commands(&mut self, wait: Duration) {
        let first = if wait.is_zero() {
            self.cmd_rx.try_recv().ok()
        } else {
            match self.cmd_rx.recv_timeout(wait) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => {
                    self.shutdown = true;
                    None
                }
            }
        };
        let mut next = first;
        while let Some(cmd) = next {
            self.handle(cmd);
            next = self.cmd_rx.try_recv().ok();
        }
    }

    fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::ScanAll => {
                self.refresh_online(true);
                for (id, _) in self.online.clone() {
                    self.start_scan(id);
                }
            }
            Command::Scan(id) => {
                self.refresh_online(true);
                self.start_scan(id);
            }
            Command::Priority(ids) => self.priority = ids,
            Command::SetPaused(p) => self.paused = p,
            Command::RetryFailed => {
                let _ = self.cat.retry_failed();
            }
            Command::Shutdown => self.shutdown = true,
        }
    }

    fn refresh_online(&mut self, force: bool) {
        if !force && self.online_checked.elapsed() < Duration::from_secs(3) {
            return;
        }
        self.online_checked = Instant::now();
        let now = online_sources(&self.cat);
        if now != self.online || force {
            self.online = now;
            self.emit(Event::Online(self.online.iter().map(|(id, _)| id.clone()).collect()));
        }
    }

    fn start_scan(&mut self, source_id: String) {
        if self.scans.iter().any(|(id, _, _)| *id == source_id) {
            return;
        }
        let Some(root) = self.online.iter().find(|(id, _)| *id == source_id).map(|(_, p)| p.clone()) else {
            self.emit(Event::Error(format!("source {source_id} is not connected")));
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        let cfg = self.cfg.clone();
        let ev = self.ev_tx.clone();
        let sid = source_id.clone();
        let handle = std::thread::Builder::new()
            .name("shoebox-scan".into())
            .spawn(move || {
                let _ = thread_priority::set_current_thread_priority(thread_priority::ThreadPriority::Min);
                let result = Catalog::open(&cfg.catalog, &cfg.device_id).and_then(|cat| {
                    scan::scan_source(
                        &cat,
                        &sid,
                        &root,
                        |found| {
                            let _ = ev.send(Event::Scanning { source_id: sid.clone(), found });
                        },
                        || c2.load(Ordering::Relaxed),
                    )
                });
                match result {
                    Ok(stats) => {
                        let _ = ev.send(Event::ScanDone { source_id: sid, stats });
                    }
                    Err(e) => {
                        let _ = ev.send(Event::Error(format!("scan failed: {e:#}")));
                    }
                }
            })
            .expect("spawn scan");
        self.scans.push((source_id, cancel, handle));
    }

    fn reap_scans(&mut self) {
        let mut i = 0;
        while i < self.scans.len() {
            if self.scans[i].2.is_finished() {
                let (_, _, h) = self.scans.remove(i);
                let _ = h.join();
            } else {
                i += 1;
            }
        }
    }

    /// Plan, dispatch and commit one batch. Returns false when there was nothing to do.
    fn run_batch(&mut self) -> bool {
        let n = self.cfg.workers.max(1) * 3;
        let prio: HashSet<AssetId> = self.priority.iter().copied().collect();
        let mut jobs: Vec<Job> = Vec::with_capacity(n);
        let mut planned: HashSet<AssetId> = HashSet::new();
        let pending = |stage, limit| self.cat.pending(stage, &self.online, &self.priority, limit).unwrap_or_default();

        // 1. Visible photos: full processing, whatever stage they are at.
        if !prio.is_empty() {
            for stage in [IndexStage::Discovered, IndexStage::Metadata] {
                for w in pending(stage, n) {
                    if prio.contains(&w.asset_id) && jobs.len() < n && planned.insert(w.asset_id) {
                        jobs.push(Job::Full(w, stage));
                    }
                }
            }
        }
        // 2. Metadata for everything (cheap), larger batches since it is I/O light.
        if jobs.len() < n {
            for w in pending(IndexStage::Discovered, n * 4) {
                if planned.insert(w.asset_id) {
                    jobs.push(Job::Meta(w));
                }
            }
        }
        // 3. Thumbnails + analysis.
        if jobs.is_empty() {
            for w in pending(IndexStage::Metadata, n) {
                if planned.insert(w.asset_id) {
                    jobs.push(Job::Full(w, IndexStage::Metadata));
                }
            }
        }
        if jobs.is_empty() {
            return false;
        }

        let count = jobs.len();
        let tx = self.job_tx.as_ref().expect("workers alive");
        for j in jobs {
            let _ = tx.send(j);
        }
        let mut changed = Vec::with_capacity(count);
        for _ in 0..count {
            let Ok(r) = self.res_rx.recv() else { break };
            match self.commit(r) {
                Ok(Some(id)) => changed.push(id),
                Ok(None) => {}
                Err(e) => self.emit(Event::Error(format!("index write failed: {e:#}"))),
            }
        }
        if !changed.is_empty() {
            self.emit(Event::Indexed(changed));
        }
        true
    }

    fn commit(&self, r: JobResult) -> Result<Option<AssetId>> {
        match r {
            JobResult::Meta { id, meta } => Ok(Some(self.cat.apply_metadata(id, &meta)?)),
            JobResult::Full { id, meta, jpeg, w, h, analysis } => {
                let id2 = match meta {
                    Some(m) => self.cat.apply_metadata(id, &m)?,
                    None => id,
                };
                if id2 != id && self.store.has(id2, thumbs::GRID)? {
                    return Ok(Some(id2)); // merged into an asset that is already done
                }
                self.store.put(id2, thumbs::GRID, w, h, &jpeg)?;
                self.cat.apply_analysis(id2, &analysis)?;
                Ok(Some(id2))
            }
            JobResult::Failed { id, error } => {
                log::warn!("asset {id} failed: {error}");
                self.cat.mark_failed(id)?;
                Ok(Some(id))
            }
        }
    }
}

fn process(job: Job) -> JobResult {
    match job {
        Job::Meta(w) => {
            let id = w.asset_id;
            match meta::read_head(&w.path).and_then(|h| meta::extract(&w.path, &w.rel_path, w.kind, &h)) {
                Ok(meta) => JobResult::Meta { id, meta },
                Err(e) => JobResult::Failed { id, error: format!("{e:#}") },
            }
        }
        Job::Full(w, stage) => {
            let id = w.asset_id;
            match full(&w, stage) {
                Ok(r) => r,
                Err(e) => JobResult::Failed { id, error: format!("{e:#}") },
            }
        }
    }
}

fn full(w: &Work, stage: IndexStage) -> Result<JobResult> {
    let bytes = std::fs::read(&w.path)?;
    let meta = if stage == IndexStage::Discovered {
        let size = bytes.len();
        let head = meta::Head {
            bytes: bytes[..size.min(512 * 1024)].to_vec(),
            tail: if size > 512 * 1024 { bytes[size - 16 * 1024..].to_vec() } else { vec![] },
            size: size as u64,
        };
        Some(meta::extract(&w.path, &w.rel_path, w.kind, &head)?)
    } else {
        None
    };
    let orientation = meta.as_ref().map_or(w.orientation, |m| m.orientation);
    let thumb = grid_thumb(&w.path, w.kind, orientation, Some(&bytes))?;
    let mut analysis = analyze::analyse(&thumb.image);
    analysis.width = Some(thumb.source_w);
    analysis.height = Some(thumb.source_h);
    let jpeg = decode::encode_jpeg(&thumb.image, 80)?;
    Ok(JobResult::Full { id: w.asset_id, meta, jpeg, w: thumb.image.w as u32, h: thumb.image.h as u32, analysis })
}

pub struct Oriented {
    pub image: Rgb8,
    /// Source dimensions after orientation.
    pub source_w: u32,
    pub source_h: u32,
}

/// Decode + orient an image to fit `max`.
pub fn decode_oriented(
    path: &std::path::Path,
    kind: AssetKind,
    orientation: u8,
    max: usize,
    bytes: Option<&[u8]>,
) -> Result<Oriented> {
    let d = decode::decode_fit(path, kind, max, bytes)?;
    let swap = matches!(orientation, 5..=8);
    let (sw, sh) = if swap { (d.source_h, d.source_w) } else { (d.source_w, d.source_h) };
    Ok(Oriented { image: d.image.orient(orientation), source_w: sw, source_h: sh })
}

fn grid_thumb(path: &std::path::Path, kind: AssetKind, orientation: u8, bytes: Option<&[u8]>) -> Result<Oriented> {
    decode_oriented(path, kind, orientation, thumbs::GRID as usize, bytes)
}
