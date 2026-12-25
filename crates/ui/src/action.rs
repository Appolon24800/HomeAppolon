//! Writes. Each one shows its result, runs on when its page closes, and ignores a second tap.

use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};

use gpui::prelude::*;
use gpui::{App, Entity, Global, SharedString};
use model::{Error, Outcome, Result, Write};
use serde::de::DeserializeOwned;

use crate::route::Route;
use crate::{Services, shell};

/// The writes that run now.
#[derive(Default)]
struct Running(HashSet<u64>);

struct Shared(Entity<Running>);
impl Global for Shared {}

pub(crate) fn init(cx: &mut App) {
    let running = cx.new(|cx| {
        crate::turn::announce(cx);
        Running::default()
    });
    cx.set_global(Shared(running));
}

fn hash(value: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// Whether an action started under `key` still runs, for a button that shows it.
pub fn running(key: &str, cx: &App) -> bool {
    cx.global::<Shared>().0.read(cx).0.contains(&hash(key))
}

type Done<T> = Box<dyn FnOnce(Option<T>, &mut App)>;
type Failed = Box<dyn FnOnce(&Error, &mut App) -> bool>;

/// A change on its way to a server.
pub struct Action<T = ()> {
    write: Write<T>,
    key: Option<SharedString>,
    done: SharedString,
    then: Option<Done<T>>,
    failed: Option<Failed>,
}

impl<T: DeserializeOwned + Send + 'static> Action<T> {
    pub fn new(write: Write<T>) -> Self {
        Self {
            write,
            key: None,
            done: SharedString::default(),
            then: None,
            failed: None,
        }
    }
    /// What the message says once the server did it. Without it success is silent, for a change
    /// the page shows by itself.
    pub fn done(mut self, text: impl Into<SharedString>) -> Self {
        self.done = text.into();
        self
    }
    /// A name for [`running`]. Without one, the same request cannot run twice at a time.
    pub fn key(mut self, key: impl Into<SharedString>) -> Self {
        self.key = Some(key.into());
        self
    }
    /// Runs after success, with nothing when the change waits for a connection.
    pub fn then(mut self, then: impl FnOnce(Option<T>, &mut App) + 'static) -> Self {
        self.then = Some(Box::new(then));
        self
    }
    /// Runs when it fails. True means the page shows the error itself.
    pub fn failed(mut self, failed: impl FnOnce(&Error, &mut App) -> bool + 'static) -> Self {
        self.failed = Some(Box::new(failed));
        self
    }

    pub fn run(self, cx: &mut App) {
        let raw = &self.write.raw;
        let key = match &self.key {
            Some(key) => hash(key),
            None => hash(&format!(
                "{} {:?} {} {:?} {:?}",
                raw.server.0, raw.method, raw.path, raw.query, raw.body
            )),
        };
        let running = cx.global::<Shared>().0.clone();
        if !running.update(cx, |running, cx| {
            cx.notify();
            running.0.insert(key)
        }) {
            return;
        }
        let answer = cx.global::<Services>().client.send(&self.write);
        cx.spawn(async move |cx| {
            let answer = answer.await;
            cx.update(|cx| {
                running.update(cx, |running, cx| {
                    running.0.remove(&key);
                    cx.notify();
                });
                self.finish(answer, cx);
            });
        })
        .detach();
    }

    fn finish(self, answer: Result<Outcome<T>>, cx: &mut App) {
        match answer {
            Ok(outcome) => {
                let value = match outcome {
                    Outcome::Done(value) => {
                        if !self.done.is_empty() {
                            shell::toast(self.done, cx);
                        }
                        Some(value)
                    }
                    Outcome::Queued => {
                        shell::toast_with(
                            "Waiting for the connection",
                            "View",
                            |_, cx| shell::open(Route::Pending, cx),
                            cx,
                        );
                        None
                    }
                };
                if let Some(then) = self.then {
                    then(value, cx);
                }
            }
            Err(Error::Cancelled) => {}
            Err(error) => {
                crate::haptic(model::Haptic::Reject, cx);
                let shown = self.failed.is_some_and(|failed| failed(&error, cx));
                if !shown {
                    shell::toast(error.to_string(), cx);
                }
            }
        }
    }
}

/// Runs any other future of the engine once at a time under `key`, and shows its error.
pub fn run<T: 'static>(
    key: impl Into<SharedString>,
    future: impl Future<Output = Result<T>> + 'static,
    then: impl FnOnce(Result<T>, &mut App) + 'static,
    cx: &mut App,
) {
    let key = hash(&key.into());
    let running = cx.global::<Shared>().0.clone();
    if !running.update(cx, |running, cx| {
        cx.notify();
        running.0.insert(key)
    }) {
        return;
    }
    cx.spawn(async move |cx| {
        let answer = future.await;
        cx.update(|cx| {
            running.update(cx, |running, cx| {
                running.0.remove(&key);
                cx.notify();
            });
            then(answer, cx);
        });
    })
    .detach();
}
