//! Where Shoebox keeps its files, and which device this is.
//!
//! - Normal install: the platform data dir (e.g. `%APPDATA%\Shoebox` on Windows,
//!   `~/Library/Application Support/app.shoebox.Shoebox` on macOS).
//! - Portable mode: if a file named `shoebox.portable` sits next to the exe,
//!   everything is stored in a `shoebox-data` folder beside it instead. Handy for
//!   carrying the app + catalog on a USB stick.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub struct Paths {
    #[allow(dead_code)] // shown in settings later
    pub data_dir: PathBuf,
    pub catalog: PathBuf,
    pub thumbs: PathBuf,
    pub device_id: String,
    pub device_name: String,
}

impl Paths {
    pub fn resolve(override_dir: Option<PathBuf>) -> Result<Self> {
        let data_dir = match override_dir {
            Some(d) => d,
            None => portable_dir().map(Ok).unwrap_or_else(|| {
                directories::ProjectDirs::from("app", "shoebox", "Shoebox")
                    .map(|p| p.data_dir().to_path_buf())
                    .context("no home directory")
            })?,
        };
        std::fs::create_dir_all(&data_dir).with_context(|| format!("creating {}", data_dir.display()))?;
        let device_id = device_id(&data_dir)?;
        Ok(Self {
            catalog: data_dir.join("shoebox.db"),
            thumbs: data_dir.join("thumbs.db"),
            device_name: hostname(),
            device_id,
            data_dir,
        })
    }
}

fn portable_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    dir.join("shoebox.portable").exists().then(|| dir.join("shoebox-data"))
}

/// A random id per data directory + machine, kept in a local (never synced) file.
fn device_id(data_dir: &Path) -> Result<String> {
    let p = data_dir.join("device-id");
    if let Ok(s) = std::fs::read_to_string(&p) {
        let s = s.trim().to_string();
        if !s.is_empty() {
            return Ok(s);
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    std::fs::write(&p, &id)?;
    Ok(id)
}

fn hostname() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| {
            std::process::Command::new("hostname")
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "This computer".into())
}

pub fn os_name() -> &'static str {
    std::env::consts::OS
}
