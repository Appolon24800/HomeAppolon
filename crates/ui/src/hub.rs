//! What the engine says, passed on to the pages.

use std::collections::{HashMap, HashSet};

use futures::StreamExt as _;
use gpui::prelude::*;
use gpui::{App, Context, Entity, EventEmitter, Global, Task};
use model::{Event, RawWrite, Server, ServerId};

use crate::Services;
use crate::kit::image::Images;

pub struct EventHub {
    servers: HashMap<ServerId, Server>,
    order: Vec<ServerId>,
    /// Servers whose last answer was that they cannot be reached.
    silent: HashSet<ServerId>,
    online: bool,
    visible: bool,
    shown: Option<ServerId>,
    /// What waits in the queue, by server.
    waiting: HashMap<ServerId, Vec<Waiting>>,
    _events: Task<()>,
}

/// What a queued request will change: records of one kind.
#[derive(Debug, PartialEq)]
struct Waiting {
    kind: String,
    ids: Vec<i64>,
}

impl From<&RawWrite> for Waiting {
    /// The path names the kind and often the id, as in `api/v3/movie/12`. An editor names the
    /// ids in its body, as in `{"movieIds":[1,2]}`.
    fn from(write: &RawWrite) -> Self {
        let mut parts = write
            .path
            .split('/')
            .skip_while(|part| *part == "api" || part.starts_with('v') && part.len() == 2);
        let mut kind = parts.next().unwrap_or_default().to_owned();
        let mut ids: Vec<i64> = parts.filter_map(|part| part.parse().ok()).collect();
        let body: serde_json::Value = write
            .body
            .as_deref()
            .and_then(|body| serde_json::from_str(body).ok())
            .unwrap_or_default();
        const LISTS: [(&str, &str); 7] = [
            ("movieIds", "movie"),
            ("seriesIds", "series"),
            ("artistIds", "artist"),
            ("episodeIds", "episode"),
            ("albumIds", "album"),
            ("collectionIds", "collection"),
            ("ids", ""),
        ];
        for (name, of) in LISTS {
            let listed: Vec<i64> = body[name]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(serde_json::Value::as_i64)
                .collect();
            if !listed.is_empty() {
                // A command such as a search names what it is for, not where it was sent.
                if !of.is_empty() {
                    kind = of.to_owned();
                }
                ids.extend(listed);
                break;
            }
        }
        Self { kind, ids }
    }
}

impl EventEmitter<Event> for EventHub {}

struct Shared(Entity<EventHub>);
impl Global for Shared {}

impl EventHub {
    pub(crate) fn init(cx: &mut App) {
        let services = cx.global::<Services>().clone();
        let hub = cx.new(|cx| {
            let mut events = services.client.events();
            let mut this = Self {
                servers: HashMap::new(),
                order: Vec::new(),
                silent: HashSet::new(),
                online: services.platform.is_online(),
                // The system says when the app is on screen, and the engine must hear it.
                visible: false,
                shown: None,
                waiting: HashMap::new(),
                _events: cx.spawn(async move |this, cx| {
                    while let Some(event) = events.next().await {
                        let heard = this.update(cx, |this: &mut Self, cx| this.hear(event, cx));
                        if heard.is_err() {
                            return;
                        }
                    }
                }),
            };
            this.read_servers(cx);
            this.read_queue(cx);
            crate::turn::announce(cx);
            this
        });
        cx.set_global(Shared(hub));
    }

    pub fn entity(cx: &App) -> Entity<Self> {
        cx.global::<Shared>().0.clone()
    }

    fn read_servers(&mut self, cx: &App) {
        let servers = cx.global::<Services>().client.servers();
        self.order = servers.iter().map(|server| server.id.clone()).collect();
        self.servers = servers
            .into_iter()
            .map(|server| (server.id.clone(), server))
            .collect();
    }

    fn hear(&mut self, event: Event, cx: &mut Context<Self>) {
        match &event {
            Event::Servers | Event::Settings => self.read_servers(cx),
            Event::Queue => self.read_queue(cx),
            Event::Connectivity { online } => {
                self.online = *online;
                if *online {
                    // What did not answer before may answer now.
                    self.silent.clear();
                    Images::entity(cx).update(cx, |images, cx| images.retry_failed(cx));
                }
            }
            _ => {}
        }
        cx.emit(event);
        cx.notify();
    }

    fn read_queue(&mut self, cx: &App) {
        self.waiting.clear();
        for write in cx.global::<Services>().client.queued_requests() {
            self.waiting
                .entry(write.server.clone())
                .or_default()
                .push(Waiting::from(&write));
        }
    }

    /// The ids of a kind of record that a queued change will touch, such as those of `movie`.
    pub fn waiting(&self, server: &ServerId, kind: &str) -> HashSet<i64> {
        self.waiting
            .get(server)
            .into_iter()
            .flatten()
            .filter(|waiting| waiting.kind == kind)
            .flat_map(|waiting| waiting.ids.iter().copied())
            .collect()
    }

    pub fn servers(&self) -> impl Iterator<Item = &Server> {
        self.order.iter().filter_map(|id| self.servers.get(id))
    }

    pub fn server(&self, id: &ServerId) -> Option<&Server> {
        self.servers.get(id)
    }

    pub fn online(&self) -> bool {
        self.online
    }

    pub fn answers(&self, id: &ServerId) -> bool {
        !self.silent.contains(id)
    }

    /// Remembers whether a server answered.
    pub(crate) fn heard_from(&mut self, id: &ServerId, answered: bool, cx: &mut Context<Self>) {
        let changed = match answered {
            true => self.silent.remove(id),
            false => self.silent.insert(id.clone()),
        };
        if changed {
            cx.notify();
        }
    }

    /// Which server is on screen, so the engine keeps a live connection to it.
    pub(crate) fn show(&mut self, server: Option<ServerId>, cx: &mut Context<Self>) {
        if self.shown != server {
            self.shown = server;
            self.watch(cx);
        }
    }

    pub(crate) fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible != visible {
            self.visible = visible;
            cx.global::<Services>().client.set_visible(visible);
            self.watch(cx);
        }
    }

    fn watch(&self, cx: &App) {
        let servers = self.shown.iter().filter(|_| self.visible).cloned();
        cx.global::<Services>().client.watch(servers.collect());
    }
}

/// A server by its id, as long as it exists.
pub fn server(id: &ServerId, cx: &App) -> Option<Server> {
    EventHub::entity(cx).read(cx).server(id).cloned()
}

/// The ids of a kind of record that wait for a change to be sent.
pub fn waiting(server: &ServerId, kind: &str, cx: &App) -> HashSet<i64> {
    EventHub::entity(cx).read(cx).waiting(server, kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{Method, Write};
    use serde_json::json;

    fn waiting(path: &str, body: serde_json::Value) -> Waiting {
        let write = Write::<()>::new(&ServerId("a".into()), Method::Put, path, "");
        let write = write.json(&body).map(|write| write.raw);
        write.as_ref().map_or(
            Waiting {
                kind: String::new(),
                ids: Vec::new(),
            },
            Waiting::from,
        )
    }

    #[test]
    fn a_queued_request_says_what_it_changes() {
        let is = |waiting: Waiting, kind: &str, ids: &[i64]| {
            assert_eq!((waiting.kind.as_str(), &waiting.ids[..]), (kind, ids));
        };
        is(
            waiting("api/v3/movie/12", json!({ "id": 12 })),
            "movie",
            &[12],
        );
        is(
            waiting("api/v3/movie/editor", json!({ "movieIds": [1, 2] })),
            "movie",
            &[1, 2],
        );
        is(
            waiting("api/v3/command", json!({ "seriesIds": [3] })),
            "series",
            &[3],
        );
        is(
            waiting("api/v1/queue/bulk", json!({ "ids": [4] })),
            "queue",
            &[4],
        );
        is(waiting("api/v3/tag", json!({ "label": "x" })), "tag", &[]);
    }
}
