//! File operations on originals. Deletes always go to the OS trash / Recycle Bin
//! so a mis-click is recoverable.

use anyhow::{Context, Result};
use std::path::PathBuf;

pub fn move_to_trash(paths: &[PathBuf]) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    trash::delete_all(paths).context("moving files to the trash")
}
