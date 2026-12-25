//! The engine: network, storage, the offline queue, live updates and the background check, behind
//! `model::Backend`. It has its own threads and knows neither GPUI nor Android.

mod accounts;
mod address;
mod check;
mod core;
mod files;
mod homer;
mod images;
mod live;
mod migrate;
mod net;
mod queue;
mod renew;
mod secrets;
mod servers;
mod state;
mod store;

use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc;
use model::{
    Account, Backend, Banner, BoxFuture, Dashboard, DeviceLogin, Error, Event,
    NotificationChannels, Outcome, Platform, Policy, Probe, QueuedWrite, RawGet, RawLoaded,
    RawWrite, Result, Secret, Server, ServerDraft, ServerId, Settings,
};

pub use crate::core::Options;
use crate::core::{Core, blocking};

/// A lock whose data stays usable after a panic elsewhere: every change to it is one step.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Work on the engine's threads. Dropping it stops the work.
struct Task<T>(tokio::task::JoinHandle<Result<T>>);

impl<T> Future for Task<T> {
    type Output = Result<T>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0).poll(cx).map(|result| match result {
            Ok(result) => result,
            Err(error) if error.is_panic() => Err(Error::Unexpected {
                detail: "the app made a mistake".into(),
            }),
            Err(_) => Err(Error::Cancelled),
        })
    }
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub struct Engine {
    core: Arc<Core>,
    /// `None` only while it is dropped.
    runtime: Option<tokio::runtime::Runtime>,
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

const IMAGE_ROOM: u64 = 192 * 1024 * 1024;

impl Engine {
    /// Opens the stored data, after taking it over from the Kotlin app on the first start.
    /// Blocks, so call it off the main thread, and once per process.
    pub fn new(platform: Arc<dyn Platform>) -> Result<Arc<Self>> {
        Self::with(platform, Options::default())
    }

    pub fn with(platform: Arc<dyn Platform>, options: Options) -> Result<Arc<Self>> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(3)
            .max_blocking_threads(16)
            .thread_name("engine")
            .enable_all()
            .build()
            .map_err(|error| files::failed(&error))?;
        let folder = platform.files_dir().join("engine");
        std::fs::create_dir_all(&folder).map_err(|error| files::failed(&error))?;
        let secrets = Arc::new(secrets::Secrets::new(platform.clone(), &folder));
        let state = state::StateFile::open(&folder)?;
        let work = store::Work::new(&folder, secrets.clone());
        migrate::run(&platform.files_dir(), &folder, &state, &work);
        let queue = queue::Queue::load(&work);
        let core = Arc::new(Core::new(
            platform.clone(),
            options,
            secrets.clone(),
            state,
            store::Cache::new(&folder, secrets),
            work,
            queue,
            images::Images::new(folder, platform.cache_dir().join("images"), IMAGE_ROOM),
        ));
        core.load_dashboard();
        core.load_accounts();
        let _entered = runtime.enter();
        runtime.spawn(core.clone().keep_sending());
        runtime.spawn(core.clone().keep_banner());
        runtime.spawn(keep_online(core.clone()));
        runtime.spawn(tidy(core.clone()));
        drop(_entered);
        Ok(Arc::new(Self {
            core,
            runtime: Some(runtime),
        }))
    }

    /// Runs something that stops when nobody waits for it any more.
    fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T>> + Send + 'static,
    ) -> BoxFuture<Result<T>> {
        match &self.runtime {
            Some(runtime) => Box::pin(Task(runtime.spawn(work))),
            None => Box::pin(async { Err(Error::Cancelled) }),
        }
    }

    /// Runs a change to its end, even when nobody waits for it any more.
    fn finish<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T>> + Send + 'static,
    ) -> BoxFuture<Result<T>> {
        let (sender, receiver) = futures::channel::oneshot::channel();
        if let Some(runtime) = &self.runtime {
            runtime.spawn(async move {
                sender.send(work.await).ok();
            });
        }
        Box::pin(async move { receiver.await.unwrap_or(Err(Error::Cancelled)) })
    }

    fn enter<T>(&self, job: impl FnOnce(&Arc<Core>) -> T) -> Option<T> {
        let _entered = self.runtime.as_ref()?.enter();
        Some(job(&self.core))
    }
}

/// Watches the network. The system tells of changes, and a look now and then covers what it
/// missed.
async fn keep_online(core: Arc<Core>) {
    let mut visible = core.visible.subscribe();
    let mut told = core.platform.online_changes();
    loop {
        let pause = if *visible.borrow_and_update() { 10 } else { 60 };
        core.check_online();
        tokio::select! {
            // A platform that tells nothing has a closed channel, which this leaves alone.
            Some(_) = told.next() => {}
            () = tokio::time::sleep(Duration::from_secs(pause)) => {}
            changed = visible.changed() => if changed.is_err() { return },
        }
    }
}

async fn tidy(core: Arc<Core>) {
    tokio::time::sleep(Duration::from_secs(20)).await;
    let result = blocking(move || {
        let servers: Vec<ServerId> = core.state.read(|state| {
            state
                .servers
                .iter()
                .map(|server| server.id.clone())
                .collect()
        });
        core.cache.trim(&servers, core.now_ms())
    });
    if let Err(error) = result.await {
        log::warn!("old answers were not removed: {error}");
    }
}

impl Backend for Engine {
    fn events(&self) -> mpsc::UnboundedReceiver<Event> {
        self.core.listen()
    }

    fn offload(&self, job: Box<dyn FnOnce() + Send>) {
        if let Some(runtime) = &self.runtime {
            runtime.spawn_blocking(job);
        }
    }

    fn servers(&self) -> Vec<Server> {
        self.core.servers()
    }

    fn probe(&self, draft: ServerDraft) -> BoxFuture<Result<Probe>> {
        self.run(self.core.clone().probe(draft))
    }

    fn save_server(&self, draft: ServerDraft) -> BoxFuture<Result<Server>> {
        self.finish(self.core.clone().save_server(draft))
    }

    fn delete_server(&self, id: &ServerId) -> BoxFuture<Result<()>> {
        self.finish(self.core.clone().delete_server(id.clone()))
    }

    fn reorder_servers(&self, ids: Vec<ServerId>) -> BoxFuture<Result<()>> {
        self.finish(self.core.clone().reorder_servers(ids))
    }

    fn set_channels(&self, id: &ServerId, channels: NotificationChannels) -> BoxFuture<Result<()>> {
        self.finish(self.core.clone().set_channels(id.clone(), channels))
    }

    fn get(&self, request: RawGet, policy: Policy) -> BoxFuture<Result<RawLoaded>> {
        self.run(self.core.clone().get(request, policy))
    }

    fn write(&self, request: RawWrite) -> BoxFuture<Result<Outcome<Arc<[u8]>>>> {
        self.finish(self.core.clone().write(request))
    }

    fn image(&self, server: Option<&ServerId>, url: &str) -> BoxFuture<Result<Arc<[u8]>>> {
        self.run(self.core.clone().image(server.cloned(), url.to_owned()))
    }

    fn watch(&self, servers: Vec<ServerId>) {
        self.enter(|core| core.watch(servers));
    }

    fn queue(&self) -> Vec<QueuedWrite> {
        self.core.queue.shown()
    }

    fn queued_requests(&self) -> Vec<RawWrite> {
        self.core.queue.requests()
    }

    fn retry(&self, id: Option<&str>) -> BoxFuture<Result<()>> {
        self.finish(self.core.clone().retry(id.map(str::to_owned)))
    }

    fn discard(&self, id: &str) -> BoxFuture<Result<()>> {
        self.finish(self.core.clone().discard(id.to_owned()))
    }

    fn dashboard(&self) -> Option<Arc<Dashboard>> {
        self.core.dashboard()
    }

    fn refresh_dashboard(&self) -> BoxFuture<Result<Arc<Dashboard>>> {
        self.run(self.core.clone().refresh_dashboard())
    }

    fn banner(&self) -> Option<Banner> {
        self.core.banner()
    }

    fn favorites(&self) -> Vec<String> {
        self.core.state.read(|state| state.favorites.clone())
    }

    fn toggle_favorite(&self, id: &str) -> BoxFuture<Result<()>> {
        self.finish(self.core.clone().toggle_favorite(id.to_owned()))
    }

    fn server_for_url(&self, url: &str) -> Option<ServerId> {
        self.core.state.read(|state| {
            let servers = state.servers.iter();
            address::match_server(url, servers.map(|s| (&s.id, s.base_url.as_str())))
        })
    }

    fn connect_link(&self, link: &str) -> BoxFuture<Result<ServerId>> {
        self.run(self.core.clone().connect_link(link.to_owned()))
    }

    fn set_visible(&self, visible: bool) {
        self.enter(|core| {
            if core.visible.send_replace(visible) == visible {
                return;
            }
            if visible {
                core.queue.hurry();
                core.kick.notify_one();
                tokio::spawn(core.clone().check_session());
            } else {
                core.publish_glance();
            }
        });
    }

    fn settings(&self) -> Settings {
        self.core.state.read(state::State::settings)
    }

    fn save_settings(&self, settings: Settings, proxy_password: Secret) -> BoxFuture<Result<()>> {
        self.finish(self.core.clone().save_settings(settings, proxy_password))
    }

    fn accounts(&self) -> Vec<Account> {
        self.core.accounts()
    }

    fn send_login_code(&self, email: &str) -> BoxFuture<Result<()>> {
        self.run(self.core.clone().send_login_code(email.to_owned()))
    }

    fn login_with_code(&self, code: &str) -> BoxFuture<Result<Account>> {
        self.run(self.core.clone().login_with_code(code.to_owned()))
    }

    fn login_with_device(&self) -> BoxFuture<Result<(DeviceLogin, BoxFuture<Result<Account>>)>> {
        self.run(self.core.clone().login_with_device())
    }

    fn login_with_passkey(&self) -> BoxFuture<Result<Option<Account>>> {
        self.run(self.core.clone().login_with_passkey())
    }

    fn login_from_web(&self) -> BoxFuture<Result<Account>> {
        self.finish(self.core.clone().login_from_web())
    }

    fn switch_account(&self, id: Option<&str>) -> BoxFuture<Result<()>> {
        self.finish(self.core.clone().switch_account(id.map(str::to_owned)))
    }

    fn remove_account(&self, id: &str) -> BoxFuture<Result<()>> {
        self.finish(self.core.clone().remove_account(id.to_owned()))
    }

    fn background_check(&self) -> BoxFuture<Result<()>> {
        self.run(self.core.clone().background_check())
    }
}
