// Hide the console window for release builds on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod desktop;
#[cfg(feature = "snapshots")]
mod demo;
mod images;
mod paths;
mod theme;
mod ui_main;
mod ui_panels;

use gpui::{prelude::*, *};
use std::path::PathBuf;
use std::time::{Duration, Instant};

actions!(shoebox, [Quit]);

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let args: Vec<String> = std::env::args().collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();

    if let Some(dir) = flag("--bench-index") {
        if let Err(e) = bench_index(PathBuf::from(dir), flag("--workers").and_then(|w| w.parse().ok())) {
            eprintln!("bench failed: {e:#}");
            std::process::exit(1);
        }
        return;
    }

    let paths = match paths::Paths::resolve(flag("--data-dir").map(PathBuf::from)) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Shoebox could not set up its data folder: {e:#}");
            std::process::exit(1);
        }
    };

    // Dev / scripting convenience: register a folder before the window opens.
    if let Some(folder) = flag("--add-source") {
        let r = std::fs::canonicalize(&folder).map_err(anyhow::Error::from).and_then(|root| {
            let cat = shoebox_core::Catalog::open(&paths.catalog, &paths.device_id)?;
            let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| folder.clone());
            cat.add_source(&name, &root.to_string_lossy(), false)
        });
        if let Err(e) = r {
            eprintln!("could not add {folder}: {e:#}");
        }
    }

    gpui_platform::application().run(move |cx: &mut App| {
        theme::load_fonts(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None), KeyBinding::new("ctrl-q", Quit, None)]);
        cx.set_menus(vec![Menu::new("Shoebox").items([MenuItem::action("Quit Shoebox", Quit)])]);
        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Shoebox".into()),
                    appears_transparent: cfg!(any(target_os = "macos", windows)),
                    traffic_light_position: if cfg!(target_os = "macos") {
                        Some(point(px(14.), px(12.)))
                    } else {
                        None
                    },
                }),
                app_owns_titlebar_drag: cfg!(target_os = "macos"),
                window_min_size: Some(size(px(900.), px(600.))),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| match app::ShoeboxApp::new(paths, window, cx) {
                    Ok(a) => a,
                    Err(e) => {
                        eprintln!("Shoebox failed to start: {e:#}");
                        std::process::exit(1);
                    }
                })
            },
        )
        .detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}

/// `shoebox --bench-index <folder> [--workers N]`
/// Indexes a folder into a throwaway catalog and reports throughput per phase.
fn bench_index(dir: PathBuf, workers: Option<usize>) -> anyhow::Result<()> {
    use shoebox_core::Catalog;
    use shoebox_index::{Command, Config, Event, Indexer};
    let tmp = std::env::temp_dir().join(format!("shoebox-bench-{}", std::process::id()));
    std::fs::create_dir_all(&tmp)?;
    let cfg = Config {
        catalog: tmp.join("shoebox.db"),
        thumbs: tmp.join("thumbs.db"),
        device_id: "bench".into(),
        workers: workers.unwrap_or_else(Config::default_workers),
    };
    let cat = Catalog::open(&cfg.catalog, "bench")?;
    let root = std::fs::canonicalize(&dir)?;
    cat.add_source("bench", &root.to_string_lossy(), false)?;
    println!("Indexing {} with {} workers…", root.display(), cfg.workers);
    let t0 = Instant::now();
    let idx = Indexer::start(cfg)?;
    idx.send(Command::ScanAll);
    let (mut t_scan, mut t_meta) = (None, None);
    let mut found = 0;
    loop {
        match idx.events().recv_timeout(Duration::from_secs(30)) {
            Ok(Event::ScanDone { stats, .. }) => {
                found = stats.new + stats.changed + stats.unchanged;
                t_scan = Some(t0.elapsed());
                println!("  scan       {:>6} files   {:>8.2?}", found, t0.elapsed());
            }
            Ok(Event::Stats(s)) if t_scan.is_some() => {
                if t_meta.is_none() && s.pending_metadata == 0 {
                    t_meta = Some(t0.elapsed());
                    println!("  metadata   {:>6} photos  {:>8.2?}", s.total, t0.elapsed());
                }
                if s.pending_metadata == 0 && s.pending_thumbs == 0 {
                    let total = t0.elapsed();
                    println!("  thumbnails {:>6} photos  {:>8.2?}  ({} failed)", s.total, total, s.failed);
                    let per = total.as_secs_f64() / s.total.max(1) as f64;
                    println!("  => {:.1} photos/s, {:.1} ms/photo end to end", 1.0 / per, per * 1000.);
                    let thumbs = std::fs::metadata(tmp.join("thumbs.db")).map(|m| m.len()).unwrap_or(0);
                    println!("  thumbs.db {:.1} MB ({:.1} KB/photo)", thumbs as f64 / 1e6, thumbs as f64 / 1e3 / s.total.max(1) as f64);
                    break;
                }
            }
            Ok(Event::Error(e)) => eprintln!("  error: {e}"),
            Ok(_) => {}
            Err(_) => anyhow::bail!("indexer stalled"),
        }
    }
    let _ = found;
    drop(idx);
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}
