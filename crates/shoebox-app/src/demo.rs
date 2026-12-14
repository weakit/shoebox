//! Dev-only scripted walkthrough that saves PNG snapshots of the main screens.
//! Build with `--features snapshots` and run with `SHOEBOX_DEMO=<out dir>`.

use crate::app::{Menu, MenuKind, ShoeboxApp, View};
use gpui::{prelude::*, *};
use shoebox_core::{NewBucket, Query};
use std::path::PathBuf;
use std::time::Duration;

pub fn start(dir: PathBuf, window: &mut Window, cx: &mut Context<ShoeboxApp>) {
    std::fs::create_dir_all(&dir).ok();
    cx.spawn_in(window, async move |this, cx| {
        let exec = cx.background_executor().clone();
        let wait = |ms| exec.timer(Duration::from_millis(ms));
        // Let the indexer chew through the folder.
        for _ in 0..120 {
            wait(500).await;
            let done = this
                .update(cx, |this, _| this.stats.total > 0 && this.stats.pending_metadata + this.stats.pending_thumbs == 0)
                .unwrap_or(true);
            if done {
                break;
            }
        }
        wait(1500).await;
        type Step = Box<dyn Fn(&mut ShoeboxApp, &mut Window, &mut Context<ShoeboxApp>)>;
        let steps: Vec<(&str, Step)> = vec![
            ("01-grid", Box::new(|_, _, _| {})),
            ("02-selected", Box::new(|this, _, cx| {
                this.click_item(3, Modifiers::default(), 1, cx);
                this.rate(4, cx);
                this.flag(shoebox_core::Flag::Pick, cx);
            })),
            ("03-filter-menu", Box::new(|this, _, cx| {
                this.menu = Some(Menu { kind: MenuKind::AddFilter, pos: point(px(700.), px(110.)) });
                cx.notify();
            })),
            ("04-suggestions", Box::new(|this, _, cx| {
                this.menu = None;
                this.set_view(View::Suggestions, cx);
            })),
            ("05-viewer", Box::new(|this, _, cx| {
                this.set_view(View::All, cx);
                this.cursor = Some(5);
                this.open_viewer(cx);
            })),
            ("06-spree", Box::new(|this, _, cx| {
                this.close_overlay(cx);
                let id = this.cat.create_spree("Demo cull", &Query::new(), &NewBucket::swipe_pair()).unwrap();
                this.reload_sidebar();
                this.open_spree(id, cx);
                this.spree_decide(Some(this.spree.as_ref().unwrap().spree.buckets[1].id), cx);
                this.spree_decide(Some(this.spree.as_ref().unwrap().spree.buckets[0].id), cx);
            })),
            ("07-after-spree", Box::new(|this, _, cx| {
                this.close_overlay(cx);
                let first = this.shoots.first().map(|s| s.id);
                if first.is_none() {
                    let sug = this.cat.suggest_shoots(3 * 3600 * 1000, 3).unwrap_or_default();
                    if let Some(s) = sug.first() {
                        let id = this.cat.create_shoot_from("Golden hour portraits", &s.asset_ids).unwrap();
                        this.cat.create_section(id, "Warm-up").ok();
                        this.cat.create_section(id, "Hero shots").ok();
                        this.expanded.insert(id);
                        this.reload_sidebar();
                        this.set_view(View::Shoot { id, section: None }, cx);
                    }
                }
            })),
        ];
        for (name, step) in steps {
            this.update_in(cx, |this, window, cx| step(this, window, cx)).ok();
            wait(2500).await;
            this.update_in(cx, |_, window, _| {
                match window.render_to_image() {
                    Ok(img) => {
                        let p = dir.join(format!("{name}.png"));
                        if let Err(e) = img.save(&p) {
                            eprintln!("save {}: {e}", p.display());
                        } else {
                            eprintln!("snapshot {}", p.display());
                        }
                    }
                    Err(e) => eprintln!("render_to_image: {e}"),
                }
            })
            .ok();
        }
        this.update(cx, |_, cx| cx.quit()).ok();
    })
    .detach();
}
