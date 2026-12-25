//! The file the widget, the tile and the launcher shortcuts read. `Glance.kt` holds the reader.

// The desktop builds this for the tests alone.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::path::Path;
use std::{fs, io};

use model::{Glance, GlanceRow};
use serde_json::{Value, json};

const FILE: &str = "glance.json";
/// More than the largest widget shows.
const ROWS: usize = 30;

/// Writes `glance` for the home screen. False when the file already said the same.
pub(crate) fn save(folder: &Path, glance: &Glance) -> io::Result<bool> {
    let text = encode(glance);
    let path = folder.join(FILE);
    if fs::read(&path).is_ok_and(|old| old == text.as_bytes()) {
        return Ok(false);
    }
    // In one step, because the launcher may read it at any moment.
    let partial = folder.join("glance.partial");
    fs::write(&partial, text)?;
    fs::rename(partial, path)?;
    Ok(true)
}

/// Leaves the time out, so that a check that found nothing new redraws nothing.
fn encode(glance: &Glance) -> String {
    let rows = |rows: &[GlanceRow]| rows.iter().take(ROWS).map(row).collect::<Vec<_>>();
    json!({
        "upcoming": rows(&glance.upcoming),
        "downloads": rows(&glance.downloads),
        "favorites": rows(&glance.favorites),
        "problems": glance.problems,
    })
    .to_string()
}

fn row(row: &GlanceRow) -> Value {
    json!({
        "title": row.title,
        "detail": row.detail,
        "progress": row.progress.map(|progress| progress.min(100)),
        "link": row.link,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_only_what_changed() {
        let folder = std::env::temp_dir().join(format!("homelab-glance-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let mut glance = Glance {
            downloads: vec![GlanceRow {
                title: "Dune \"2021\"".into(),
                progress: Some(140),
                ..Default::default()
            }],
            updated_at: 1,
            ..Default::default()
        };
        assert!(save(&folder, &glance).unwrap());
        glance.updated_at = 2;
        assert!(!save(&folder, &glance).unwrap());
        let read: Value = serde_json::from_slice(&fs::read(folder.join(FILE)).unwrap()).unwrap();
        assert_eq!(read["downloads"][0]["title"], "Dune \"2021\"");
        assert_eq!(read["downloads"][0]["progress"], 100);
        fs::remove_dir_all(folder).unwrap();
    }
}
