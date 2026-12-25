//! Files that are whole or absent, never half written.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::Path;

use model::{Error, Result};

/// The kind of an I/O error, without its path.
pub fn failed(error: &io::Error) -> Error {
    Error::Storage {
        detail: error.kind().to_string(),
    }
}

/// Writes next to `path` and moves the result over it, so that a crash or a full disk leaves the
/// old file.
pub fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let next = path.with_extension("next");
    let write = || -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut file = File::create(&next)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&next, path)?;
        if let Some(folder) = path.parent() {
            // Without this a power cut may bring the old name back. Not every system allows it.
            File::open(folder).and_then(|folder| folder.sync_all()).ok();
        }
        Ok(())
    };
    write().map_err(|error| {
        fs::remove_file(&next).ok();
        failed(&error)
    })
}

/// Moves a damaged file out of the way. Only the newest one is kept.
pub fn set_aside(path: &Path) {
    let aside = path.with_extension("damaged");
    if fs::rename(path, &aside).is_err() {
        fs::remove_file(path).ok();
    }
}
