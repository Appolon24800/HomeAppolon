//! Reads. A [`Remote`] holds one answer for a page: it shows what is stored at once, asks the
//! server, keeps old content when that fails, and drops an answer nobody waits for any more.

use std::sync::Arc;
use std::time::SystemTime;

use futures::channel::oneshot;
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Subscription, Task, Window};
use model::{BoxFuture, Client, Error, Event, Get, Loaded, Policy, RawGet, Result};
use serde::de::DeserializeOwned;

use crate::hub::{self, EventHub};
use crate::kit::failed;
use crate::{Services, format};

type Start<T> = Arc<dyn Fn(&Client, Policy) -> BoxFuture<Result<Loaded<T>>>>;

/// Runs CPU work off GPUI's thread.
pub fn offload<T: Send + 'static>(
    client: &Client,
    job: impl FnOnce() -> T + Send + 'static,
) -> BoxFuture<Result<T>> {
    let (sender, receiver) = oneshot::channel();
    client.offload(Box::new(move || {
        sender.send(job()).ok();
    }));
    Box::pin(async move { receiver.await.map_err(|_| Error::Cancelled) })
}

pub struct Remote<T> {
    value: Option<Arc<T>>,
    fetched_at: SystemTime,
    /// Why the value is an old one.
    stale: Option<Error>,
    error: Option<Error>,
    /// Goes up with each new value, so a view knows when to work something out again.
    version: usize,
    request: RawGet,
    revision: Option<u64>,
    start: Start<T>,
    loading: bool,
    refreshing: bool,
    /// Something changed while a load was running.
    again: bool,
    task: Option<Task<()>>,
    _watch: Subscription,
}

impl<T: Send + Sync + 'static> Remote<T> {
    /// Loads `get` and turns the answer into what the page needs, off GPUI's thread.
    pub fn map<A: DeserializeOwned + Send + 'static>(
        get: Get<A>,
        map: impl Fn(A) -> T + Send + Sync + 'static,
        cx: &mut App,
    ) -> Entity<Self> {
        let request = get.raw.clone();
        let map = Arc::new(map);
        let start: Start<T> = Arc::new(move |client, policy| {
            let (answer, client, map) = (client.load(&get, policy), client.clone(), map.clone());
            Box::pin(async move {
                let Loaded {
                    value,
                    fetched_at,
                    stale,
                } = answer.await?;
                let value = offload(&client, move || map(value)).await?;
                Ok(Loaded {
                    value,
                    fetched_at,
                    stale,
                })
            })
        });
        Self::with(request, start, cx)
    }

    pub fn new(get: Get<T>, cx: &mut App) -> Entity<Self>
    where
        T: DeserializeOwned,
    {
        let request = get.raw.clone();
        let start: Start<T> = Arc::new(move |client, policy| Box::pin(client.load(&get, policy)));
        Self::with(request, start, cx)
    }

    fn with(request: RawGet, start: Start<T>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            crate::turn::announce(cx);
            let hub = EventHub::entity(cx);
            let mut this = Self {
                value: None,
                fetched_at: SystemTime::UNIX_EPOCH,
                stale: None,
                error: None,
                version: 0,
                revision: hub::server(&request.server, cx).map(|server| server.revision),
                request,
                start,
                loading: false,
                refreshing: false,
                again: false,
                task: None,
                _watch: cx.subscribe(&hub, |this: &mut Self, _, event, cx| this.hear(event, cx)),
            };
            this.load(Policy::Stored, cx);
            this
        })
    }

    fn hear(&mut self, event: &Event, cx: &mut Context<Self>) {
        match event {
            Event::Changed { server, path }
                if *server == self.request.server && self.request.path.starts_with(&**path) =>
            {
                match self.loading {
                    true => self.again = true,
                    false => self.load(Policy::Fresh, cx),
                }
            }
            Event::Connectivity { online: true }
                if self.error.is_some() || self.stale.is_some() =>
            {
                self.load(Policy::Refresh, cx);
            }
            Event::Servers | Event::Settings => {
                let revision = hub::server(&self.request.server, cx).map(|server| server.revision);
                if revision.is_none() {
                    // Its page is about to go.
                    self.task = None;
                } else if revision != self.revision {
                    // It may be another server now, so nothing of the old one stays.
                    self.revision = revision;
                    self.value = None;
                    self.stale = None;
                    self.load(Policy::Stored, cx);
                }
            }
            _ => {}
        }
    }

    /// Asks the server now. Does nothing while it already does.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.refreshing {
            self.refreshing = true;
            self.load(Policy::Refresh, cx);
        }
    }

    fn load(&mut self, policy: Policy, cx: &mut Context<Self>) {
        self.loading = true;
        self.again = false;
        let client = cx.global::<Services>().client.clone();
        let start = self.start.clone();
        // Replacing the task drops the one before it, and with it an answer that is now late.
        self.task = Some(cx.spawn(async move |this, cx| {
            let mut answer = start(&client, policy).await;
            if policy == Policy::Stored {
                if let Ok(stored) = answer {
                    this.update(cx, |this, cx| {
                        this.take(stored);
                        cx.notify();
                    })
                    .ok();
                }
                answer = start(&client, Policy::Fresh).await;
            }
            this.update(cx, |this, cx| this.finish(answer, cx)).ok();
        }));
        cx.notify();
    }

    fn take(&mut self, loaded: Loaded<T>) {
        self.value = Some(Arc::new(loaded.value));
        self.fetched_at = loaded.fetched_at;
        self.stale = loaded.stale;
        self.error = None;
        self.version += 1;
    }

    fn finish(&mut self, answer: Result<Loaded<T>>, cx: &mut Context<Self>) {
        self.loading = false;
        self.refreshing = false;
        let silent =
            |error: &Error| matches!(error, Error::Offline | Error::Timeout | Error::Proxy);
        let answered = match &answer {
            Ok(loaded) => !loaded.stale.as_ref().is_some_and(silent),
            Err(error) => !silent(error),
        };
        EventHub::entity(cx).update(cx, |hub, cx| {
            hub.heard_from(&self.request.server, answered, cx);
        });
        match answer {
            Ok(loaded) => self.take(loaded),
            // What is on screen stays, and says that it is old.
            Err(error) if self.value.is_some() => self.stale = Some(error),
            Err(error) => self.error = Some(error),
        }
        if std::mem::take(&mut self.again) {
            self.load(Policy::Fresh, cx);
        }
        cx.notify();
    }

    pub fn value(&self) -> Option<&Arc<T>> {
        self.value.as_ref()
    }
    pub fn version(&self) -> usize {
        self.version
    }
    pub fn error(&self) -> Option<&Error> {
        self.error.as_ref()
    }
    /// For the disk of pull to refresh.
    pub fn refreshing(&self) -> bool {
        self.refreshing
    }
    pub fn loading(&self) -> bool {
        self.loading
    }

    /// The line above content that is old, when it is.
    pub fn stale(&self) -> Option<String> {
        let reason = match self.stale.as_ref()? {
            Error::Offline => "Offline".to_owned(),
            Error::Timeout => "No answer".to_owned(),
            other => other.to_string(),
        };
        let when = format::system_ago(self.fetched_at);
        Some(format!("{reason} · from {when}"))
    }
}

/// Puts a value there by hand, for what a page changes before the server confirms it.
impl<T: Clone + Send + Sync + 'static> Remote<T> {
    pub fn edit(&mut self, edit: impl FnOnce(&mut T), cx: &mut Context<Self>) {
        if let Some(value) = &mut self.value {
            edit(Arc::make_mut(value));
            self.version += 1;
            cx.notify();
        }
    }
}

/// What a page has, or what to draw until it has something: `loading` before the first answer,
/// the error with Retry after a failed one.
pub fn shown<T: Send + Sync + 'static>(
    remote: &Entity<Remote<T>>,
    cx: &App,
    loading: impl FnOnce(&App) -> AnyElement,
) -> std::result::Result<Arc<T>, AnyElement> {
    let this = remote.read(cx);
    if let Some(value) = &this.value {
        return Ok(value.clone());
    }
    let Some(error) = &this.error else {
        return Err(loading(cx));
    };
    let remote = remote.clone();
    let retry = move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
        remote.update(cx, |remote, cx| {
            remote.error = None;
            remote.refresh(cx);
        });
    };
    Err(failed(error, retry, cx).into_any_element())
}

/// [`shown`] with `content` for the value. `content` runs while the page draws, so it must not
/// read the page through its entity: use [`shown`] for that.
pub fn view<T: Send + Sync + 'static>(
    remote: &Entity<Remote<T>>,
    window: &mut Window,
    cx: &mut App,
    loading: impl FnOnce(&App) -> AnyElement,
    content: impl FnOnce(Arc<T>, &mut Window, &mut App) -> AnyElement,
) -> AnyElement {
    match shown(remote, cx, loading) {
        Ok(value) => content(value, window, cx),
        Err(instead) => instead,
    }
}

/// Refreshes several answers of a page at once.
pub fn refresh<T: Send + Sync + 'static>(remote: &Entity<Remote<T>>, cx: &mut App) {
    remote.update(cx, |remote, cx| remote.refresh(cx));
}

type Ask<T> = Box<dyn Fn(i64) -> Get<api::Page<T>>>;

/// A list the server hands out in pages, loaded as the user scrolls.
pub struct Paged<T> {
    ask: Ask<T>,
    pages: Vec<(Entity<Remote<api::Page<T>>>, Subscription)>,
}

impl<T> Paged<T>
where
    T: api::Field + DeserializeOwned + Send + Sync + 'static,
{
    pub fn new(ask: impl Fn(i64) -> Get<api::Page<T>> + 'static, cx: &mut Context<Self>) -> Self {
        crate::turn::announce(cx);
        let mut this = Self {
            ask: Box::new(ask),
            pages: Vec::new(),
        };
        this.next(cx);
        this
    }

    /// Asks other questions from now on, such as after a change of the filter.
    pub fn restart(
        &mut self,
        ask: impl Fn(i64) -> Get<api::Page<T>> + 'static,
        cx: &mut Context<Self>,
    ) {
        self.ask = Box::new(ask);
        self.pages.clear();
        self.next(cx);
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        let page = Remote::new((self.ask)(self.pages.len() as i64 + 1), cx);
        let watch = cx.observe(&page, |_, _, cx| cx.notify());
        self.pages.push((page, watch));
        cx.notify();
    }

    /// Loads the next page, once the last one is there and says there is more.
    pub fn more(&mut self, cx: &mut Context<Self>) {
        let Some(last) = self
            .pages
            .last()
            .and_then(|(page, _)| page.read(cx).value().cloned())
        else {
            return;
        };
        let have = last.page_size.max(1) * self.pages.len() as i64;
        if have < last.total && !last.records.is_empty() {
            self.next(cx);
        }
    }

    /// The first page, which stands for the whole list while it loads or fails.
    pub fn first(&self) -> Entity<Remote<api::Page<T>>> {
        // `new` and `restart` always make one.
        self.pages[0].0.clone()
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.pages.truncate(1);
        let first = self.first();
        first.update(cx, |page, cx| page.refresh(cx));
        cx.notify();
    }

    pub fn total(&self, cx: &App) -> i64 {
        self.first().read(cx).value().map_or(0, |page| page.total)
    }
}

impl<T> Paged<T>
where
    T: api::Field + Clone + Send + Sync + 'static,
{
    /// All rows so far. A row that moved to the next page meanwhile shows once.
    pub fn rows(&self, id: impl Fn(&T) -> i64, cx: &App) -> Vec<T> {
        let mut seen = std::collections::HashSet::new();
        self.pages
            .iter()
            .filter_map(|(page, _)| page.read(cx).value.clone())
            .flat_map(|page| page.records.clone())
            .filter(|row| seen.insert(id(row)))
            .collect()
    }
}

impl<T: Send + Sync + 'static> Remote<T> {
    /// A value that needs no server, for a page that otherwise edits one that does.
    pub fn ready(value: T, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let hub = EventHub::entity(cx);
            Self {
                value: Some(Arc::new(value)),
                fetched_at: SystemTime::now(),
                stale: None,
                error: None,
                version: 1,
                request: Get::<()>::new(&model::ServerId(String::new()), "").raw,
                revision: None,
                start: Arc::new(|_, _| Box::pin(async { Err(Error::NotFound) })),
                loading: false,
                refreshing: false,
                again: false,
                task: None,
                _watch: cx.subscribe(&hub, |_: &mut Self, _, _, _| {}),
            }
        })
    }
}
