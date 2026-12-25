//! What the interface itself remembers: how a library is shown, saved filters, and the open pages.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::channel::oneshot;
use gpui::{App, Global, Task};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Services;
use crate::route::Route;

/// After this long the app starts on the dashboard again, rather than where it was.
const SESSION: Duration = Duration::from_secs(30 * 60);

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    values: BTreeMap<String, Value>,
    /// Routes as plain values, so one an update no longer knows costs only itself.
    pages: Vec<Value>,
    left_at: u64,
}

#[derive(Default)]
pub struct Prefs {
    stored: Stored,
    saving: Option<Task<()>>,
}

impl Global for Prefs {}

fn seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

impl Prefs {
    /// Reads the file off this thread.
    pub(crate) fn load(cx: &App) -> oneshot::Receiver<Self> {
        let services = cx.global::<Services>().clone();
        let (sender, receiver) = oneshot::channel();
        let path = services.platform.files_dir().join("interface.json");
        services.client.offload(Box::new(move || {
            let stored = std::fs::read(path)
                .ok()
                .and_then(|body| serde_json::from_slice(&body).ok())
                .unwrap_or_default();
            sender
                .send(Self {
                    stored,
                    saving: None,
                })
                .ok();
        }));
        receiver
    }

    pub(crate) fn pages(&self) -> Vec<Route> {
        match seconds().saturating_sub(self.stored.left_at) < SESSION.as_secs() {
            true => self
                .stored
                .pages
                .iter()
                .filter_map(|page| serde_json::from_value(page.clone()).ok())
                .collect(),
            false => Vec::new(),
        }
    }
}

/// A value stored under `key`, or its default.
pub fn get<T: DeserializeOwned + Default>(key: &str, cx: &App) -> T {
    cx.global::<Prefs>()
        .stored
        .values
        .get(key)
        .and_then(|value| serde_json::from_value(value.clone()).ok())
        .unwrap_or_default()
}

pub fn set<T: Serialize>(key: &str, value: &T, cx: &mut App) {
    let Ok(value) = serde_json::to_value(value) else {
        return;
    };
    let prefs = cx.global_mut::<Prefs>();
    if prefs.stored.values.get(key) != Some(&value) {
        prefs.stored.values.insert(key.to_owned(), value);
        save(Duration::from_millis(400), cx);
    }
}

pub(crate) fn set_pages(pages: impl IntoIterator<Item = Route>, cx: &mut App) {
    let prefs = cx.global_mut::<Prefs>();
    prefs.stored.pages = pages
        .into_iter()
        .filter_map(|page| serde_json::to_value(page).ok())
        .collect();
    prefs.stored.left_at = seconds();
    save(Duration::from_millis(400), cx);
}

/// Writes after a moment, so a burst of changes is one write. Zero writes now.
pub(crate) fn save(after: Duration, cx: &mut App) {
    let write = |cx: &mut App| {
        let services = cx.global::<Services>().clone();
        let prefs = cx.global_mut::<Prefs>();
        prefs.stored.left_at = seconds();
        let Ok(body) = serde_json::to_vec(&prefs.stored) else {
            return;
        };
        let folder = services.platform.files_dir();
        services.client.offload(Box::new(move || {
            let (path, fresh) = (
                folder.join("interface.json"),
                folder.join("interface.json.new"),
            );
            let written = std::fs::create_dir_all(&folder)
                .and_then(|()| std::fs::write(&fresh, body))
                .and_then(|()| std::fs::rename(&fresh, &path));
            if let Err(error) = written {
                log::warn!("cannot save the interface's settings: {error}");
            }
        }));
    };
    if after.is_zero() {
        cx.global_mut::<Prefs>().saving = None;
        write(cx);
        return;
    }
    let task = cx.spawn(async move |cx| {
        cx.background_executor().timer(after).await;
        cx.update(write);
    });
    cx.global_mut::<Prefs>().saving = Some(task);
}
